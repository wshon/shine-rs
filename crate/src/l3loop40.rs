//! Quantizer iteration loop and Huffman bit counting (Shine 4.0
//! `l3loop.c`).
//!
//! `ix` arrays live in `ShineGlobalConfig40::l3_enc` and are passed
//! as `&mut [i32]` slices (576 elements), split from the config
//! fields the loops also borrow.

use crate::reservoir40::{shine_max_reservoir_bits, shine_resv_adjust, shine_resv_frame_end};
use crate::tables40::*;
use crate::types40::*;

const SFB_LMAX: i32 = 22;
const ESCAPE_CLASS: i32 = 16;

/// A step size whose ix and bits the step search counted in full,
/// with the code tables they chose; step is i32::MIN for none
/// (C `counted_step_t`).
#[derive(Debug, Clone)]
pub struct CountedStep {
    pub step: i32,
    pub bits: i32,
    pub tables: GrInfo,
}

/// a * b / 2**32, rounded (C `mulr`).
fn mulr(a: i32, b: i32) -> i32 {
    (((a as i64) * (b as i64) + 0x8000_0000) >> 32) as i32
}

/// The fields of cod_info that counting the bits sets.
fn copy_code_tables(to: &mut GrInfo, from: &GrInfo) {
    to.big_values = from.big_values;
    to.count1 = from.count1;
    to.count1table_select = from.count1table_select;
    to.table_select = from.table_select;
    to.region0_count = from.region0_count;
    to.region1_count = from.region1_count;
    to.address1 = from.address1;
    to.address2 = from.address2;
    to.address3 = from.address3;
}

/// Bits of ix quantised at the step size of cod_info, at most limit
/// or above it, from `counted` when it holds that step.
#[allow(clippy::too_many_arguments)] // field refs replace the one config
fn step_bits(
    ix: &mut [i32],
    gr: usize,
    ch: usize,
    side_info: &mut SideInfo,
    l3loop: &L3loopState,
    samplerate_index: i32,
    kernels: i32,
    limit: i32,
    counted: &CountedStep,
) -> i32 {
    if side_info.gr[gr][ch].quantizer_step_size == counted.step {
        let tables = counted.tables;
        copy_code_tables(&mut side_info.gr[gr][ch], &tables);
        return counted.bits;
    }
    let step = side_info.gr[gr][ch].quantizer_step_size;
    let mut end = 0i32;
    if quantize(ix, step, l3loop, &mut end) > 8192 {
        return -1;
    }
    shine_count_bits_up_to(ix, end, gr, ch, side_info, samplerate_index, kernels, limit)
}

/// The code selects the best quantizerStepSize for a particular set
/// of scalefactors (C `shine_inner_loop`).
#[allow(clippy::too_many_arguments)] // field refs replace the one config
fn shine_inner_loop(
    ix: &mut [i32],
    max_bits: i32,
    gr: usize,
    ch: usize,
    side_info: &mut SideInfo,
    l3loop: &L3loopState,
    samplerate_index: i32,
    kernels: i32,
    counted: &CountedStep,
) -> i32 {
    let mut bits;
    if max_bits < 0 {
        side_info.gr[gr][ch].quantizer_step_size -= 1;
    }
    loop {
        // Step sizes too small for the table range are skipped.
        loop {
            side_info.gr[gr][ch].quantizer_step_size += 1;
            let step = side_info.gr[gr][ch].quantizer_step_size;
            // The last step size keeps its count whatever it is.
            let limit = if step < MAX_STEPSIZE {
                max_bits
            } else {
                i32::MAX
            };
            bits = step_bits(
                ix,
                gr,
                ch,
                side_info,
                l3loop,
                samplerate_index,
                kernels,
                limit,
                counted,
            );
            if bits >= 0 {
                break;
            }
        }
        // All coefficients quantize to 0 well before MAX_STEPSIZE.
        if bits <= max_bits || side_info.gr[gr][ch].quantizer_step_size >= MAX_STEPSIZE {
            break;
        }
    }
    bits
}

/// The outer iteration loop: computes the best scalefac and global
/// gain, calling the inner iteration loop (C `shine_outer_loop`).
#[allow(clippy::too_many_arguments)] // field refs replace the one config
pub fn shine_outer_loop(
    max_bits: i32,
    ix: &mut [i32],
    gr: usize,
    ch: usize,
    side_info: &mut SideInfo,
    l3loop: &L3loopState,
    samplerate_index: i32,
    kernels: i32,
) -> i32 {
    let mut counted = CountedStep {
        step: i32::MIN,
        bits: 0,
        tables: GrInfo::default(),
    };
    let step = bin_search_step_size(
        max_bits,
        ix,
        gr,
        ch,
        side_info,
        l3loop,
        samplerate_index,
        kernels,
        &mut counted,
    );
    side_info.gr[gr][ch].quantizer_step_size = step;
    let part2 = part2_length(gr, ch, side_info);
    side_info.gr[gr][ch].part2_length = part2 as u32;
    let huff_bits = max_bits - part2;
    let bits = shine_inner_loop(
        ix,
        huff_bits,
        gr,
        ch,
        side_info,
        l3loop,
        samplerate_index,
        kernels,
        &counted,
    );
    let total = part2 + bits;
    side_info.gr[gr][ch].part2_3_length = total as u32;
    total
}

/// Fills xrabs with the magnitudes of xr. Returns the largest.
/// `labs` saturation as in the 3.1.1 port: MDCT outputs are bounded
/// well inside i32, so this never actually saturates.
fn absolute_values(xr: &[i32], xrabs: &mut [i32; GRANULE_SIZE]) -> i32 {
    let mut max = 0i32;
    for (i, slot) in xrabs.iter_mut().enumerate() {
        *slot = xr[i].saturating_abs();
        if *slot > max {
            max = *slot;
        }
    }
    max
}

/// The quantizer iteration over the frame's granules (C
/// `shine_iteration_loop`).
#[multiversion::multiversion(targets = "simd")]
pub fn shine_iteration_loop(config: &mut ShineGlobalConfig40) {
    let granules = config.mpeg.granules_per_frame;
    let channels = config.wave.channels;
    for gr in 0..granules {
        for ch in 0..channels {
            let (gr, ch) = (gr as usize, ch as usize);
            config.l3loop.xrmax =
                absolute_values(&config.mdct_freq[ch][gr], &mut config.l3loop.xrabs);
            let xrmax = config.l3loop.xrmax;

            config.side_info.gr[gr][ch].sfb_lmax = (SFB_LMAX - 1) as u32;

            if config.psy.is_some() && ch == 0 {
                crate::psy::shine_psy_granule_bits(config, gr as i32);
            }
            let max_bits = if config.psy.is_some() {
                crate::psy::shine_psy_channel_bits(config, gr as i32, ch as i32)
            } else {
                shine_max_reservoir_bits(config)
            };

            config.scalefactor.l[gr][ch].fill(0);
            for row in config.scalefactor.s[gr][ch].iter_mut() {
                row.fill(0);
            }
            {
                let gi = &mut config.side_info.gr[gr][ch];
                gi.slen = [0; 4];
                gi.part2_3_length = 0;
                gi.big_values = 0;
                gi.count1 = 0;
                gi.scalefac_compress = 0;
                gi.table_select = [0; 3];
                gi.region0_count = 0;
                gi.region1_count = 0;
                gi.part2_length = 0;
                gi.preflag = 0;
                gi.scalefac_scale = 0;
                gi.count1table_select = 0;
            }

            if config.psy.is_none() {
                for run in 0..GRANULE_SIZE / QUANT_RUN_LINES {
                    config.l3loop.run_peak[run] = shine_band_peak(
                        (run * QUANT_RUN_LINES) as i32,
                        ((run + 1) * QUANT_RUN_LINES) as i32,
                        &config.l3loop.xrabs,
                    );
                }
            }

            if config.psy.is_some() {
                config.side_info.gr[gr][ch].quantizer_step_size = 0;
                config.l3_enc[ch][gr].fill(0);
                if xrmax != 0 {
                    let r = {
                        let mut ctx = crate::psy::PsyCtx::split_fields(
                            config.psy.as_deref_mut().expect("psy model present"),
                            &mut config.side_info,
                            &mut config.mpeg,
                            config.wave.channels,
                            &mut config.l3loop,
                            &mut config.mdct_freq,
                            &mut config.scalefactor,
                            config.resv_size,
                            config.resv_max,
                            config.mean_bits,
                        );
                        crate::psy::shine_psy_allocate(
                            &mut ctx,
                            &mut config.l3_enc[ch][gr],
                            gr as i32,
                            ch as i32,
                            max_bits,
                        )
                    };
                    config.side_info.gr[gr][ch].part2_3_length = r as u32;
                }
            } else if xrmax != 0 {
                let r = shine_outer_loop(
                    max_bits,
                    &mut config.l3_enc[ch][gr],
                    gr,
                    ch,
                    &mut config.side_info,
                    &config.l3loop,
                    config.mpeg.samplerate_index,
                    config.kernels,
                );
                config.side_info.gr[gr][ch].part2_3_length = r as u32;
            }

            let part2_3 = config.side_info.gr[gr][ch].part2_3_length;
            shine_resv_adjust(part2_3, config);
            let gi = &mut config.side_info.gr[gr][ch];
            gi.global_gain = (gi.quantizer_step_size
                + 210
                + MDCT_HEADROOM_STEPS
                + if gi.block_type == BLOCK_SHORT {
                    SHORT_HEADROOM_STEPS
                } else {
                    0
                }) as u32;
        }
    }
    shine_resv_frame_end(config);
}

/// Bits needed for the scalefactors in the main data block (C
/// `part2_length`).
pub fn part2_length(gr: usize, ch: usize, side_info: &SideInfo) -> i32 {
    let gi = &side_info.gr[gr][ch];
    let slen1 = SHINE_SLEN1_TAB[gi.scalefac_compress as usize];
    let slen2 = SHINE_SLEN2_TAB[gi.scalefac_compress as usize];
    let mut bits = 0;
    if gr == 0 || side_info.scfsi[ch][0] == 0 {
        bits += 6 * slen1;
    }
    if gr == 0 || side_info.scfsi[ch][1] == 0 {
        bits += 5 * slen1;
    }
    if gr == 0 || side_info.scfsi[ch][2] == 0 {
        bits += 5 * slen2;
    }
    if gr == 0 || side_info.scfsi[ch][3] == 0 {
        bits += 5 * slen2;
    }
    bits
}

/// floor(x**(3/4)) for x <= 165140, i.e. results up to 8192: the
/// largest y with y**4 <= x**3, both below 2**53 (C `pow34`).
fn pow34(x: u32) -> i32 {
    let x = x as u64;
    let cube = x.wrapping_mul(x).wrapping_mul(x);
    let (mut low, mut high) = (0i32, 8192i32);
    while low < high {
        let middle = ((low + high + 1) / 2) as u64;
        let m2 = middle.wrapping_mul(middle);
        if m2.wrapping_mul(m2) <= cube {
            low = middle as i32;
        } else {
            high = middle as i32 - 1;
        }
    }
    low
}

/// nint(x^(3/4) - 0.0946) of a coefficient x given in Q8, and ln, x
/// rounded to an integer (C `exact_index`).
fn exact_index(ln: i32, x_q8: i64) -> i32 {
    if ln >= QUANT_SPLIT_LINES as i32 {
        if ln < 10000 {
            SHINE_INT2IDX[ln as usize] as i32
        } else {
            pow34(ln as u32)
        }
    } else {
        SHINE_QUANT_BASE[ln as usize] as i32
            + (x_q8 >= SHINE_QUANT_SPLIT[ln as usize] as i64) as i32
    }
}

#[inline(always)]
fn coarse_index(xrabs: i32, fraction: u64) -> i32 {
    let prod = (xrabs as u64).wrapping_mul(fraction);
    let ln = ((prod.wrapping_add(1u64 << 62)) >> 63) as i32;
    exact_index(ln, ((prod.wrapping_add(1u64 << 54)) >> 55) as i64)
}

/// Lines whose peak quantises to 0 all do (C `quantize_coarse`).
fn quantize_coarse(
    ix: &mut [i32],
    begin: i32,
    end: i32,
    stepsize: i32,
    peak: i32,
    l3loop: &L3loopState,
) -> i32 {
    let fraction = SHINE_STEPTAB_FRACTION[stepsize as usize] as u64;
    let mut max = 0;
    let slice = ix;
    if coarse_index(peak, fraction) == 0 {
        slice[begin as usize..end as usize].fill(0);
        return 0;
    }
    for (d, &xr) in slice[begin as usize..end as usize]
        .iter_mut()
        .zip(&l3loop.xrabs[begin as usize..end as usize])
    {
        let v = coarse_index(xr, fraction);
        *d = v;
        max = max.max(v);
    }
    max
}

/// The smallest x_q8 at which the exact_index staircase reaches
/// `level` (C `level_start`).
fn level_start(level: i32) -> i64 {
    for ln in 0..QUANT_SPLIT_LINES as i32 {
        let first = if ln != 0 { ln as i64 * 256 - 128 } else { 0 };
        let base = SHINE_QUANT_BASE[ln as usize] as i32;
        if base >= level {
            return first;
        }
        if base + 1 >= level && (SHINE_QUANT_SPLIT[ln as usize] as i64) < ln as i64 * 256 + 128 {
            let split = SHINE_QUANT_SPLIT[ln as usize] as i64;
            return if split > first { split } else { first };
        }
    }
    i64::MAX >> 24
}

/// Fill the quantiser's thresholds (C `shine_quantize_initialise`).
pub fn shine_quantize_initialise(config: &mut ShineGlobalConfig40) {
    for level in 1..=(QUANT_DIRECT_LEVELS + 1) as i32 {
        // x_q8 >= start when xrabs * scalei + 2^23 >= start * 2^24.
        let product = (level_start(level) << 24) - (1i64 << 23);
        for (step, &scalei32) in SHINE_STEPTABI.iter().enumerate() {
            let scalei = scalei32 as i64;
            let threshold = if product <= 0 {
                0
            } else {
                (product + scalei - 1) / scalei
            };
            config.l3loop.quant_threshold[step][(level - 1) as usize] =
                if threshold > i32::MAX as i64 {
                    1u32 << 31
                } else {
                    threshold as u32
                };
        }
    }
}

/// Quantizes lines begin..end - 1, all below
/// threshold[QUANT_DIRECT_LEVELS]: each line is the number of
/// thresholds it reaches. Returns the largest (C `quantize_direct`).
#[multiversion::multiversion(targets = "simd")]
fn quantize_direct(
    ix: &mut [i32],
    begin: i32,
    end: i32,
    peak: u32,
    threshold: &[u32; QUANT_DIRECT_LEVELS + 1],
    xrabs: &[i32; GRANULE_SIZE],
) -> i32 {
    let slice = ix;
    unsafe { std::hint::assert_unchecked(end as usize <= slice.len()) };
    unsafe { std::hint::assert_unchecked(end as usize <= GRANULE_SIZE) };
    let mut max = 0i32;
    while (max as usize) < QUANT_DIRECT_LEVELS && peak >= threshold[max as usize] {
        max += 1;
    }
    if max == 0 {
        slice[begin as usize..end as usize].fill(0);
        return 0;
    }
    let level: [u32; QUANT_DIRECT_LEVELS] = [threshold[0], threshold[1], threshold[2]];
    for i in begin..end {
        let v = xrabs[i as usize] as u32;
        let mut count = 0;
        for &lv in level.iter() {
            count += (v >= lv) as i32;
        }
        slice[i as usize] = count;
    }
    max
}

/// The quantised value of a magnitude at the step size whose scale
/// is scalei, at most 8192 (C `scaled_index`).
fn scaled_index(xrabs: i32, scalei: i32) -> i32 {
    let x_q8 = (xrabs as i64 * scalei as i64 + (1i64 << 23)) >> 24;
    exact_index(((x_q8 + 128) >> 8) as i32, x_q8)
}

/// Quantizes lines begin..end - 1 with one step size, whose largest
/// coefficient is xrmax. Returns the largest ix, above 8192 when
/// the step is too small (C `quantize_range`).
#[multiversion::multiversion(targets = "simd")]
fn quantize_range(
    ix: &mut [i32],
    begin: i32,
    end: i32,
    stepsize: i32,
    xrmax: i32,
    l3loop: &L3loopState,
) -> i32 {
    if stepsize > 0 {
        return quantize_coarse(ix, begin, end, stepsize, xrmax, l3loop);
    }
    let threshold = &l3loop.quant_threshold[(stepsize + 127) as usize];
    if (xrmax as u32) < threshold[QUANT_DIRECT_LEVELS] {
        return quantize_direct(ix, begin, end, xrmax as u32, threshold, &l3loop.xrabs);
    }
    let scalei = SHINE_STEPTABI[(stepsize + 127) as usize];
    // A quick check to see if ixmax will be less than 8192.
    if mulr(xrmax, scalei) > 165140 {
        return 16384;
    }
    // Whether every line is below the table split of exact_index.
    let xq_max = (xrmax as i64 * scalei as i64 + (1i64 << 23)) >> 24;
    let slice = ix;
    unsafe { std::hint::assert_unchecked(end as usize <= slice.len()) };
    if ((xq_max + 128) >> 8) < QUANT_SPLIT_LINES as i64 {
        for i in begin..end {
            let x_q8 = (l3loop.xrabs[i as usize] as i64 * scalei as i64 + (1i64 << 23)) >> 24;
            let ln = ((x_q8 + 128) >> 8) as usize;
            unsafe { std::hint::assert_unchecked(ln < SHINE_QUANT_BASE.len()) };
            unsafe { std::hint::assert_unchecked(ln < SHINE_QUANT_SPLIT.len()) };
            slice[i as usize] =
                SHINE_QUANT_BASE[ln] as i32 + (x_q8 >= SHINE_QUANT_SPLIT[ln] as i64) as i32;
        }
        return scaled_index(xrmax, scalei);
    }
    for i in begin..end {
        slice[i as usize] = scaled_index(l3loop.xrabs[i as usize], scalei);
    }
    scaled_index(xrmax, scalei)
}

/// Also sets end past the last run that is not all zeros (C
/// `quantize`).
fn quantize(ix: &mut [i32], stepsize: i32, l3loop: &L3loopState, end: &mut i32) -> i32 {
    let mut max = 0;
    let mut threshold: Option<&[u32; QUANT_DIRECT_LEVELS + 1]> = None;
    let mut direct_below = 0u32;
    if stepsize <= 0 {
        if mulr(l3loop.xrmax, SHINE_STEPTABI[(stepsize + 127) as usize]) > 165140 {
            return 16384;
        }
        threshold = Some(&l3loop.quant_threshold[(stepsize + 127) as usize]);
        direct_below = threshold.unwrap()[QUANT_DIRECT_LEVELS];
    }
    *end = 0;
    for run in 0..(GRANULE_SIZE / QUANT_RUN_LINES) as i32 {
        let peak = l3loop.run_peak[run as usize] as u32;
        let run_max = if stepsize <= 0 && peak < direct_below {
            quantize_direct(
                ix,
                run * QUANT_RUN_LINES as i32,
                (run + 1) * QUANT_RUN_LINES as i32,
                peak,
                threshold.unwrap(),
                &l3loop.xrabs,
            )
        } else {
            let p = l3loop.run_peak[run as usize];
            quantize_range(
                ix,
                run * QUANT_RUN_LINES as i32,
                (run + 1) * QUANT_RUN_LINES as i32,
                stepsize,
                p,
                l3loop,
            )
        };
        if run_max > max {
            max = run_max;
        }
        if run_max != 0 {
            *end = (run + 1) * QUANT_RUN_LINES as i32;
        }
    }
    max
}

/// Maximum of ix from begin to end (C `ix_max`).
fn ix_max(ix: &[i32], begin: usize, end: usize) -> i32 {
    ix[begin..end].iter().max().copied().unwrap_or(0)
}

/// The end of ix without its trailing pairs of zeros (C
/// `nonzero_end`).
fn nonzero_end(ix: &[i32], mut end: i32) -> i32 {
    let mut i = end;
    while i >= 8
        && (ix[(i - 1) as usize]
            | ix[(i - 2) as usize]
            | ix[(i - 3) as usize]
            | ix[(i - 4) as usize]
            | ix[(i - 5) as usize]
            | ix[(i - 6) as usize]
            | ix[(i - 7) as usize]
            | ix[(i - 8) as usize])
            == 0
    {
        i -= 8;
    }
    while i > 1 && (ix[(i - 1) as usize] | ix[(i - 2) as usize]) == 0 {
        i -= 2;
    }
    end = i;
    end
}

const fn count1_cost(hlen32: u32, signs: u32) -> u32 {
    (hlen32 + signs) | ((4 + signs) << 16)
}

/// Bits of quadruple p, sign bits included: table 32 in the low
/// half, table 33 in the high half (C `count1_cost`).
const COUNT1_COST: [u32; 16] = [
    count1_cost(1, 0),
    count1_cost(4, 1),
    count1_cost(4, 1),
    count1_cost(5, 2),
    count1_cost(4, 1),
    count1_cost(6, 2),
    count1_cost(5, 2),
    count1_cost(6, 3),
    count1_cost(4, 1),
    count1_cost(5, 2),
    count1_cost(5, 2),
    count1_cost(6, 3),
    count1_cost(5, 2),
    count1_cost(6, 3),
    count1_cost(6, 3),
    count1_cost(6, 4),
];

/// Partitions ix into big values and quadruples of values up to 1.
/// Returns the bits of the quadruples, choosing their table
/// (C `count1_region`).
#[inline(always)]
fn count1_region(ix: &mut [i32], end_in: i32, gi: &mut GrInfo) -> i32 {
    let slice = ix;
    let mut i = nonzero_end(slice, end_in);
    let mut count1 = 0u32;
    let mut sums: u32 = 0;
    // EXPERIMENT unroll: two quads per step, rear quad tested
    // first exactly as the scalar walk did; independent
    // accumulators (wrapping addition is associative).
    let mut sums_hi: u32 = 0;
    let mut broke = false;
    for c in slice[..i as usize].rchunks_exact(8) {
        let (l0, l1, l2, l3) = (c[4], c[5], c[6], c[7]);
        if (l0 | l1 | l2 | l3) > 1 {
            broke = true;
            break;
        }
        sums_hi =
            sums_hi.wrapping_add(COUNT1_COST[(l0 + (l1 << 1) + (l2 << 2) + (l3 << 3)) as usize]);
        i -= 4;
        count1 += 1;
        let (q0, q1, q2, q3) = (c[0], c[1], c[2], c[3]);
        if (q0 | q1 | q2 | q3) > 1 {
            broke = true;
            break;
        }
        sums = sums.wrapping_add(COUNT1_COST[(q0 + (q1 << 1) + (q2 << 2) + (q3 << 3)) as usize]);
        i -= 4;
        count1 += 1;
    }
    if !broke {
        for q in slice[..i as usize].rchunks_exact(4) {
            let (q0, q1, q2, q3) = (q[0], q[1], q[2], q[3]);
            if (q0 | q1 | q2 | q3) > 1 {
                break;
            }
            sums =
                sums.wrapping_add(COUNT1_COST[(q0 + (q1 << 1) + (q2 << 2) + (q3 << 3)) as usize]);
            i -= 4;
            count1 += 1;
        }
    }
    sums = sums.wrapping_add(sums_hi);
    let sum0 = (sums & 0xffff) as i32;
    let sum1 = (sums >> 16) as i32;
    gi.count1 = count1;
    gi.big_values = (i >> 1) as u32;
    gi.count1table_select = if sum0 < sum1 { 0 } else { 1 };
    if sum0 < sum1 {
        sum0
    } else {
        sum1
    }
}

/// A region ends at the big values at the latest (C `region_end`).
fn region_end(band_edge: i32, bigvalues_region: i32) -> u32 {
    (if band_edge < bigvalues_region {
        band_edge
    } else {
        bigvalues_region
    }) as u32
}

const SUBDV_TABLE: [[u32; 2]; 23] = [
    [0, 0],
    [0, 0],
    [0, 0],
    [0, 0],
    [0, 0],
    [0, 1],
    [1, 1],
    [1, 1],
    [1, 2],
    [2, 2],
    [2, 3],
    [2, 3],
    [3, 4],
    [3, 4],
    [3, 4],
    [4, 5],
    [4, 5],
    [4, 6],
    [5, 6],
    [5, 6],
    [5, 7],
    [6, 7],
    [6, 7],
];

/// Subdivides the bigvalue region into separate Huffman tables (C
/// `subdivide`).
pub fn subdivide(gr: usize, ch: usize, side_info: &mut SideInfo, samplerate_index: i32) {
    let rate = samplerate_index as usize;
    let (big_values, block_type) = {
        let gi = &side_info.gr[gr][ch];
        (gi.big_values, gi.block_type)
    };
    if big_values == 0 {
        let gi = &mut side_info.gr[gr][ch];
        gi.region0_count = 0;
        gi.region1_count = 0;
        gi.address1 = 0;
        gi.address2 = 0;
        gi.address3 = 0;
        return;
    }
    if block_type != 0 {
        // Two regions at a fixed boundary: after 3 short bands, or
        // 8 long ones.
        let boundary = if block_type == BLOCK_SHORT {
            3 * SHINE_SCALE_FACT_BAND_INDEX_SHORT[rate][3] as u32
        } else {
            SHINE_SCALE_FACT_BAND_INDEX[rate][8] as u32
        };
        let bigvalues_region = 2 * big_values;
        let gi = &mut side_info.gr[gr][ch];
        gi.address1 = boundary.min(bigvalues_region);
        gi.address2 = bigvalues_region;
        gi.address3 = bigvalues_region;
        return;
    }
    let scalefac_band_long = &SHINE_SCALE_FACT_BAND_INDEX[rate];
    let bigvalues_region = (2 * big_values) as i32;
    let mut scfb_anz = 0i32;
    while scalefac_band_long[scfb_anz as usize] < bigvalues_region {
        scfb_anz += 1;
    }
    let mut thiscount = SUBDV_TABLE[scfb_anz as usize][0] as i32;
    while thiscount != 0 {
        if scalefac_band_long[(thiscount + 1) as usize] <= bigvalues_region {
            break;
        }
        thiscount -= 1;
    }
    side_info.gr[gr][ch].region0_count = thiscount as u32;
    let address1 = region_end(
        scalefac_band_long[(thiscount + 1) as usize],
        bigvalues_region,
    );
    let base = (thiscount + 1) as usize;
    let mut thiscount1 = SUBDV_TABLE[scfb_anz as usize][1] as i32;
    while thiscount1 != 0 {
        if scalefac_band_long[base + (thiscount1 + 1) as usize] <= bigvalues_region {
            break;
        }
        thiscount1 -= 1;
    }
    let gi = &mut side_info.gr[gr][ch];
    gi.region1_count = thiscount1 as u32;
    gi.address1 = address1;
    gi.address2 = region_end(
        scalefac_band_long[base + (thiscount1 + 1) as usize],
        bigvalues_region,
    );
    gi.address3 = bigvalues_region as u32;
}

/// Select huffman code tables for bigvalues regions (C
/// `bigv_tab_select`). Stops with the bits so far once they are
/// above limit.
pub fn bigv_tab_select(
    ix: &mut [i32],
    gr: usize,
    ch: usize,
    side_info: &mut SideInfo,
    kernels: i32,
    limit: i32,
) -> i32 {
    let mut bits = 0i32;
    side_info.gr[gr][ch].table_select = [0; 3];
    let (address1, address2, big_values) = {
        let gi = &side_info.gr[gr][ch];
        (gi.address1, gi.address2, gi.big_values)
    };
    if address1 > 0 {
        let t = new_choose_table(ix, 0, address1, &mut bits, kernels);
        side_info.gr[gr][ch].table_select[0] = t as u32;
    }
    if bits > limit {
        return bits;
    }
    if address2 > address1 {
        let t = new_choose_table(ix, address1, address2, &mut bits, kernels);
        side_info.gr[gr][ch].table_select[1] = t as u32;
    }
    if bits > limit {
        return bits;
    }
    if big_values << 1 > address2 {
        let t = new_choose_table(ix, address2, big_values << 1, &mut bits, kernels);
        side_info.gr[gr][ch].table_select[2] = t as u32;
    }
    bits
}

/// The first table of [first, first + 8), which share their codes,
/// with enough linbits for max (C `escape_table`).
fn escape_table(first: i32, max: u32) -> i32 {
    let mut table = first;
    while max > 15 + SHINE_HUFFMAN_TABLE[table as usize].linmax {
        table += 1;
    }
    table
}

/// The cheapest table for a region whose largest value is above
/// 15 (C `choose_escape_table`).
fn choose_escape_table(ix: &[i32], begin: u32, end: u32, max: u32, bits: &mut i32) -> i32 {
    let low = escape_table(16, max);
    let high = escape_table(24, max);
    let mut codes: u32 = 0;
    let mut escapes: u32 = 0;
    let mut i = begin;
    while i < end {
        let mut x = ix[i as usize] as u32;
        let mut y = ix[(i + 1) as usize] as u32;
        if x > 14 {
            x = 15;
            escapes += 1;
        }
        if y > 14 {
            y = 15;
            escapes += 1;
        }
        codes = codes.wrapping_add(SHINE_HUFFMAN_ESCAPE_COST[(16 * x + y) as usize]);
        i += 2;
    }
    let high_bits = (codes >> 16) + escapes * SHINE_HUFFMAN_TABLE[high as usize].linbits;
    let low_bits = (codes & 0xffff) + escapes * SHINE_HUFFMAN_TABLE[low as usize].linbits;
    *bits += (if high_bits < low_bits {
        high_bits
    } else {
        low_bits
    }) as i32;
    if high_bits < low_bits {
        high
    } else {
        low
    }
}

/// The cheapest table that codes [begin, end), the lowest one on
/// a tie (C `new_choose_table`).
#[multiversion::multiversion(targets = "simd")]
pub fn new_choose_table(
    ix_ptr: &mut [i32],
    begin: u32,
    end: u32,
    bits: &mut i32,
    kernels: i32,
) -> i32 {
    let ix = ix_ptr;
    let mut signs = 0i32;
    let max = crate::kernels::ix_max_nonzero_dispatch(
        kernels,
        &ix[begin as usize..end as usize],
        &mut signs,
    );
    if max == 0 {
        return 0;
    }
    *bits += signs;
    let choice = &SHINE_HUFFMAN_CHOICE[(max & 15) as usize];
    let cost = &SHINE_HUFFMAN_CHOICE_COST[choice.offset as usize..];
    if max > 15 {
        return choose_escape_table(ix, begin, end, max, bits);
    }
    let stride = choice.stride as usize;
    let mut sums = [0u64; 2];
    let mut i = begin;
    unsafe { std::hint::assert_unchecked(end as usize <= ix.len()) };
    if choice.count <= 4 {
        // EXPERIMENT unroll: 4 independent accumulators clear the
        // dependent add chain (wrapping addition is associative).
        let mut acc = [0u64; 4];
        while i + 8 <= end {
            let g0 = ix[i as usize] as usize * stride + ix[(i + 1) as usize] as usize;
            let g1 = ix[(i + 2) as usize] as usize * stride + ix[(i + 3) as usize] as usize;
            let g2 = ix[(i + 4) as usize] as usize * stride + ix[(i + 5) as usize] as usize;
            let g3 = ix[(i + 6) as usize] as usize * stride + ix[(i + 7) as usize] as usize;
            unsafe {
                std::hint::assert_unchecked(g0 < cost.len());
                std::hint::assert_unchecked(g1 < cost.len());
                std::hint::assert_unchecked(g2 < cost.len());
                std::hint::assert_unchecked(g3 < cost.len());
            }
            acc[0] = acc[0].wrapping_add(cost[g0]);
            acc[1] = acc[1].wrapping_add(cost[g1]);
            acc[2] = acc[2].wrapping_add(cost[g2]);
            acc[3] = acc[3].wrapping_add(cost[g3]);
            i += 8;
        }
        sums[0] = sums[0].wrapping_add(
            acc[0]
                .wrapping_add(acc[1])
                .wrapping_add(acc[2])
                .wrapping_add(acc[3]),
        );
        while i < end {
            let g = ix[i as usize] as usize * stride + ix[(i + 1) as usize] as usize;
            unsafe { std::hint::assert_unchecked(g < cost.len()) };
            sums[0] = sums[0].wrapping_add(cost[g]);
            i += 2;
        }
    } else {
        let mut acc0 = [0u64; 4];
        let mut acc1 = [0u64; 4];
        while i + 8 <= end {
            let j0 = 2 * (ix[i as usize] as usize * stride + ix[(i + 1) as usize] as usize);
            let j1 = 2 * (ix[(i + 2) as usize] as usize * stride + ix[(i + 3) as usize] as usize);
            let j2 = 2 * (ix[(i + 4) as usize] as usize * stride + ix[(i + 5) as usize] as usize);
            let j3 = 2 * (ix[(i + 6) as usize] as usize * stride + ix[(i + 7) as usize] as usize);
            unsafe {
                std::hint::assert_unchecked(j0 + 1 < cost.len());
                std::hint::assert_unchecked(j1 + 1 < cost.len());
                std::hint::assert_unchecked(j2 + 1 < cost.len());
                std::hint::assert_unchecked(j3 + 1 < cost.len());
            }
            acc0[0] = acc0[0].wrapping_add(cost[j0]);
            acc1[0] = acc1[0].wrapping_add(cost[j0 + 1]);
            acc0[1] = acc0[1].wrapping_add(cost[j1]);
            acc1[1] = acc1[1].wrapping_add(cost[j1 + 1]);
            acc0[2] = acc0[2].wrapping_add(cost[j2]);
            acc1[2] = acc1[2].wrapping_add(cost[j2 + 1]);
            acc0[3] = acc0[3].wrapping_add(cost[j3]);
            acc1[3] = acc1[3].wrapping_add(cost[j3 + 1]);
            i += 8;
        }
        sums[0] = sums[0].wrapping_add(
            acc0[0]
                .wrapping_add(acc0[1])
                .wrapping_add(acc0[2])
                .wrapping_add(acc0[3]),
        );
        sums[1] = sums[1].wrapping_add(
            acc1[0]
                .wrapping_add(acc1[1])
                .wrapping_add(acc1[2])
                .wrapping_add(acc1[3]),
        );
        while i < end {
            let idx = 2 * (ix[i as usize] as usize * stride + ix[(i + 1) as usize] as usize);
            unsafe { std::hint::assert_unchecked(idx + 1 < cost.len()) };
            sums[0] = sums[0].wrapping_add(cost[idx]);
            sums[1] = sums[1].wrapping_add(cost[idx + 1]);
            i += 2;
        }
    }
    let mut best = 0usize;
    for t in 1..choice.count as usize {
        let cur = (sums[t >> 2] >> (16 * (t & 3))) & 0xffff;
        let bst = (sums[best >> 2] >> (16 * (best & 3))) & 0xffff;
        if cur < bst {
            best = t;
        }
    }
    *bits += ((sums[best >> 2] >> (16 * (best & 3))) & 0xffff) as i32;
    choice.tables[best] as i32
}

/// Successive approximation for an initial quantizer step size
/// (C `bin_search_StepSize`).
#[allow(clippy::too_many_arguments)] // field refs replace the one config
fn bin_search_step_size(
    desired_rate: i32,
    ix: &mut [i32],
    gr: usize,
    ch: usize,
    side_info: &mut SideInfo,
    l3loop: &L3loopState,
    samplerate_index: i32,
    kernels: i32,
    counted: &mut CountedStep,
) -> i32 {
    let mut scratch = [0i32; GRANULE_SIZE];
    let mut trial: &mut [i32] = &mut scratch;
    let mut kept: &mut [i32] = &mut *ix;
    let mut kept_in_scratch = false;
    let mut next = -120i32;
    let mut count = 120i32;
    counted.step = i32::MIN;
    loop {
        let half = count / 2;
        let mut end = 0i32;
        let bit = if quantize(trial, next + half, l3loop, &mut end) > 8192 {
            100000
        } else {
            shine_count_bits_up_to(
                trial,
                end,
                gr,
                ch,
                side_info,
                samplerate_index,
                kernels,
                desired_rate,
            )
        };
        if bit < desired_rate {
            count = half;
            counted.step = next + half;
            counted.bits = bit;
            let src = side_info.gr[gr][ch];
            copy_code_tables(&mut counted.tables, &src);
            std::mem::swap(&mut trial, &mut kept);
            kept_in_scratch = !kept_in_scratch;
        } else {
            next += half;
            count -= half;
        }
        if count <= 1 {
            break;
        }
    }
    if counted.step != i32::MIN && kept_in_scratch {
        let mut tmp = [0i32; GRANULE_SIZE];
        tmp.copy_from_slice(kept);
        ix.copy_from_slice(&tmp);
    }
    next
}

/// Largest magnitude of lines begin..end - 1 of the current granule
/// (C `shine_band_peak`).
pub fn shine_band_peak(begin: i32, end: i32, xrabs: &[i32; GRANULE_SIZE]) -> i32 {
    let mut peak = 0i32;
    for i in begin..end {
        if xrabs[i as usize] > peak {
            peak = xrabs[i as usize];
        }
    }
    peak
}

pub fn shine_quantize_band(
    ix: &mut [i32],
    begin: i32,
    end: i32,
    stepsize: i32,
    peak: i32,
    l3loop: &L3loopState,
) -> i32 {
    quantize_range(ix, begin, end, stepsize, peak, l3loop)
}

/// Huffman bits of ix up to `limit`, choosing code tables (C
/// `shine_count_bits_up_to`).
#[allow(clippy::too_many_arguments)] // field refs replace the one config
#[multiversion::multiversion(targets = "simd")]
pub fn shine_count_bits_up_to(
    ix: &mut [i32],
    end: i32,
    gr: usize,
    ch: usize,
    side_info: &mut SideInfo,
    samplerate_index: i32,
    kernels: i32,
    limit: i32,
) -> i32 {
    let bits = count1_region(ix, end, &mut side_info.gr[gr][ch]);
    if bits > limit {
        return bits;
    }
    subdivide(gr, ch, side_info, samplerate_index);
    bits + bigv_tab_select(ix, gr, ch, side_info, kernels, limit - bits)
}

pub fn shine_count_bits(
    ix: &mut [i32],
    gr: usize,
    ch: usize,
    config: &mut ShineGlobalConfig40,
) -> i32 {
    shine_count_bits_up_to(
        ix,
        GRANULE_SIZE as i32,
        gr,
        ch,
        &mut config.side_info,
        config.mpeg.samplerate_index,
        config.kernels,
        i32::MAX,
    )
}

/// The smallest max sharing this class's tables (C `region_class`).
fn region_class(mut max: i32) -> i32 {
    if max > 15 {
        return ESCAPE_CLASS;
    }
    while max > 1
        && SHINE_HUFFMAN_CHOICE[(max - 1) as usize].offset
            == SHINE_HUFFMAN_CHOICE[max as usize].offset
    {
        max -= 1;
    }
    max
}

/// The class of every max up to ESCAPE_CLASS (C `region_classes_t`).
#[derive(Debug, Clone, Copy)]
pub struct RegionClasses {
    pub of: [u8; ESCAPE_CLASS as usize + 1],
}

fn all_region_classes() -> RegionClasses {
    let mut classes = RegionClasses {
        of: [0; ESCAPE_CLASS as usize + 1],
    };
    for max in 0..=ESCAPE_CLASS {
        classes.of[max as usize] = region_class(max) as u8;
    }
    classes
}

fn class_of(classes: &RegionClasses, max: i32) -> i32 {
    classes.of[(if max > ESCAPE_CLASS {
        ESCAPE_CLASS
    } else {
        max
    }) as usize] as i32
}

/// Bits of pairs in every table of a class, added to sum (C
/// `add_class_bits`).
fn add_class_bits(ix: &[i32], begin: i32, end: i32, class: i32, sum: &mut ShineRegionBits) {
    let choice = &SHINE_HUFFMAN_CHOICE[(class & 15) as usize];
    let cost = &SHINE_HUFFMAN_CHOICE_COST[choice.offset as usize..];
    let stride = choice.stride as usize;
    // Pairwise walk over [begin, end); an odd width pairs the
    // last element with ix[end], exactly as the index loop did.
    let pairs = &ix[begin as usize..end as usize];
    let tail = (pairs.len() % 2 == 1).then(|| (pairs[pairs.len() - 1], ix[end as usize]));
    let pair_chunks = pairs.as_chunks::<2>().0;
    if class == ESCAPE_CLASS {
        let pair_list = pair_chunks.iter().map(|p| (p[0], p[1])).chain(tail);
        for (x0, y0) in pair_list {
            let (mut x, mut y) = (x0 as u32, y0 as u32);
            if x > 14 {
                x = 15;
                sum.escapes += 1;
            }
            if y > 14 {
                y = 15;
                sum.escapes += 1;
            }
            let eidx = (16 * x + y) as usize;
            unsafe { std::hint::assert_unchecked(eidx < SHINE_HUFFMAN_ESCAPE_COST.len()) };
            sum.codes[0] = sum.codes[0].wrapping_add(SHINE_HUFFMAN_ESCAPE_COST[eidx] as u64);
        }
    } else if choice.count <= 4 {
        // EXPERIMENT unroll x4 pairs, independent accumulators.
        let mut acc = [0u64; 4];
        let (chunks, rem) = pair_chunks.as_chunks::<4>();
        for c in chunks {
            let g0 = c[0][0] as usize * stride + c[0][1] as usize;
            let g1 = c[1][0] as usize * stride + c[1][1] as usize;
            let g2 = c[2][0] as usize * stride + c[2][1] as usize;
            let g3 = c[3][0] as usize * stride + c[3][1] as usize;
            unsafe {
                std::hint::assert_unchecked(g0 < cost.len());
                std::hint::assert_unchecked(g1 < cost.len());
                std::hint::assert_unchecked(g2 < cost.len());
                std::hint::assert_unchecked(g3 < cost.len());
            }
            acc[0] = acc[0].wrapping_add(cost[g0]);
            acc[1] = acc[1].wrapping_add(cost[g1]);
            acc[2] = acc[2].wrapping_add(cost[g2]);
            acc[3] = acc[3].wrapping_add(cost[g3]);
        }
        sum.codes[0] = sum.codes[0].wrapping_add(
            acc[0]
                .wrapping_add(acc[1])
                .wrapping_add(acc[2])
                .wrapping_add(acc[3]),
        );
        for p in rem {
            let g = p[0] as usize * stride + p[1] as usize;
            unsafe { std::hint::assert_unchecked(g < cost.len()) };
            sum.codes[0] = sum.codes[0].wrapping_add(cost[g]);
        }
        if let Some((x, y)) = tail {
            let g = x as usize * stride + y as usize;
            unsafe { std::hint::assert_unchecked(g < cost.len()) };
            sum.codes[0] = sum.codes[0].wrapping_add(cost[g]);
        }
    } else {
        let mut acc0 = [0u64; 4];
        let mut acc1 = [0u64; 4];
        let (chunks, rem) = pair_chunks.as_chunks::<4>();
        for c in chunks {
            let j0 = 2 * (c[0][0] as usize * stride + c[0][1] as usize);
            let j1 = 2 * (c[1][0] as usize * stride + c[1][1] as usize);
            let j2 = 2 * (c[2][0] as usize * stride + c[2][1] as usize);
            let j3 = 2 * (c[3][0] as usize * stride + c[3][1] as usize);
            unsafe {
                std::hint::assert_unchecked(j0 + 1 < cost.len());
                std::hint::assert_unchecked(j1 + 1 < cost.len());
                std::hint::assert_unchecked(j2 + 1 < cost.len());
                std::hint::assert_unchecked(j3 + 1 < cost.len());
            }
            acc0[0] = acc0[0].wrapping_add(cost[j0]);
            acc1[0] = acc1[0].wrapping_add(cost[j0 + 1]);
            acc0[1] = acc0[1].wrapping_add(cost[j1]);
            acc1[1] = acc1[1].wrapping_add(cost[j1 + 1]);
            acc0[2] = acc0[2].wrapping_add(cost[j2]);
            acc1[2] = acc1[2].wrapping_add(cost[j2 + 1]);
            acc0[3] = acc0[3].wrapping_add(cost[j3]);
            acc1[3] = acc1[3].wrapping_add(cost[j3 + 1]);
        }
        sum.codes[0] = sum.codes[0].wrapping_add(
            acc0[0]
                .wrapping_add(acc0[1])
                .wrapping_add(acc0[2])
                .wrapping_add(acc0[3]),
        );
        sum.codes[1] = sum.codes[1].wrapping_add(
            acc1[0]
                .wrapping_add(acc1[1])
                .wrapping_add(acc1[2])
                .wrapping_add(acc1[3]),
        );
        for p in rem {
            let idx = 2 * (p[0] as usize * stride + p[1] as usize);
            unsafe { std::hint::assert_unchecked(idx + 1 < cost.len()) };
            sum.codes[0] = sum.codes[0].wrapping_add(cost[idx]);
            sum.codes[1] = sum.codes[1].wrapping_add(cost[idx + 1]);
        }
        if let Some((x, y)) = tail {
            let idx = 2 * (x as usize * stride + y as usize);
            unsafe { std::hint::assert_unchecked(idx + 1 < cost.len()) };
            sum.codes[0] = sum.codes[0].wrapping_add(cost[idx]);
            sum.codes[1] = sum.codes[1].wrapping_add(cost[idx + 1]);
        }
    }
}

/// Cheapest table of a class for the pairs whose bits are
/// `to - from` (C `cheapest_in_class`).
fn cheapest_in_class(
    from: &ShineRegionBits,
    to: &ShineRegionBits,
    max: i32,
    bits: &mut i32,
) -> i32 {
    let codes = [
        to.codes[0].wrapping_sub(from.codes[0]),
        to.codes[1].wrapping_sub(from.codes[1]),
    ];
    let choice = &SHINE_HUFFMAN_CHOICE[(max & 15) as usize];
    if max > 15 {
        let low = escape_table(16, max as u32);
        let high = escape_table(24, max as u32);
        let escapes = to.escapes.wrapping_sub(from.escapes);
        let high_bits = (((codes[0] >> 16) & 0xffff) as u32)
            + escapes * SHINE_HUFFMAN_TABLE[high as usize].linbits;
        let low_bits =
            ((codes[0] & 0xffff) as u32) + escapes * SHINE_HUFFMAN_TABLE[low as usize].linbits;
        *bits = (if high_bits < low_bits {
            high_bits
        } else {
            low_bits
        }) as i32;
        return if high_bits < low_bits { high } else { low };
    }
    let mut best = 0usize;
    for t in 1..choice.count as usize {
        let cur = (codes[t >> 2] >> (16 * (t & 3))) & 0xffff;
        let bst = (codes[best >> 2] >> (16 * (best & 3))) & 0xffff;
        if cur < bst {
            best = t;
        }
    }
    *bits = ((codes[best >> 2] >> (16 * (best & 3))) & 0xffff) as i32;
    choice.tables[best] as i32
}

/// Bands of the big values: sfb edges cut at the big values end
/// (C `big_value_bands`).
fn big_value_bands(sfb: &[i32; 23], bigvalues: i32, edge: &mut [i32; 23]) -> i32 {
    let mut bands = 0i32;
    edge[0] = 0;
    while edge[bands as usize] < bigvalues {
        edge[(bands + 1) as usize] = sfb[(bands + 1) as usize].min(bigvalues);
        bands += 1;
    }
    bands
}

/// Running sums over bands of their bits in every class a region
/// can have (C `sum_class_bits`).
fn sum_class_bits(
    ix: &[i32],
    edge: &[i32; 23],
    bands: i32,
    band_max: &[i32; 22],
    classes: &RegionClasses,
    sums: &mut [[ShineRegionBits; 23]; 17],
) {
    let mut present = [false; ESCAPE_CLASS as usize + 1];
    let mut band_class = [0i32; 22];
    for band in 0..bands {
        band_class[band as usize] = class_of(classes, band_max[band as usize]);
        present[band_class[band as usize] as usize] = true;
    }
    for class in 1..=ESCAPE_CLASS {
        if !present[class as usize] {
            continue;
        }
        sums[class as usize][0] = ShineRegionBits::default();
        for band in 0..bands {
            let prev = sums[class as usize][band as usize];
            sums[class as usize][(band + 1) as usize] = prev;
            if band_class[band as usize] <= class {
                let cur = &mut sums[class as usize][(band + 1) as usize];
                add_class_bits(
                    ix,
                    edge[band as usize],
                    edge[(band + 1) as usize],
                    class,
                    cur,
                );
            }
        }
    }
}

/// Cheapest table for bands [first, last) with largest value max
/// (C `region_table`).
fn region_table(
    sums: &[[ShineRegionBits; 23]; 17],
    classes: &RegionClasses,
    max: i32,
    first: i32,
    last: i32,
    bits: &mut i32,
) -> i32 {
    let class = class_of(classes, max);
    unsafe {
        std::hint::assert_unchecked(
            (0..17).contains(&class) && (0..23).contains(&first) && (0..23).contains(&last),
        )
    };
    *bits = 0;
    if max == 0 {
        return 0;
    }
    cheapest_in_class(
        &sums[class as usize][first as usize],
        &sums[class as usize][last as usize],
        max,
        bits,
    )
}

/// A split of the big-value bands into three regions (C
/// `region_split_t`).
#[derive(Debug, Clone, Copy)]
pub struct RegionSplit {
    pub first: i32,
    pub second: i32,
    pub bits: i32,
    pub tables: [i32; 3],
}

/// Cheapest split among every pair of region counts, first found
/// on a tie (C `cheapest_split`).
fn cheapest_split(
    sums: &[[ShineRegionBits; 23]; 17],
    classes: &RegionClasses,
    band_max: &[i32; 22],
    bands: i32,
    count0_out: &mut u32,
    count1_out: &mut u32,
) -> RegionSplit {
    unsafe { std::hint::assert_unchecked(bands <= 22) };
    let mut head_bits = [0i32; 23];
    let mut head_table = [0i32; 23];
    let mut tail_bits = [0i32; 23];
    let mut tail_table = [0i32; 23];
    let mut best = RegionSplit {
        first: 0,
        second: 0,
        bits: -1,
        tables: [0; 3],
    };
    let mut max = 0i32;
    for last in 1..=bands {
        max = band_max[(last - 1) as usize].max(max);
        head_table[last as usize] =
            region_table(sums, classes, max, 0, last, &mut head_bits[last as usize]);
    }
    tail_table[bands as usize] = 0;
    tail_bits[bands as usize] = 0;
    let mut max = 0i32;
    let mut first = bands - 1;
    while first >= 0 {
        max = band_max[first as usize].max(max);
        tail_table[first as usize] = region_table(
            sums,
            classes,
            max,
            first,
            bands,
            &mut tail_bits[first as usize],
        );
        first -= 1;
    }
    for count0 in 0..16i32 {
        let first = if count0 + 1 < bands {
            count0 + 1
        } else {
            bands
        };
        let mut count1 = 0i32;
        let mut max = 0i32;
        let mut reached = first;
        while count1 < 8 && count0 + count1 + 2 <= 22 {
            let second = if first + count1 + 1 < bands {
                first + count1 + 1
            } else {
                bands
            };
            while reached < second {
                max = band_max[reached as usize].max(max);
                reached += 1;
            }
            let mut middle_bits = 0i32;
            let middle_table = region_table(sums, classes, max, first, second, &mut middle_bits);
            let bits = head_bits[first as usize] + middle_bits + tail_bits[second as usize];
            if best.bits < 0 || bits < best.bits {
                best = RegionSplit {
                    first,
                    second,
                    bits,
                    tables: [
                        head_table[first as usize],
                        middle_table,
                        tail_table[second as usize],
                    ],
                };
                *count0_out = count0 as u32;
                *count1_out = count1 as u32;
            }
            count1 += 1;
        }
        // Every later pair gives this same split.
        if first == bands {
            break;
        }
    }
    best
}

/// Huffman bits with the region split of a long granule that takes
/// the fewest bits (C `shine_count_bits_split`).
pub fn shine_count_bits_split(
    ix_ptr: &mut [i32],
    gr: usize,
    ch: usize,
    side_info: &mut SideInfo,
    samplerate_index: i32,
    kernels: i32,
    sums: &mut [[ShineRegionBits; 23]; 17],
) -> i32 {
    let rate = samplerate_index as usize;
    let sfb = &SHINE_SCALE_FACT_BAND_INDEX[rate];
    let bits = count1_region(ix_ptr, GRANULE_SIZE as i32, &mut side_info.gr[gr][ch]);
    let (bigvalues, block_type) = {
        let gi = &side_info.gr[gr][ch];
        ((gi.big_values << 1) as i32, gi.block_type)
    };
    if block_type != 0 || bigvalues == 0 {
        subdivide(gr, ch, side_info, samplerate_index);
        return bits + bigv_tab_select(ix_ptr, gr, ch, side_info, kernels, i32::MAX);
    }
    let classes = all_region_classes();
    let mut edge = [0i32; 23];
    let bands = big_value_bands(sfb, bigvalues, &mut edge);
    let mut band_max = [0i32; 22];
    for band in 0..bands {
        band_max[band as usize] = ix_max(
            ix_ptr,
            edge[band as usize] as usize,
            edge[(band + 1) as usize] as usize,
        );
    }
    let mut signs = 0i32;
    for i in 0..bigvalues {
        signs += (ix_ptr[i as usize] != 0) as i32;
    }
    sum_class_bits(ix_ptr, &edge, bands, &band_max, &classes, sums);
    let (mut count0, mut count1) = (0u32, 0u32);
    let split = cheapest_split(sums, &classes, &band_max, bands, &mut count0, &mut count1);
    let gi = &mut side_info.gr[gr][ch];
    gi.region0_count = count0;
    gi.region1_count = count1;
    gi.address1 = edge[split.first as usize] as u32;
    gi.address2 = edge[split.second as usize] as u32;
    gi.address3 = bigvalues as u32;
    for region in 0..3 {
        gi.table_select[region] = split.tables[region] as u32;
    }
    bits + signs + split.bits
}
