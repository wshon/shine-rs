//! Psychoacoustic model (Shine 4.0 `psy.h`/`psy.c`, doc/psy/).

// The port transliterates psy.c: band loops index parallel arrays
// by band number and helpers take the shared state explicitly, so
// iterator rewrites and argument bundling would only obscure the
// line-by-line correspondence with the C.
#![allow(clippy::needless_range_loop, clippy::too_many_arguments)]

use crate::psy_tables::*;
use crate::tables40::{
    SHINE_SCALE_FACT_BAND_INDEX, SHINE_SCALE_FACT_BAND_INDEX_SHORT, SHINE_SLEN1_TAB,
    SHINE_SLEN2_TAB,
};
use crate::types40::{
    L3loopState, PrivMpeg, Scalefac, ShineGlobalConfig40, SideInfo, BLOCK_NORM, BLOCK_SHORT,
    BLOCK_START, BLOCK_STOP, GRANULE_SIZE, MAX_CHANNELS, MAX_GRANULES, MAX_STEPSIZE,
    SHORT_HEADROOM_STEPS,
};

/// log2 in Q16 of 0 / energies are `PSY_LOG_ZERO`.
pub const PSY_LOG_ZERO: i32 = i32::MIN;
/// Analysis channels: left (or mono), right, mid, side.
pub const PSY_CHANNELS: usize = 4;
pub const PSY_LONG_BANDS: usize = 22;
pub const PSY_SHORT_BANDS: usize = 13;
pub const PSY_PE_HISTORY: usize = 19;
/// Detector granule starts this many samples before the coded granule.
pub const PSY_DETECTOR_OFFSET: usize = 336;
/// Look-ahead in samples beyond the granule being coded.
pub const PSY_LOOKAHEAD: usize = 256;
pub const PSY_INPUT_HISTORY: usize = 608;
/// Spreading rows padded with zeros to a common width.
pub const PSY_SPREAD_ROW: usize = 20;
/// Max partitions, long / short (psy_tables.h).
pub const PSY_NPART_MAX: usize = 68;
pub const PSY_NPART_S_MAX: usize = 57;
pub const PSY_ALLOCATION_BANDS: usize = 3 * PSY_SHORT_BANDS;
pub const PSY_STEP_SLOTS: usize = 16;

pub const PSY_STEP_EMPTY: u8 = 0;
pub const PSY_STEP_QUANTISED: u8 = 1;
pub const PSY_STEP_MEASURED: u8 = 2;

/// Scalar constants from `psy_tables.h` (the generated tables
/// themselves live in `psy_tables`).
pub const PSY_LOG_ONE: i32 = 65536;
pub const PSY_MASK_ADJUST_LOW_RATE: i32 = 24000;
pub const PSY_LOW_MONO_POINTS: usize = 4;
pub const PSY_PEAK_FLOOR: i64 = 65604;
pub const PSY_ATTACK_DECAY: i64 = 10;
pub const PSY_PERIODIC_RATIO: i64 = 111411;
pub const PSY_PERIODIC_CEILING_SUM: i64 = 2624527455;
pub const PSY_PULSE_DIVISOR: i64 = 6;
pub const PSY_LOG2_AVG_MASK_FACTOR: i32 = -65536;
pub const PSY_LOG2_PREECHO_RATIO_1: i32 = 65536;
pub const PSY_LOG2_PREECHO_RATIO_2: i32 = 262144;
pub const PSY_LOG2_MS_SIMILARITY: i32 = 43249;
pub const PSY_INV_SQRT2: i32 = 1518500250;
pub const PSY_DB_TO_LOG2: i32 = 21771;
pub const PSY_ATH_ADAPT_SLOPE: i32 = 4369;
pub const PSY_LOG2_ATH_ADAPT_GAIN: i32 = -98310;
pub const PSY_ADJUST_LOUD: i64 = 67108864;
pub const PSY_ADJUST_SLOPE: i64 = 2095841;
pub const PSY_ADJUST_MIN: i64 = 1342177;
pub const PSY_ADJUST_RELEASE_SLOPE: i64 = 161061274;
pub const PSY_ADJUST_RELEASE_BASE: i64 = 1986422374;
pub const PSY_ADJUST_INITIAL: i64 = 21474836;
pub const PSY_ADJUST_ONE: i64 = 2147483648;
pub const PSY_PE_LONG_BASE: i32 = 71951;
pub const PSY_PE_SHORT_BASE: i32 = 79122;
pub const PSY_LOG10_2: i32 = 19728;
pub const PSY_PE_RATIO_CAP: i32 = 655360;
pub const PSY_LOG2_K_LONG: i32 = -3801079;
pub const PSY_LOG2_K_SHORT: i32 = -3538939;
pub const PSY_LOG2_K_LOUD: i32 = 639296;
pub const PSY_LOG2_XMIN_FLOOR: i32 = -4354118;
pub const PSY_IX_MAX: i32 = 8192;

/// History of an analysis channel (C `psy_channel_t`).
#[derive(Debug, Clone)]
pub struct PsyChannel {
    pub granules_seen: i32,
    pub last_energy: [u64; 576],
    pub last_shift: i32,
    pub nb_1: [i32; PSY_NPART_MAX],
    pub nb_2: [i32; PSY_NPART_MAX],
}

impl Default for PsyChannel {
    fn default() -> Self {
        Self {
            granules_seen: 0,
            last_energy: [0; 576],
            last_shift: 0,
            nb_1: [0; PSY_NPART_MAX],
            nb_2: [0; PSY_NPART_MAX],
        }
    }
}

/// Partition values of one analysis channel's long spectrum
/// (C `psy_partitions_t`).
#[derive(Debug, Clone, Copy)]
pub struct PsyPartitions {
    pub eb: [i32; PSY_NPART_MAX],
    pub max: [i32; PSY_NPART_MAX],
    pub eb_raw: [u64; PSY_NPART_MAX],
    pub shift: i32,
    pub unit: i32,
    pub idx: [i32; PSY_NPART_MAX],
    pub ecb: [i32; PSY_NPART_MAX],
    pub thr: [i32; PSY_NPART_MAX],
}

impl Default for PsyPartitions {
    fn default() -> Self {
        Self {
            eb: [0; PSY_NPART_MAX],
            max: [0; PSY_NPART_MAX],
            eb_raw: [0; PSY_NPART_MAX],
            shift: 0,
            unit: 0,
            idx: [0; PSY_NPART_MAX],
            ecb: [0; PSY_NPART_MAX],
            thr: [0; PSY_NPART_MAX],
        }
    }
}

/// A partition layout, long or short (C `psy_layout_t`); the slice
/// fields point into `psy_tables`. The remaining layout data
/// (spread rows, inverses, band parts, tonal lines, minval, ath)
/// lives in owned arrays on `PsyModel` (the C layout points at
/// them); accessors below select by layout index.
#[derive(Debug, Clone, Default)]
pub struct PsyLayout {
    pub npart: i32,
    pub lines: i32,
    pub bands: i32,
    pub preecho: i32,
    pub log2_k: i32,
    pub start: &'static [i16],
    pub mld: &'static [i32],
    pub masking_lower: &'static [i32],
    pub spread_lo: &'static [u8],
    pub spread_hi: &'static [u8],
}

/// Bands the noise allocation works on (C `psy_bands_t`).
#[derive(Debug, Clone)]
pub struct PsyBands {
    pub is_short: i32,
    pub count: i32,
    pub shaped: i32,
    pub lsf: i32,
    pub preflag: i32,
    pub log2_k: i32,
    pub edge: [i32; PSY_ALLOCATION_BANDS + 1],
    pub xmin: [i32; PSY_ALLOCATION_BANDS],
    pub en: [i32; PSY_ALLOCATION_BANDS],
    pub peak: [i32; PSY_ALLOCATION_BANDS],
}

impl Default for PsyBands {
    fn default() -> Self {
        Self {
            is_short: 0,
            count: 0,
            shaped: 0,
            lsf: 0,
            preflag: 0,
            log2_k: 0,
            edge: [0; PSY_ALLOCATION_BANDS + 1],
            xmin: [0; PSY_ALLOCATION_BANDS],
            en: [0; PSY_ALLOCATION_BANDS],
            peak: [0; PSY_ALLOCATION_BANDS],
        }
    }
}

/// Band quantisation step cache (C `psy_step_cache_t`).
#[derive(Debug, Clone)]
pub struct PsyStepCache {
    pub step: [[i32; PSY_STEP_SLOTS]; PSY_ALLOCATION_BANDS],
    pub max: [[i32; PSY_STEP_SLOTS]; PSY_ALLOCATION_BANDS],
    pub noise: [[i32; PSY_STEP_SLOTS]; PSY_ALLOCATION_BANDS],
    pub state: [[u8; PSY_STEP_SLOTS]; PSY_ALLOCATION_BANDS],
    pub ix: [[u16; 576]; PSY_STEP_SLOTS],
}

impl Default for PsyStepCache {
    fn default() -> Self {
        Self {
            step: [[0; PSY_STEP_SLOTS]; PSY_ALLOCATION_BANDS],
            max: [[0; PSY_STEP_SLOTS]; PSY_ALLOCATION_BANDS],
            noise: [[0; PSY_STEP_SLOTS]; PSY_ALLOCATION_BANDS],
            state: [[0; PSY_STEP_SLOTS]; PSY_ALLOCATION_BANDS],
            ix: [[0; 576]; PSY_STEP_SLOTS],
        }
    }
}

/// The psychoacoustic model state (C `psy_model_t`).
#[derive(Debug, Clone)]
pub struct PsyModel {
    pub rate: i32,
    pub kernels: i32,
    pub npart: i32,
    pub channels: i32,
    pub adapt_ath: i32,
    pub row: Option<&'static PsyBitrateRow>,
    pub low_mono: i32,
    pub low_mono_adjust: [i32; 2],
    pub layout: [PsyLayout; 2],
    pub lowpass: i32,
    pub lowpass_long: [i32; 576],
    pub lowpass_short: [i32; 192],
    pub band_part: [i32; PSY_LONG_BANDS + 1],
    pub tonal_lines: [i16; PSY_NPART_MAX],
    pub tonal_lines_s: [i16; PSY_NPART_S_MAX],
    pub minval: [i32; PSY_NPART_MAX],
    pub ath_part: [i32; PSY_NPART_MAX],
    pub ath_band: [i32; PSY_LONG_BANDS],
    pub spread: [[u32; PSY_SPREAD_ROW]; PSY_NPART_MAX],
    pub spread_inverse: [u32; PSY_NPART_MAX],
    pub xmin_bands: i32,
    pub loudness_weight: [u32; 576],
    pub adjust_factor: i64,
    pub adjust_limit: i64,
    pub channel: [PsyChannel; PSY_CHANNELS],
    pub mid_side: [[[i32; 576]; 2]; 2],
    pub parts: [PsyPartitions; PSY_CHANNELS],
    pub en: [[[i32; PSY_LONG_BANDS]; PSY_CHANNELS]; 2],
    pub thm: [[[i32; PSY_LONG_BANDS]; PSY_CHANNELS]; 2],
    pub pe: [[i32; PSY_CHANNELS]; 2],
    pub energy: [[i32; PSY_CHANNELS]; 2],
    pub loudness: [[i32; 2]; 2],
    pub ms: i32,
    pub forced_short_period: i32,
    pub granule_index: i64,
    pub input: [[i16; PSY_INPUT_HISTORY + 2 * 576]; 2],
    pub last_peaks: [[i64; 2]; PSY_CHANNELS],
    pub last_window_sum: [i64; PSY_CHANNELS],
    pub next_slot0: [i32; PSY_CHANNELS],
    pub last_attacks: [i32; PSY_CHANNELS],
    pub is_short: [i32; 3],
    pub analysis_long: [[[i32; 576]; 2]; 2],
    pub previous_type: u32,
    pub short_lines: [[[[i32; 192]; 3]; 2]; 2],
    pub channel_s: [PsyChannel; PSY_CHANNELS],
    pub band_part_s: [i32; PSY_SHORT_BANDS + 1],
    pub minval_s: [i32; PSY_NPART_S_MAX],
    pub ath_part_s: [i32; PSY_NPART_S_MAX],
    pub spread_s: [[u32; PSY_SPREAD_ROW]; PSY_NPART_S_MAX],
    pub spread_inverse_s: [u32; PSY_NPART_S_MAX],
    pub ath_band_s: [i32; PSY_SHORT_BANDS],
    pub xmin_bands_s: i32,
    pub bands: PsyBands,
    pub steps: PsyStepCache,
    pub region_sums: [[crate::types40::ShineRegionBits; 23]; 17],
    pub en_s: [[[[i32; PSY_SHORT_BANDS]; 3]; PSY_CHANNELS]; 2],
    pub thm_s: [[[[i32; PSY_SHORT_BANDS]; 3]; PSY_CHANNELS]; 2],
    pub last_thm_s: [[[i32; 3]; PSY_SHORT_BANDS]; PSY_CHANNELS],
    pub have_last_thm_s: i32,
    pub pulse: [[[i32; 3]; PSY_CHANNELS]; 3],
    pub next_pulse0: [i32; PSY_CHANNELS],
    pub previous_slot2: [i32; PSY_CHANNELS],
    pub short_used: [i32; 2],
    pub xmin_s: [[[[i32; PSY_SHORT_BANDS]; 3]; 2]; 2],
    pub was_short: i32,
    pub attacks: [[[i32; 4]; PSY_CHANNELS]; 3],
    pub pe_history: [i64; PSY_PE_HISTORY],
    pub pe_filter: i64,
    pub granule_bits: [i32; 2],
    pub reservoir: [i32; 2],
    pub xmin: [[[i32; PSY_LONG_BANDS]; 2]; 2],
    pub last_step: [i32; 2],
}

impl Default for PsyModel {
    fn default() -> Self {
        Self {
            rate: 0,
            kernels: 0,
            npart: 0,
            channels: 0,
            adapt_ath: 0,
            row: None,
            low_mono: 0,
            low_mono_adjust: [0; 2],
            layout: [PsyLayout::default(), PsyLayout::default()],
            lowpass: 0,
            lowpass_long: [0; 576],
            lowpass_short: [0; 192],
            band_part: [0; PSY_LONG_BANDS + 1],
            tonal_lines: [0; PSY_NPART_MAX],
            tonal_lines_s: [0; PSY_NPART_S_MAX],
            minval: [0; PSY_NPART_MAX],
            ath_part: [0; PSY_NPART_MAX],
            ath_band: [0; PSY_LONG_BANDS],
            spread: [[0; PSY_SPREAD_ROW]; PSY_NPART_MAX],
            spread_inverse: [0; PSY_NPART_MAX],
            xmin_bands: 0,
            loudness_weight: [0; 576],
            adjust_factor: 0,
            adjust_limit: 0,
            channel: std::array::from_fn(|_| PsyChannel::default()),
            mid_side: [[[0; 576]; 2]; 2],
            parts: std::array::from_fn(|_| PsyPartitions::default()),
            en: Default::default(),
            thm: Default::default(),
            pe: Default::default(),
            energy: Default::default(),
            loudness: Default::default(),
            ms: 0,
            forced_short_period: 0,
            granule_index: 0,
            input: [[0; PSY_INPUT_HISTORY + 2 * 576]; 2],
            last_peaks: Default::default(),
            last_window_sum: Default::default(),
            next_slot0: Default::default(),
            last_attacks: Default::default(),
            is_short: [0; 3],
            analysis_long: [[[0; 576]; 2]; 2],
            previous_type: 0,
            short_lines: [[[[0; 192]; 3]; 2]; 2],
            channel_s: std::array::from_fn(|_| PsyChannel::default()),
            band_part_s: [0; PSY_SHORT_BANDS + 1],
            minval_s: [0; PSY_NPART_S_MAX],
            ath_part_s: [0; PSY_NPART_S_MAX],
            spread_s: [[0; PSY_SPREAD_ROW]; PSY_NPART_S_MAX],
            spread_inverse_s: [0; PSY_NPART_S_MAX],
            ath_band_s: [0; PSY_SHORT_BANDS],
            xmin_bands_s: 0,
            bands: Default::default(),
            steps: Default::default(),
            region_sums: Default::default(),
            en_s: Default::default(),
            thm_s: Default::default(),
            last_thm_s: Default::default(),
            have_last_thm_s: 0,
            pulse: Default::default(),
            next_pulse0: Default::default(),
            previous_slot2: Default::default(),
            short_used: Default::default(),
            xmin_s: Default::default(),
            was_short: 0,
            attacks: Default::default(),
            pe_history: Default::default(),
            pe_filter: 0,
            granule_bits: Default::default(),
            reservoir: Default::default(),
            xmin: Default::default(),
            last_step: Default::default(),
        }
    }
}

/// Squared MDCT coefficients are below 2^62; each granule shifts
/// them so the largest is below 2^52.
const ENERGY_BITS: i32 = 52;
const ONE: i32 = PSY_LOG_ONE;
const ZERO: i32 = PSY_LOG_ZERO;
const SPREAD_RANGE: i32 = 57;
const SPREAD_SHIFT: u32 = 29;
const SPREAD_INVERSE_BITS: u32 = 16;
const SUB_BLOCK: usize = 64;
const LOG2_PREECHO_ATT0: i32 = -21098;
const PREECHO_LATE: i32 = 23593;
const PREECHO_EARLY: i32 = 11796;
const LOWPASS_NONE_KBPS: i32 = 128;
const JOINT_WIDE_KBPS: i32 = 32;
const LOWPASS_FREE_RATE: i32 = 32000;
const NO_CEILING: i32 = 1 << 28;
/// k[i], Q16, perceptual-entropy smoothing taps (psy.c).
const PE_TAPS: [i32; PSY_PE_HISTORY / 2] =
    [-6812, -12400, -14171, -10218, 0, 15327, 33066, 49599, 61308];
const PE_TAPS_SUM: i64 = 65536 + 2 * 115699;

/// Disjoint borrows of the config fields the psy model works on,
/// split once at each entry point. The C reaches the model (in
/// `config.psy`) through the one global struct; safe Rust cannot
/// borrow the model alongside the whole config, so entry points
/// split the config into these field borrows instead (the
/// earlier port used a raw model pointer for the same job).
pub struct PsyCtx<'a> {
    model: &'a mut PsyModel,
    side_info: &'a mut SideInfo,
    mpeg: &'a mut PrivMpeg,
    wave_channels: i32,
    l3loop: &'a mut L3loopState,
    mdct_freq: &'a mut [[[i32; GRANULE_SIZE]; MAX_GRANULES]; MAX_CHANNELS],
    scalefactor: &'a mut Scalefac,
    resv_size: i32,
    resv_max: i32,
    mean_bits: i32,
}

impl<'a> PsyCtx<'a> {
    /// Split `config` into the borrows above; None at quality 0.
    pub(crate) fn split(config: &'a mut ShineGlobalConfig40) -> Option<PsyCtx<'a>> {
        let model = config.psy.as_deref_mut()?;
        Some(Self::split_fields(
            model,
            &mut config.side_info,
            &mut config.mpeg,
            config.wave.channels,
            &mut config.l3loop,
            &mut config.mdct_freq,
            &mut config.scalefactor,
            config.resv_size,
            config.resv_max,
            config.mean_bits,
        ))
    }

    /// Build the context from already-split config fields (for
    /// callers that also borrow `config.l3_enc` for the ix slice).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn split_fields(
        model: &'a mut PsyModel,
        side_info: &'a mut SideInfo,
        mpeg: &'a mut PrivMpeg,
        wave_channels: i32,
        l3loop: &'a mut L3loopState,
        mdct_freq: &'a mut [[[i32; GRANULE_SIZE]; MAX_GRANULES]; MAX_CHANNELS],
        scalefactor: &'a mut Scalefac,
        resv_size: i32,
        resv_max: i32,
        mean_bits: i32,
    ) -> PsyCtx<'a> {
        PsyCtx {
            model,
            side_info,
            mpeg,
            wave_channels,
            l3loop,
            mdct_freq,
            scalefactor,
            resv_size,
            resv_max,
            mean_bits,
        }
    }
}

/// Number of the highest set bit, x > 0.
fn highest_bit(x: u64) -> i32 {
    debug_assert!(x > 0);
    (63 - x.leading_zeros()) as i32
}

fn log2_q16(x: u64) -> i32 {
    if x == 0 {
        return ZERO;
    }
    let n = highest_bit(x);
    let mantissa = ((x << (63 - n)) >> 32) as u32 & 0x7fff_ffff;
    let index = (mantissa >> 22) as usize;
    // mantissa is masked to 31 bits, so index <= 511 and index + 1
    // stays inside the 513-entry table.
    unsafe { std::hint::assert_unchecked(index < 512) };
    let rest = mantissa & 0x3f_ffff;
    n * ONE
        + PSY_LOG2_TABLE[index]
        + (((PSY_LOG2_TABLE[index + 1] - PSY_LOG2_TABLE[index]) as i64 * rest as i64) >> 22) as i32
}

/// log2 of x in Q16, PSY_LOG_ZERO for 0 (C `shine_psy_log2`).
pub fn shine_psy_log2(x: u64) -> i32 {
    log2_q16(x)
}

/// 2^x in Q30 for x <= 0, interpolated in PSY_EXP2_TABLE.
fn exp2_q30(x: i32) -> u32 {
    let whole = -(x >> 16); // x = -whole + fraction, 0 <= fraction < 1
    let fraction = (x as u32) & 0xffff;
    let index = (fraction >> 7) as usize;
    let rest = fraction & 0x7f;
    if whole > 31 {
        return 0;
    }
    let value = PSY_EXP2_TABLE[index]
        + (((PSY_EXP2_TABLE[index + 1].wrapping_sub(PSY_EXP2_TABLE[index]) as u64) * rest as u64)
            >> 7) as u32;
    // value is 2^fraction in Q30, at most 2^31.
    if whole != 0 {
        value >> whole as u32
    } else {
        value
    }
}

fn log_add(a: i32, b: i32) -> i32 {
    let high = a.max(b);
    let low = a.min(b);
    if low == ZERO {
        return high;
    }
    if low == high {
        return high.wrapping_add(ONE).wrapping_add(PSY_LOG2_TABLE[0]);
    }
    let smaller = exp2_q30(low.wrapping_sub(high));
    let index = (smaller >> 21) as usize;
    let rest = (smaller << 1) & 0x3f_ffff;
    high.wrapping_add(PSY_LOG2_TABLE[index]).wrapping_add(
        (((PSY_LOG2_TABLE[index + 1] - PSY_LOG2_TABLE[index]) as i64 * rest as i64) >> 22) as i32,
    )
}

/// log2(2^a + 2^b) (C `shine_psy_log_add`).
pub fn shine_psy_log_add(a: i32, b: i32) -> i32 {
    log_add(a, b)
}

/// A product with a non-zero factor b.
fn scale(a: i32, b: i32) -> i32 {
    if a == ZERO {
        ZERO
    } else {
        a.wrapping_add(b)
    }
}

fn tonality_index(start: &[i16], first: i32, last: i32, a: u64, m: u64) -> i32 {
    // Callers pass partition bounds within the layout start table.
    unsafe { std::hint::assert_unchecked(first >= 0 && ((last + 1) as usize) < start.len()) };
    let n = (last - first + 1) as u64;
    let lines = start[(last + 1) as usize] as i32 - start[first as usize] as i32 - 1;
    if a == 0 || lines == 0 {
        return 0;
    }
    let idx = 15 * (n * m - a) / (a * lines as u64);
    idx.min(8) as i32
}

fn tonality(
    layout: &PsyLayout,
    tonal_lines: &[i16],
    max_t: &[u64],
    avg_t: &[u64],
    parts: &mut PsyPartitions,
) {
    // Slice lengths match the layout partition count by construction.
    unsafe { std::hint::assert_unchecked(layout.npart as usize <= PSY_NPART_MAX) };
    unsafe {
        std::hint::assert_unchecked(
            max_t.len() >= layout.npart as usize
                && avg_t.len() >= layout.npart as usize
                && tonal_lines.len() >= layout.npart as usize,
        )
    };
    let start = layout.start;
    let last = (layout.npart - 1) as usize;
    if last == 0 {
        parts.idx[0] = tonality_index(start, 0, 0, avg_t[0], max_t[0]);
        return;
    }
    parts.idx[0] = tonality_index(start, 0, 1, avg_t[0] + avg_t[1], max_t[0].max(max_t[1]));
    for b in 1..last {
        // Three partitions span at least 3 lines: only a can be 0.
        let a = avg_t[b - 1] + avg_t[b] + avg_t[b + 1];
        let m = max_t[b - 1].max(max_t[b]).max(max_t[b + 1]);
        let idx = if a != 0 {
            15 * (3 * m - a) / (a * tonal_lines[b] as u64)
        } else {
            0
        };
        parts.idx[b] = idx.min(8) as i32;
    }
    parts.idx[last] = tonality_index(
        start,
        (last - 1) as i32,
        last as i32,
        avg_t[last - 1] + avg_t[last],
        max_t[last - 1].max(max_t[last]),
    );
}

fn energy_shift(peak: u64) -> i32 {
    let bits = if peak != 0 { highest_bit(peak) + 1 } else { 0 };
    if bits > ENERGY_BITS {
        bits - ENERGY_BITS
    } else {
        0
    }
}

/// Magnitudes of the coefficients and the largest.
fn magnitudes(x: &[i32], magnitude: &mut [u32]) -> u32 {
    let mut largest = 0u32;
    for (slot, &v) in magnitude.iter_mut().zip(x.iter()) {
        *slot = v.unsigned_abs();
        if *slot > largest {
            largest = *slot;
        }
    }
    largest
}

/// The line energies of a channel's first granule, which counts
/// twice in the tonality sums.
fn first_line_energies(magnitude: &[u32], shift: u32, energy: &mut [u64], energy_t: &mut [u64]) {
    for (((e, et), &mg), &mg2) in energy
        .iter_mut()
        .zip(energy_t.iter_mut())
        .zip(magnitude.iter())
        .zip(magnitude.iter())
    {
        let _ = mg2;
        let square = mg as u64 * mg as u64;
        *e = square >> shift;
        *et = *e + *e;
    }
}

/// Line energies, partition sums and tonality for one spectrum.
/// Returns the log2 total energy.
#[multiversion::multiversion(targets = "simd")]
fn analyse_in(
    layout: &PsyLayout,
    tonal_lines: &[i16],
    kernels: i32,
    channel: &mut PsyChannel,
    x: &[i32],
    parts: &mut PsyPartitions,
) -> i32 {
    let start = layout.start;
    let lines = layout.lines as usize;
    let npart = layout.npart as usize;
    unsafe { std::hint::assert_unchecked(npart <= PSY_NPART_MAX) };
    unsafe { std::hint::assert_unchecked(lines <= GRANULE_SIZE) };
    let mut max_t = [0u64; PSY_NPART_MAX];
    let mut avg_t = [0u64; PSY_NPART_MAX];
    let mut energy_t = [0u64; GRANULE_SIZE];
    let mut magnitude = [0u32; GRANULE_SIZE];
    let mut total: u64 = 0;
    let largest = magnitudes(&x[..lines], &mut magnitude[..lines]);
    let shift = energy_shift(largest as u64 * largest as u64);
    let mut last_shift = channel.last_shift;
    if channel.granules_seen == 0 {
        last_shift = shift;
    }
    let shift_t = shift.max(last_shift);
    parts.shift = shift;
    parts.unit = layout.log2_k.wrapping_add(shift * ONE);
    if channel.granules_seen != 0 {
        crate::kernels::line_energies_dispatch(
            kernels,
            &magnitude[..lines],
            shift as u32,
            shift_t as u32,
            (shift_t - last_shift) as u32,
            &mut channel.last_energy[..lines],
            &mut energy_t[..lines],
        );
    } else {
        first_line_energies(
            &magnitude[..lines],
            shift as u32,
            &mut channel.last_energy[..lines],
            &mut energy_t[..lines],
        );
    }
    for b in 0..npart {
        let (b_start, b_end) = (start[b] as usize, start[b + 1] as usize);
        if b_end - b_start == 1 {
            let sum = channel.last_energy[b_start];
            parts.eb_raw[b] = sum;
            let v = scale(log2_q16(sum), parts.unit);
            parts.eb[b] = v;
            parts.max[b] = v;
            max_t[b] = energy_t[b_start];
            avg_t[b] = energy_t[b_start];
            total = total.wrapping_add(sum);
            continue;
        }
        let mut sum: u64 = 0;
        let mut sum_t: u64 = 0;
        let mut peak_t: u64 = 0;
        let mut peak: u32 = 0;
        for ((&le, &mg), &et) in channel.last_energy[b_start..b_end]
            .iter()
            .zip(&magnitude[b_start..b_end])
            .zip(&energy_t[b_start..b_end])
        {
            sum = sum.wrapping_add(le);
            peak = peak.max(mg);
            sum_t = sum_t.wrapping_add(et);
            peak_t = peak_t.max(et);
        }
        parts.eb_raw[b] = sum;
        parts.eb[b] = scale(log2_q16(sum), parts.unit);
        parts.max[b] = scale(
            log2_q16((peak as u64 * peak as u64) >> shift as u32),
            parts.unit,
        );
        max_t[b] = peak_t;
        avg_t[b] = sum_t / (b_end - b_start) as u64;
        total = total.wrapping_add(sum);
    }
    channel.last_shift = shift;
    tonality(layout, tonal_lines, &max_t, &avg_t, parts);
    scale(log2_q16(total), parts.unit)
}

/// 2^(x / ONE) for 0 <= x <= SPREAD_RANGE * ONE.
fn linear_energy(x: i32) -> u64 {
    let shift = (x >> 16) + 1 - 30;
    let value = exp2_q30((x & 0xffff) - ONE) as u64;
    if shift >= 0 {
        value << shift as u32
    } else {
        value >> (-shift) as u32
    }
}

/// The spread energy of each partition, before the average masking
/// index, and the sum of the indices it spans.
#[multiversion::multiversion(targets = "simd")]
fn spread_energy(
    layout: &PsyLayout,
    spread_rows: &[[u32; PSY_SPREAD_ROW]],
    parts: &PsyPartitions,
    ecb: &mut [i32],
    idx_sum: &mut [i32],
) {
    let npart = layout.npart as usize;
    // Bounds hints for LLVM: the gather indices below are in
    // range by construction (partition/line counts from tables).
    unsafe { std::hint::assert_unchecked(npart <= PSY_NPART_MAX) };
    let mut energy_high = [0u32; PSY_NPART_MAX + PSY_SPREAD_ROW];
    let mut energy_low = [0u32; PSY_NPART_MAX + PSY_SPREAD_ROW];
    let mut attenuated = [0i32; PSY_NPART_MAX];
    let mut idx_before = [0i32; PSY_NPART_MAX + 1];
    let mut loudest = ZERO;
    for p in 0..npart {
        let pidx = parts.idx[p] as usize;
        unsafe { std::hint::assert_unchecked(pidx < PSY_TAB.len()) };
        attenuated[p] = scale(parts.eb[p], PSY_TAB[pidx]);
        loudest = loudest.max(attenuated[p]);
        idx_before[p + 1] = idx_before[p] + parts.idx[p];
    }
    for p in 0..npart {
        let energy =
            if attenuated[p] == ZERO || attenuated[p].wrapping_sub(loudest) < -SPREAD_RANGE * ONE {
                0
            } else {
                linear_energy(attenuated[p].wrapping_sub(loudest) + SPREAD_RANGE * ONE)
            };
        energy_high[p] = (energy >> SPREAD_SHIFT) as u32;
        energy_low[p] = (energy as u32) & ((1u32 << SPREAD_SHIFT) - 1);
    }
    for b in 0..npart {
        let lo = layout.spread_lo[b] as usize;
        let hi = layout.spread_hi[b] as usize;
        let row = &spread_rows[b];
        let mut sum: u64 = 0;
        unsafe { std::hint::assert_unchecked(lo + PSY_SPREAD_ROW <= energy_high.len()) };
        for ((&eh, &el), &rw) in energy_high[lo..lo + PSY_SPREAD_ROW]
            .iter()
            .zip(energy_low[lo..lo + PSY_SPREAD_ROW].iter())
            .zip(row.iter())
        {
            sum = sum
                .wrapping_add(eh as u64 * rw as u64)
                .wrapping_add((el as u64 * rw as u64) >> SPREAD_SHIFT);
        }
        ecb[b] = if sum != 0 {
            log2_q16(sum)
                .wrapping_add(loudest)
                .wrapping_sub(SPREAD_RANGE * ONE)
        } else {
            ZERO
        };
        idx_sum[b] = idx_before[hi + 1] - idx_before[lo];
    }
}

/// The average index of a row whose indices sum to `sum`.
fn average_index(sum: i32, inverse: u32) -> i32 {
    (((sum as u32).wrapping_mul(inverse)) >> SPREAD_INVERSE_BITS) as i32
}

fn mask_adjust(
    row: &PsyBitrateRow,
    channels: i32,
    low_mono: i32,
    low_mono_adjust: &[i32; 2],
    is_long: bool,
) -> i32 {
    if low_mono != 0 {
        return low_mono_adjust[if is_long { 0 } else { 1 }];
    }
    if channels == 4 {
        return if is_long {
            row.log2_mask_adjust_2ch
        } else {
            row.log2_mask_adjust_short_2ch
        };
    }
    if channels == 2 {
        return if is_long {
            row.log2_mask_adjust_apart
        } else {
            row.log2_mask_adjust_short_apart
        };
    }
    if is_long {
        row.log2_mask_adjust
    } else {
        row.log2_mask_adjust_short
    }
}

/// Spreading, pre-echo limit, tonal ceiling, lowering.
#[multiversion::multiversion(targets = "simd")]
fn threshold_core(
    row: &PsyBitrateRow,
    channels: i32,
    low_mono: i32,
    low_mono_adjust: &[i32; 2],
    previous_type: u32,
    layout: &PsyLayout,
    spread_rows: &[[u32; PSY_SPREAD_ROW]],
    spread_inverse: &[u32],
    minval_arr: &[i32],
    channel: &mut PsyChannel,
    parts: &mut PsyPartitions,
) {
    let adjust = mask_adjust(
        row,
        channels,
        low_mono,
        low_mono_adjust,
        layout.preecho != 0,
    );
    let limit_1 = layout.preecho != 0 && channel.granules_seen >= 1;
    let limit_2 = layout.preecho != 0 && previous_type == BLOCK_NORM && channel.granules_seen >= 2;
    let mut spread_ecb = [0i32; PSY_NPART_MAX];
    let mut idx_sum = [0i32; PSY_NPART_MAX];
    spread_energy(layout, spread_rows, parts, &mut spread_ecb, &mut idx_sum);
    unsafe { std::hint::assert_unchecked(layout.npart as usize <= PSY_NPART_MAX) };
    for b in 0..layout.npart as usize {
        let avg_idx = average_index(idx_sum[b], spread_inverse[b]) as usize;
        unsafe { std::hint::assert_unchecked(avg_idx < PSY_TAB.len()) };
        let avg_mask = PSY_TAB[avg_idx].wrapping_add(PSY_LOG2_AVG_MASK_FACTOR);
        let ecb = scale(spread_ecb[b], avg_mask);
        parts.ecb[b] = ecb;
        let mut thr = ecb;
        if limit_1 && channel.nb_1[b] != ZERO {
            thr = thr.min(channel.nb_1[b].wrapping_add(PSY_LOG2_PREECHO_RATIO_1));
        }
        if limit_2 && channel.nb_2[b] != ZERO {
            thr = thr.min(channel.nb_2[b].wrapping_add(PSY_LOG2_PREECHO_RATIO_2));
        }
        channel.nb_2[b] = channel.nb_1[b];
        channel.nb_1[b] = ecb;
        thr = thr.min(scale(parts.max[b], minval_arr[b].wrapping_add(avg_mask)));
        let lowering = layout.masking_lower[b].wrapping_add(adjust);
        if lowering > 0 {
            thr = scale(thr, lowering);
        }
        thr = thr.min(parts.eb[b]);
        if lowering < 0 {
            thr = scale(thr, lowering);
        }
        parts.thr[b] = thr;
    }
    if channel.granules_seen < 2 {
        channel.granules_seen += 1;
    }
}

fn ath_adjust(row: &PsyBitrateRow, weight: i32, ath: i32) -> i32 {
    let floor = row.log2_ath_floor;
    floor
        .wrapping_add((((weight as i64) * ((ath - floor) as i64)) >> 16) as i32)
        .wrapping_add(PSY_LOG2_ATH_ADAPT_GAIN)
}

/// Per-partition M/S threshold correction.
#[multiversion::multiversion(targets = "simd")]
fn ms_correction_in(
    row: &PsyBitrateRow,
    mld: &[i32],
    ath_part: &[i32],
    parts: &mut [PsyPartitions],
    weight: i32,
    npart: usize,
) {
    unsafe { std::hint::assert_unchecked(npart <= PSY_NPART_MAX) };
    unsafe { std::hint::assert_unchecked(npart <= mld.len()) };
    unsafe { std::hint::assert_unchecked(npart <= ath_part.len()) };
    for b in 0..npart {
        let tl = parts[0].thr[b];
        let tr = parts[1].thr[b];
        let tm = parts[2].thr[b];
        let ts = parts[3].thr[b];
        let ebm = parts[2].eb[b];
        let ebs = parts[3].eb[b];
        let mldb = mld[b];
        let ath = ath_adjust(row, weight, ath_part[b]);
        let (mut rm, mut rs) = (tm, ts);
        if tl <= scale(tr, PSY_LOG2_MS_SIMILARITY) && tr <= scale(tl, PSY_LOG2_MS_SIMILARITY) {
            rm = tm.max(ts.min(scale(ebs, mldb)));
            rs = ts.max(tm.min(scale(ebm, mldb)));
        }
        let tlr = tl.max(ath).min(tr.max(ath));
        let mut m = rm.max(ath);
        let mut s = rs.max(ath);
        let limit = tlr.wrapping_add(row.log2_two_msfix);
        let sum = log_add(m, s);
        if limit < sum {
            m += limit - sum;
            s += limit - sum;
        }
        parts[2].thr[b] = m.min(rm).min(ebm);
        parts[3].thr[b] = s.min(rs).min(ebs);
    }
}

#[multiversion::multiversion(targets = "simd")]
fn band_sums_in(
    layout: &PsyLayout,
    band_part: &[i32],
    parts: &PsyPartitions,
    en: &mut [i32],
    thm: &mut [i32],
) {
    unsafe { std::hint::assert_unchecked((layout.bands as usize) < band_part.len()) };
    unsafe { std::hint::assert_unchecked(layout.bands as usize <= en.len()) };
    for sb in 0..layout.bands as usize {
        let first = band_part[sb] as usize;
        unsafe { std::hint::assert_unchecked(first < parts.eb_raw.len()) };
        let mut energy = parts.eb_raw[first];
        let mut threshold = parts.thr[first];
        for b in first + 1..band_part[sb + 1] as usize {
            unsafe { std::hint::assert_unchecked(b < parts.eb_raw.len()) };
            energy = energy.wrapping_add(parts.eb_raw[b]);
            threshold = log_add(threshold, parts.thr[b]);
        }
        en[sb] = scale(log2_q16(energy), parts.unit);
        thm[sb] = threshold.min(en[sb]);
    }
}

/// Long-block perceptual entropy, Q8.
fn perceptual_entropy(en: &[i32], thm: &[i32]) -> i32 {
    let mut pe = PSY_PE_LONG_BASE;
    for sb in 0..21 {
        if thm[sb] != ZERO && en[sb] > thm[sb] {
            let mut ratio = (((en[sb] - thm[sb]) as i64 * PSY_LOG10_2 as i64) >> 16) as i32;
            if ratio > PSY_PE_RATIO_CAP {
                ratio = PSY_PE_RATIO_CAP;
            }
            pe += (((PSY_PE_LONG[sb] as i64) * ratio as i64) >> 16) as i32;
        }
    }
    pe
}

/// Short-block perceptual entropy, Q8.
fn perceptual_entropy_short(
    en: &[[i32; PSY_SHORT_BANDS]; 3],
    thm: &[[i32; PSY_SHORT_BANDS]; 3],
) -> i32 {
    let mut pe = PSY_PE_SHORT_BASE;
    for j in 0..3 {
        for sb in 0..12 {
            if thm[j][sb] != ZERO && en[j][sb] > thm[j][sb] {
                let mut ratio =
                    (((en[j][sb] - thm[j][sb]) as i64 * PSY_LOG10_2 as i64) >> 16) as i32;
                if ratio > PSY_PE_RATIO_CAP {
                    ratio = PSY_PE_RATIO_CAP;
                }
                pe += (((PSY_PE_SHORT[sb] as i64) * ratio as i64) >> 16) as i32;
            }
        }
    }
    pe
}

fn interp(x: i32, y: i32, r: i32) -> i32 {
    if x == ZERO || y == ZERO {
        return ZERO;
    }
    (((r as i64) * x as i64 + ((ONE - r) as i64) * y as i64) >> 16) as i32
}

fn late_limit(attacks: &[i32], j: usize) -> bool {
    attacks[j] >= 2 || attacks[j + 1] == 1
}
fn early_limit(attacks: &[i32], j: usize) -> bool {
    attacks[j] == 1
}
fn early_limit_2(attacks: &[i32], j: usize, slot2: i32) -> bool {
    !early_limit(attacks, j) && (if j != 0 { attacks[j - 1] } else { slot2 }) == 3
}

fn loudness(model: &PsyModel, x: &[i32; GRANULE_SIZE]) -> i32 {
    let mut peak: u64 = 0;
    let mut sum: u64 = 0;
    for &v in x.iter() {
        let energy = ((v as i64).wrapping_mul(v as i64)) as u64;
        if energy > peak {
            peak = energy;
        }
    }
    if peak == 0 {
        return ZERO;
    }
    let hb = highest_bit(peak);
    let shift = if hb >= 30 { hb - 29 } else { 0 };
    for (&v, &w) in x.iter().zip(model.loudness_weight.iter()) {
        let energy = ((v as i64).wrapping_mul(v as i64)) as u64;
        sum = sum.wrapping_add(((energy >> shift as u32) as u32 as u64) * w as u64);
    }
    scale(
        log2_q16(sum),
        (shift - 32) * ONE + PSY_LOG2_K_LONG + PSY_LOG2_K_LOUD,
    )
}

fn adapt_ath(model: &mut PsyModel, frame_loudness: &[i32], granules: usize) {
    let mut loudest = ZERO;
    for g in 0..granules {
        loudest = loudest.max(frame_loudness[g]);
    }
    loudest = scale(loudest, -ONE);
    let (mut factor, mut limit) = (model.adjust_factor, model.adjust_limit);
    if loudest > -5 * ONE {
        if factor >= PSY_ADJUST_ONE {
            factor = PSY_ADJUST_ONE;
        } else if factor < limit {
            factor = limit;
        }
        limit = PSY_ADJUST_ONE;
    } else {
        let p = if loudest == ZERO {
            0
        } else {
            exp2_q30(loudest.wrapping_add(ONE)) as i64
        };
        let level = ((PSY_ADJUST_SLOPE.wrapping_mul(p)) >> 16).wrapping_add(PSY_ADJUST_MIN);
        if factor >= level {
            factor = (factor.wrapping_mul(
                ((PSY_ADJUST_RELEASE_SLOPE.wrapping_mul(level)) >> 31)
                    .wrapping_add(PSY_ADJUST_RELEASE_BASE),
            )) >> 31;
            if factor < level {
                factor = level;
            }
        } else if limit >= level {
            factor = level;
        } else if factor < limit {
            factor = limit;
        }
        limit = level;
    }
    model.adjust_factor = factor;
    model.adjust_limit = limit;
}

fn ath_weight(model: &PsyModel) -> i32 {
    if model.adapt_ath == 0 {
        return ONE;
    }
    let weight = ONE
        + (((PSY_ATH_ADAPT_SLOPE as i64)
            * ((log2_q16(model.adjust_factor as u64) - 31 * ONE) as i64))
            >> 16) as i32;
    if weight > 0 {
        weight
    } else {
        0
    }
}

/// (L ± R)/√2 scaled: below 2^31 in magnitude by the MDCT headroom.
fn mid_side(sum: i64) -> i64 {
    (sum.wrapping_mul(PSY_INV_SQRT2 as i64) + (1i64 << 30)) >> 31
}

fn mid_side_spectra(left: &[i32], right: &[i32], lines: usize, mid: &mut [i32], side: &mut [i32]) {
    for k in 0..lines {
        let l = left[k] as i64;
        let r = right[k] as i64;
        mid[k] = mid_side(l + r) as i32;
        side[k] = mid_side(l - r) as i32;
    }
}

fn smooth_pe(model: &mut PsyModel, pe_frame: i64) {
    model.pe_history.copy_within(1..PSY_PE_HISTORY, 0);
    model.pe_history[PSY_PE_HISTORY - 1] = pe_frame;
    let history = &model.pe_history;
    let mut filtered = history[PSY_PE_HISTORY / 2] << 16;
    for i in 0..PSY_PE_HISTORY / 2 {
        filtered += PE_TAPS[i] as i64 * (history[i] + history[PSY_PE_HISTORY - 1 - i]);
    }
    model.pe_filter = filtered;
}

fn forced_short(model: &PsyModel, granule: i64) -> bool {
    model.forced_short_period != 0 && granule > 0 && granule % model.forced_short_period as i64 == 0
}

fn magnitude64(x: i64) -> i64 {
    x.unsigned_abs() as i64
}

/// (L ± R)/√2 of a filter output in 32 bits.
fn mid_side_filtered(sum: i32) -> i64 {
    ((sum as i64) * PSY_INV_SQRT2 as i64) >> 27
}

fn mid_side_peaks(left: &[i64; 576], right: &[i64; 576], sign: i64, peaks: &mut [i64; 9]) {
    for i in 0..9 {
        let mut lowest = i32::MAX;
        let mut highest = i32::MIN;
        for n in 0..SUB_BLOCK {
            let sum = ((left[SUB_BLOCK * i + n] + sign * right[SUB_BLOCK * i + n]) >> 4) as i32;
            if sum < lowest {
                lowest = sum;
            }
            if sum > highest {
                highest = sum;
            }
        }
        peaks[i] = PSY_PEAK_FLOOR
            .max(magnitude64(mid_side_filtered(lowest)))
            .max(magnitude64(mid_side_filtered(highest)));
    }
}

/// The nine sub-block peaks of the detector granule starting at
/// `input[start]` (9 samples of history before the window), per
/// analysis channel.
fn sub_block_peaks(
    model: &PsyModel,
    channels: usize,
    start: usize,
    peaks: &mut [[i64; 9]; PSY_CHANNELS],
) {
    let mut h = [[0i64; 576]; 2];
    for c in 0..channels {
        crate::kernels::attack_peaks_dispatch(
            model.kernels,
            &model.input[c][start - 9..],
            &PSY_ATTACK_TAPS,
            &mut h[c],
            &mut peaks[c],
        );
        for i in 0..9 {
            if peaks[c][i] <= PSY_PEAK_FLOOR {
                peaks[c][i] = PSY_PEAK_FLOOR;
            }
        }
    }
    if model.channels == 4 {
        mid_side_peaks(&h[0], &h[1], 1, &mut peaks[2]);
        mid_side_peaks(&h[0], &h[1], -1, &mut peaks[3]);
    }
}

/// Attack slots of one detector granule for analysis channel c.
fn detect_attacks(
    model: &mut PsyModel,
    c: usize,
    peaks_in: &[i64; 9],
    slots: &mut [i32; 4],
    pulse: &mut [i32; 3],
) -> i32 {
    let row = model.row.expect("psy row set by initialise");
    let threshold = if c == 3 {
        row.attack_ratio_side as i64
    } else {
        row.attack_ratio as i64
    };
    let mut sums = [0i64; 4];
    slots[0] = model.next_slot0[c];
    pulse[0] = model.next_pulse0[c];
    sums[0] = model.last_window_sum[c];
    for s in 1..=3usize {
        sums[s] = 0;
        slots[s] = 0;
        for t in 0..3usize {
            let i = 3 * (s - 1) + t;
            let p = peaks_in[i];
            let q = if i >= 2 {
                peaks_in[i - 2]
            } else {
                model.last_peaks[c][i]
            };
            sums[s] += p;
            if slots[s] == 0
                && ((p << 16) > threshold * q || (q << 16) > threshold * PSY_ATTACK_DECAY * p)
            {
                slots[s] = (t + 1) as i32;
            }
        }
    }
    for s in 1..=3usize {
        let p0 = peaks_in[3 * (s - 1)];
        let p1 = peaks_in[3 * (s - 1) + 1];
        let p2 = peaks_in[3 * (s - 1) + 2];
        let sum = p0 + p1 + p2;
        let shift = if PSY_PULSE_DIVISOR * p2 < sum {
            if PSY_PULSE_DIVISOR * p1 < sum {
                2
            } else {
                1
            }
        } else {
            0
        };
        if s < 3 {
            pulse[s] = shift;
        } else {
            model.next_pulse0[c] = shift;
        }
    }
    model.last_peaks[c][0] = peaks_in[7];
    model.last_peaks[c][1] = peaks_in[8];
    model.last_window_sum[c] = sums[3];
    model.next_slot0[c] = slots[3];

    // Periodic signals.
    for s in 1..=3usize {
        let (u, v) = (sums[s - 1], sums[s]);
        if u.max(v) < PSY_PERIODIC_CEILING_SUM
            && (u << 16) < PSY_PERIODIC_RATIO * v
            && (v << 16) < PSY_PERIODIC_RATIO * u
        {
            if s == 1 && slots[0] <= slots[1] {
                slots[0] = 0;
            }
            slots[s] = 0;
        }
    }
    if slots[0] <= model.last_attacks[c] {
        slots[0] = 0;
    }
    let needs_short = model.last_attacks[c] == 3
        || slots[0] != 0
        || slots[1] != 0
        || slots[2] != 0
        || slots[3] != 0;
    if needs_short {
        for s in 1..=3usize {
            if slots[s] != 0 && slots[s - 1] != 0 {
                slots[s] = 0;
            }
        }
    }
    model.last_attacks[c] = slots[2];
    needs_short as i32
}

impl PsyModel {
    /// Thresholds for one channel/parts pair under layout `li`
    /// (0 = long channel/parts, 1 = short channel_s/parts).
    fn threshold_for(&mut self, li: usize, chan: usize, parts: &mut PsyPartitions) {
        let row = self.row.expect("psy row set by initialise");
        let (channels, low_mono, adj, prev_type) = (
            self.channels,
            self.low_mono,
            self.low_mono_adjust,
            self.previous_type,
        );
        let layout = &self.layout[li];
        let spread_rows: &[[u32; PSY_SPREAD_ROW]] = if li == 0 {
            &self.spread
        } else {
            &self.spread_s
        };
        let spread_inverse: &[u32] = if li == 0 {
            &self.spread_inverse
        } else {
            &self.spread_inverse_s
        };
        let minval_arr: &[i32] = if li == 0 {
            &self.minval
        } else {
            &self.minval_s
        };
        let channel = if li == 0 {
            &mut self.channel[chan]
        } else {
            &mut self.channel_s[chan]
        };
        threshold_core(
            row,
            channels,
            low_mono,
            &adj,
            prev_type,
            layout,
            spread_rows,
            spread_inverse,
            minval_arr,
            channel,
            parts,
        );
    }

    /// Short pre-echo control for granule g, analysis channel c.
    fn short_preecho(&mut self, g: usize, c: usize) {
        for sb in 0..PSY_SHORT_BANDS {
            let attacks = self.attacks[g][c];
            let mut last = self.last_thm_s[c][sb];
            if self.have_last_thm_s == 0 {
                last = [self.thm_s[g][c][0][sb]; 3];
            }
            let mut new = [0i32; 3];
            for j in 0..3 {
                let prev = if j != 0 { new[j - 1] } else { last[2] };
                let prev2 = if j == 0 {
                    last[1]
                } else if j == 1 {
                    last[2]
                } else {
                    new[0]
                };
                let mut t = scale(self.thm_s[g][c][j][sb], LOG2_PREECHO_ATT0);
                if late_limit(&attacks, j) {
                    t = t.min(interp(prev, t, PREECHO_LATE));
                }
                if early_limit(&attacks, j) {
                    t = t.min(interp(prev, t, PREECHO_EARLY));
                } else if early_limit_2(&attacks, j, self.previous_slot2[c]) {
                    t = t.min(interp(prev2, t, PREECHO_EARLY));
                }
                new[j] = scale(t, -ONE * self.pulse[g][c][j]);
            }
            for j in 0..3 {
                self.thm_s[g][c][j][sb] = new[j];
                self.last_thm_s[c][sb][j] = new[j];
            }
        }
        self.previous_slot2[c] = self.attacks[g][c][2];
    }

    /// The three short windows of granule g, all analysis channels.
    fn short_model(&mut self, g: usize, _stereo: bool, weight: i32) {
        let mut parts: [PsyPartitions; PSY_CHANNELS] =
            std::array::from_fn(|_| PsyPartitions::default());
        let mut mid = [0i32; 192];
        let mut side = [0i32; 192];
        let channels = self.channels as usize;
        let row = self.row.expect("psy row set by initialise");
        for j in 0..3 {
            if channels == 4 {
                mid_side_spectra(
                    &self.short_lines[0][g][j],
                    &self.short_lines[1][g][j],
                    192,
                    &mut mid,
                    &mut side,
                );
            }
            for c in 0..channels {
                let x: &[i32] = match c {
                    0 => &self.short_lines[0][g][j],
                    1 => &self.short_lines[1][g][j],
                    2 => &mid,
                    _ => &side,
                };
                analyse_in(
                    &self.layout[1],
                    &self.tonal_lines_s,
                    self.kernels,
                    &mut self.channel_s[c],
                    x,
                    &mut parts[c],
                );
                self.threshold_for(1, c, &mut parts[c]);
            }
            if channels == 4 {
                ms_correction_in(
                    row,
                    self.layout[1].mld,
                    &self.ath_part_s,
                    &mut parts,
                    weight,
                    self.layout[1].npart as usize,
                );
            }
            for c in 0..channels {
                band_sums_in(
                    &self.layout[1],
                    &self.band_part_s,
                    &parts[c],
                    &mut self.en_s[g][c][j],
                    &mut self.thm_s[g][c][j],
                );
            }
        }
        for c in 0..channels {
            self.short_preecho(g, c);
        }
        self.have_last_thm_s = 1;
    }

    /// Short history update without thresholds (last window only).
    fn short_history(&mut self, g: usize, _stereo: bool) {
        let mut mid = [0i32; 192];
        let mut side = [0i32; 192];
        if self.channels == 4 {
            mid_side_spectra(
                &self.short_lines[0][g][2],
                &self.short_lines[1][g][2],
                192,
                &mut mid,
                &mut side,
            );
        }
        for c in 0..self.channels as usize {
            let x: &[i32] = match c {
                0 => &self.short_lines[0][g][2],
                1 => &self.short_lines[1][g][2],
                2 => &mid,
                _ => &side,
            };
            let mut magnitude = [0u32; 192];
            let largest = magnitudes(x, &mut magnitude);
            let shift = energy_shift(largest as u64 * largest as u64);
            let channel = &mut self.channel_s[c];
            for k in 0..192 {
                channel.last_energy[k] =
                    (magnitude[k] as u64 * magnitude[k] as u64) >> shift as u32;
            }
            channel.last_shift = shift;
            channel.granules_seen = 2;
            self.previous_slot2[c] = self.attacks[g][c][2];
        }
    }

    /// Allowed distortion, long bands, for coded channel ch from
    /// analysis channel c of granule g.
    fn allowed_distortion(&mut self, weight: i32, c: usize, ch: usize, g: usize) {
        let row = self.row.expect("psy row set by initialise");
        for sb in 0..PSY_LONG_BANDS {
            let en = self.en[g][c][sb];
            if sb >= self.xmin_bands as usize {
                self.xmin[g][ch][sb] = ZERO;
                continue;
            }
            let mut x = en
                .min(ath_adjust(row, weight, self.ath_band[sb]).wrapping_add(PSY_BAND_OFFSET[sb]));
            if en != ZERO {
                x = x.max(scale(self.thm[g][c][sb], PSY_BAND_OFFSET[sb]));
            }
            self.xmin[g][ch][sb] = x.max(PSY_LOG2_XMIN_FLOOR);
        }
    }

    /// Allowed distortion, short bands, for coded channel ch of a
    /// short granule, from analysis channel c.
    fn allowed_distortion_short(&mut self, weight: i32, g: usize, ch: usize, c: usize) {
        let row = self.row.expect("psy row set by initialise");
        for sb in 0..PSY_SHORT_BANDS {
            for j in 0..3 {
                let en = self.en_s[g][c][j][sb];
                if sb >= self.xmin_bands_s as usize {
                    self.xmin_s[g][ch][j][sb] = ZERO;
                    continue;
                }
                let mut x = en.min(
                    ath_adjust(row, weight, self.ath_band_s[sb])
                        .wrapping_add(PSY_BAND_OFFSET_S[sb]),
                );
                if en != ZERO {
                    x = x.max(scale(self.thm_s[g][c][j][sb], PSY_BAND_OFFSET_S[sb]));
                }
                self.xmin_s[g][ch][j][sb] = x.max(PSY_LOG2_XMIN_FLOOR);
            }
            if sb < self.xmin_bands_s as usize {
                for j in 1..3 {
                    if self.xmin_s[g][ch][j - 1][sb] > self.xmin_s[g][ch][j][sb] {
                        let cur = self.xmin_s[g][ch][j][sb]
                            .wrapping_add(PSY_LOG2_TEMPORAL_KEEP[self.rate as usize]);
                        let prev = self.xmin_s[g][ch][j - 1][sb]
                            .wrapping_add(PSY_LOG2_TEMPORAL_DECAY[self.rate as usize]);
                        self.xmin_s[g][ch][j][sb] = log_add(cur, prev);
                    }
                }
            }
        }
    }

    /// Whether the detector granule at `start` makes its coded
    /// granule short, on any analysis channel; stores attacks and
    /// pulse factors for granule g.
    fn detect_granule(&mut self, channels: usize, start: usize, g: usize) -> i32 {
        let mut peaks = [[0i64; 9]; PSY_CHANNELS];
        sub_block_peaks(self, channels, start, &mut peaks);
        let mut needs_short = 0;
        for c in 0..self.channels as usize {
            let mut slots = [0i32; 4];
            let mut pulse = [0i32; 3];
            needs_short |= detect_attacks(self, c, &peaks[c], &mut slots, &mut pulse);
            self.attacks[g][c] = slots;
            self.pulse[g][c] = pulse;
        }
        needs_short
    }
}

fn reads_last_short(model: &PsyModel, g: usize) -> bool {
    for c in 0..model.channels as usize {
        let attacks = &model.attacks[g][c];
        let slot2 = if g != 0 {
            model.attacks[g - 1][c][2]
        } else {
            model.previous_slot2[c]
        };
        if late_limit(attacks, 0)
            || early_limit(attacks, 0)
            || early_limit_2(attacks, 0, slot2)
            || early_limit_2(attacks, 1, slot2)
        {
            return true;
        }
    }
    false
}

/// Which granules of the frame have their short thresholds used.
fn short_thresholds_used(
    model: &PsyModel,
    side_info: &SideInfo,
    granules: usize,
) -> [i32; MAX_GRANULES] {
    let mut used = [0i32; MAX_GRANULES];
    let mut read = reads_last_short(model, granules);
    for g in (0..granules).rev() {
        used[g] = (read || side_info.gr[g][0].block_type == BLOCK_SHORT) as i32;
        read = used[g] != 0 && reads_last_short(model, g);
    }
    used
}

fn code_mid_side(ctx: &mut PsyCtx<'_>, g: usize) {
    if ctx.side_info.gr[g][0].block_type == BLOCK_SHORT {
        for k in 0..GRANULE_SIZE {
            let l = ctx.mdct_freq[0][g][k] as i64;
            let r = ctx.mdct_freq[1][g][k] as i64;
            ctx.mdct_freq[0][g][k] = mid_side(l + r) as i32;
            ctx.mdct_freq[1][g][k] = mid_side(l - r) as i32;
        }
    } else {
        ctx.mdct_freq[0][g] = ctx.model.mid_side[g][0];
        ctx.mdct_freq[1][g] = ctx.model.mid_side[g][1];
    }
}

pub fn shine_psy_frame(config: &mut ShineGlobalConfig40) {
    if let Some(mut ctx) = PsyCtx::split(config) {
        frame_in(&mut ctx);
    }
}

#[multiversion::multiversion(targets = "simd")]
fn frame_in(ctx: &mut PsyCtx<'_>) {
    let granules = ctx.mpeg.granules_per_frame as usize;
    let stereo = ctx.wave_channels == 2;
    let mut frame_loudness = [0i32; MAX_GRANULES];
    let mut pe_lr = 0i32;
    let mut pe_ms = 0i32;

    for g in 0..granules {
        let is_short = ctx.side_info.gr[g][0].block_type == BLOCK_SHORT;
        for ch in 0..ctx.wave_channels as usize {
            ctx.model.loudness[g][ch] = if is_short {
                loudness(ctx.model, &ctx.model.analysis_long[ch][g])
            } else {
                loudness(ctx.model, &ctx.mdct_freq[ch][g])
            };
        }
        frame_loudness[g] = if stereo {
            shine_psy_log_add(ctx.model.loudness[g][0], ctx.model.loudness[g][1])
        } else {
            scale(ctx.model.loudness[g][0], ONE)
        };
    }
    if ctx.model.adapt_ath != 0 {
        adapt_ath(ctx.model, &frame_loudness, granules);
    }
    let weight = ath_weight(ctx.model);
    ctx.model.short_used = short_thresholds_used(ctx.model, ctx.side_info, granules);

    for g in 0..granules {
        let typ = ctx.side_info.gr[g][0].block_type;
        if ctx.model.channels == 4 {
            let (s0, s1): (&[i32; GRANULE_SIZE], &[i32; GRANULE_SIZE]) = if typ == BLOCK_SHORT {
                (
                    &ctx.model.analysis_long[0][g],
                    &ctx.model.analysis_long[1][g],
                )
            } else {
                (&ctx.mdct_freq[0][g], &ctx.mdct_freq[1][g])
            };
            let (ms0, ms1) = ctx.model.mid_side[g].split_at_mut(1);
            mid_side_spectra(s0, s1, GRANULE_SIZE, &mut ms0[0], &mut ms1[0]);
        }
        for c in 0..ctx.model.channels as usize {
            let x: &[i32; GRANULE_SIZE] = match c {
                0 => {
                    if typ == BLOCK_SHORT {
                        &ctx.model.analysis_long[0][g]
                    } else {
                        &ctx.mdct_freq[0][g]
                    }
                }
                1 => {
                    if typ == BLOCK_SHORT {
                        &ctx.model.analysis_long[1][g]
                    } else {
                        &ctx.mdct_freq[1][g]
                    }
                }
                2 => &ctx.model.mid_side[g][0],
                _ => &ctx.model.mid_side[g][1],
            };
            ctx.model.energy[g][c] = analyse_in(
                &ctx.model.layout[0],
                &ctx.model.tonal_lines,
                ctx.model.kernels,
                &mut ctx.model.channel[c],
                x,
                &mut ctx.model.parts[c],
            );
            threshold_core(
                ctx.model.row.expect("psy row set by initialise"),
                ctx.model.channels,
                ctx.model.low_mono,
                &ctx.model.low_mono_adjust,
                ctx.model.previous_type,
                &ctx.model.layout[0],
                &ctx.model.spread,
                &ctx.model.spread_inverse,
                &ctx.model.minval,
                &mut ctx.model.channel[c],
                &mut ctx.model.parts[c],
            );
        }
        if ctx.model.channels == 4 {
            let row = ctx.model.row.expect("psy row set by initialise");
            ms_correction_in(
                row,
                ctx.model.layout[0].mld,
                &ctx.model.ath_part,
                &mut ctx.model.parts,
                weight,
                ctx.model.layout[0].npart as usize,
            );
        }
        for c in 0..ctx.model.channels as usize {
            band_sums_in(
                &ctx.model.layout[0],
                &ctx.model.band_part,
                &ctx.model.parts[c],
                &mut ctx.model.en[g][c],
                &mut ctx.model.thm[g][c],
            );
            let en = ctx.model.en[g][c];
            let thm = ctx.model.thm[g][c];
            ctx.model.pe[g][c] = perceptual_entropy(&en, &thm);
        }
        if ctx.model.short_used[g] != 0 {
            ctx.model.short_model(g, stereo, weight);
        } else {
            ctx.model.short_history(g, stereo);
        }
        if typ == BLOCK_SHORT {
            for c in 0..ctx.model.channels as usize {
                let en = ctx.model.en_s[g][c];
                let thm = ctx.model.thm_s[g][c];
                ctx.model.pe[g][c] = perceptual_entropy_short(&en, &thm);
            }
        }
        if ctx.model.channels == 4 {
            pe_lr += ctx.model.pe[g][0] + ctx.model.pe[g][1];
            pe_ms += ctx.model.pe[g][2] + ctx.model.pe[g][3];
        }
        ctx.model.previous_type = typ;
    }

    // Ties go to M/S.
    ctx.model.ms = if ctx.model.channels == 4 && pe_ms <= pe_lr {
        1
    } else {
        0
    };
    ctx.mpeg.mode_ext = if ctx.model.ms != 0 { 2 } else { 0 };
    if ctx.model.ms != 0 {
        for g in 0..granules {
            code_mid_side(ctx, g);
        }
    }

    let mut pe_frame: i64 = 0;
    for g in 0..granules {
        for ch in 0..ctx.wave_channels as usize {
            let c = if ctx.model.ms != 0 { ch + 2 } else { ch };
            ctx.model.allowed_distortion(weight, c, ch, g);
            if ctx.side_info.gr[g][ch].block_type == BLOCK_SHORT {
                ctx.model.allowed_distortion_short(weight, g, ch, c);
            }
            pe_frame += ctx.model.pe[g][c] as i64;
        }
    }
    smooth_pe(ctx.model, pe_frame);
}

/// eql_w weights from the ATH line, normalised to 2^32.
fn loudness_weights(model: &mut PsyModel, ath_line: &[i32; GRANULE_SIZE]) {
    let mut loudest = ath_line[0];
    for k in 1..GRANULE_SIZE {
        loudest = loudest.min(ath_line[k]);
    }
    let mut total: u64 = 0;
    let mut weight = [0u64; GRANULE_SIZE];
    for k in 0..GRANULE_SIZE {
        weight[k] = exp2_q30(loudest.wrapping_sub(ath_line[k])) as u64;
        total += weight[k];
    }
    for k in 0..GRANULE_SIZE {
        model.loudness_weight[k] = ((weight[k] << 32) / total) as u32;
    }
}

/// The inverse of the width of each spreading row.
fn spread_inverses(npart: usize, lo: &[u8], hi: &[u8], inverse: &mut [u32]) {
    for b in 0..npart {
        let width = (hi[b] - lo[b] + 1) as u32;
        inverse[b] = (1u32 << SPREAD_INVERSE_BITS).div_ceil(width);
    }
}

/// The lines of each partition's tonality neighbourhood, less 1.
fn tonal_lines(npart: usize, start: &[i16], lines: &mut [i16]) {
    for b in 1..npart.saturating_sub(1) {
        lines[b] = start[b + 2] - start[b - 1] - 1;
    }
}

/// A tonal ceiling above any threshold.
fn psy_minval(x_in: i32, lines: i32, depth: i32) -> i32 {
    if lines == 1 {
        return NO_CEILING;
    }
    let mut x = x_in;
    if x > 6 * ONE {
        x = 30 * ONE;
    }
    if x < -depth {
        x = -depth;
    }
    ((((x - 8 * ONE) as i64) * PSY_DB_TO_LOG2 as i64) >> 16) as i32 + shine_psy_log2(lines as u64)
}

/// The spreading rows of a layout, padded with zeros.
fn pad_spreading(
    npart: usize,
    lo: &[u8],
    hi: &[u8],
    offset: &[i16],
    values: &[u32],
    rows: &mut [[u32; PSY_SPREAD_ROW]],
) {
    for b in 0..npart {
        let width = hi[b] as i32 - lo[b] as i32;
        for j in 0..PSY_SPREAD_ROW {
            rows[b][j] = if (j as i32) <= width {
                values[offset[b] as usize + j]
            } else {
                0
            };
        }
    }
}

/// MASK_ADJUST of a one-channel stream at a low rate, linear in
/// bits per sample between the table points.
fn low_mono_adjust(bitrate: i32, samplerate: i32, column: usize) -> i32 {
    let bits = bitrate as i64 * 1_000_000_000 / samplerate as i64;
    let point = &PSY_LOW_MONO_ADJUST;
    let last = PSY_LOW_MONO_POINTS - 1;
    if bits <= point[0][0] as i64 {
        return point[0][column];
    }
    for i in 1..=last {
        if bits <= point[i][0] as i64 {
            return (point[i - 1][column] as i64
                + (point[i][column] - point[i - 1][column]) as i64
                    * (bits - point[i - 1][0] as i64)
                    / (point[i][0] - point[i - 1][0]) as i64) as i32;
        }
    }
    point[last][column]
}

/// The cutoff of the stream in Hz, 0 for none.
fn lowpass_cutoff(config: &ShineGlobalConfig40) -> i32 {
    let cutoff = shine_psy_cutoff(
        config.mpeg.bitrate,
        config.wave.channels,
        config.mpeg.mode == crate::encoder40::SHINE_JOINT_STEREO,
    );
    if config.wave.samplerate <= LOWPASS_FREE_RATE {
        return 0;
    }
    if 40i64 * cutoff as i64 >= 19i64 * config.wave.samplerate as i64 {
        0
    } else {
        cutoff
    }
}

/// The gain of the line centred at (2k + 1) fs / (4 lines), Q15.
fn lowpass_gain(k: i32, lines: i32, samplerate: i32, cutoff: i32) -> i32 {
    let f = (2 * k + 1) as i64 * samplerate as i64;
    let stop = 4i64 * lines as i64 * cutoff as i64;
    let pass = stop * 9 / 10;
    if cutoff == 0 || f <= pass {
        return 1 << 15;
    }
    if f >= stop {
        return 0;
    }
    (((stop - f) << 15) / (stop - pass)) as i32
}

/// The lowpass cutoff of a bitrate in Hz at any sample rate, 0 for
/// none (C `shine_psy_cutoff`).
pub fn shine_psy_cutoff(bitrate: i32, channels: i32, joint: bool) -> i32 {
    const KBPS: [i32; 12] = [8, 16, 24, 28, 32, 40, 48, 56, 64, 80, 96, 112];
    const HZ: [i32; 12] = [
        3000, 7000, 9500, 11000, 11000, 14500, 14500, 17000, 17250, 18000, 19000, 19500,
    ];
    // Twice the bitrate per channel, to keep halves exact.
    let mut rate2 = 2 * bitrate / channels;
    let mut cutoff = HZ[11];
    if joint && (2 * JOINT_WIDE_KBPS..2 * 40).contains(&rate2) {
        rate2 = 2 * 40;
    }
    if rate2 >= 2 * LOWPASS_NONE_KBPS {
        return 0;
    }
    if rate2 <= 2 * KBPS[0] {
        cutoff = HZ[0];
    } else {
        for i in 1..12 {
            if rate2 <= 2 * KBPS[i] {
                cutoff = HZ[i - 1]
                    + (HZ[i] - HZ[i - 1]) * (rate2 - 2 * KBPS[i - 1])
                        / (2 * (KBPS[i] - KBPS[i - 1]));
                break;
            }
        }
    }
    cutoff
}

/// Apply the lowpass gains to a granule's long lines and short
/// windows (C `shine_psy_lowpass`, gains passed explicitly so the
/// caller can split borrows).
pub fn shine_psy_lowpass_lines(
    lowpass_long: &[i32; 576],
    lowpass_short: &[i32; 192],
    has_lowpass: bool,
    long_lines: &mut [i32],
    short_lines: Option<&mut [[i32; 192]; 3]>,
) {
    if !has_lowpass {
        return;
    }
    for k in 0..GRANULE_SIZE {
        long_lines[k] = (((long_lines[k] as i64) * (lowpass_long[k] as i64)) >> 15) as i32;
    }
    if let Some(short) = short_lines {
        for window in 0..3 {
            for k in 0..192 {
                short[window][k] =
                    (((short[window][k] as i64) * (lowpass_short[k] as i64)) >> 15) as i32;
            }
        }
    }
}

/// Copies the frame's input into the model history and sets block
/// types from attack detection (C `shine_psy_block_types`).
/// Returns 1 (the caller then reads the history at stride 1).
pub fn shine_psy_block_types(
    config: &mut ShineGlobalConfig40,
    stride_in: i32,
    bufs: &mut [&[i16]; MAX_CHANNELS],
) -> i32 {
    let Some(mut ctx) = PsyCtx::split(config) else {
        return stride_in;
    };
    block_types_in(&mut ctx, stride_in, bufs)
}

#[multiversion::multiversion(targets = "simd")]
fn block_types_in(ctx: &mut PsyCtx<'_>, stride: i32, bufs: &mut [&[i16]; MAX_CHANNELS]) -> i32 {
    let granules = ctx.mpeg.granules_per_frame as usize;
    let channels = ctx.wave_channels as usize;
    let samples = (granules * GRANULE_SIZE) as i32;
    let first = if ctx.model.granule_index == 0 { 0 } else { 1 };
    for ch in 0..channels {
        ctx.model.input[ch].copy_within(samples as usize..samples as usize + PSY_INPUT_HISTORY, 0);
        let src = bufs[ch];
        let dst = &mut ctx.model.input[ch][PSY_INPUT_HISTORY..PSY_INPUT_HISTORY + samples as usize];
        if stride == 1 {
            dst.copy_from_slice(&src[..samples as usize]);
        } else if stride == 2 {
            // Pairwise copy without the step_by iterator: full
            // pairs first, then the odd tail element (stereo
            // channel 1's source runs one element short).
            let span = (2 * samples as usize).min(src.len());
            let (pairs, rem) = src[..span].as_chunks::<2>();
            let mut done = 0usize;
            for (d, p) in dst.iter_mut().zip(pairs.iter()) {
                *d = p[0];
                done += 1;
            }
            if done < samples as usize {
                if let Some(&last) = rem.first() {
                    dst[done] = last;
                }
            }
        } else {
            for (d, s) in dst.iter_mut().zip(src.iter().step_by(stride as usize)) {
                *d = *s;
            }
        }
    }
    ctx.model.is_short[0] = ctx.model.is_short[granules];
    ctx.model.attacks[0] = ctx.model.attacks[granules];
    ctx.model.pulse[0] = ctx.model.pulse[granules];
    for g in first..=(granules as i32) {
        let start = (PSY_INPUT_HISTORY as i32
            - PSY_LOOKAHEAD as i32
            - crate::psy::PSY_DETECTOR_OFFSET as i32)
            + g * GRANULE_SIZE as i32;
        ctx.model.is_short[g as usize] =
            ctx.model
                .detect_granule(channels, start as usize, g as usize);
    }
    if ctx.model.forced_short_period != 0 {
        for g in 0..=granules {
            let forced = forced_short(ctx.model, ctx.model.granule_index + g as i64);
            ctx.model.is_short[g] = forced as i32;
        }
    }
    for g in 0..granules {
        let before = ctx.model.was_short;
        let after = ctx.model.is_short[g + 1];
        let typ = if ctx.model.is_short[g] != 0 || (before != 0 && after != 0) {
            BLOCK_SHORT
        } else if after != 0 {
            BLOCK_START
        } else if before != 0 {
            BLOCK_STOP
        } else {
            BLOCK_NORM
        };
        for ch in 0..channels {
            ctx.side_info.gr[g][ch].block_type = typ;
        }
        ctx.model.was_short = ctx.model.is_short[g];
    }
    ctx.model.granule_index += granules as i64;
    1
}

/// Allocate the model of an encoder, or leave `config.psy` None at
/// quality 0 (C `shine_psy_initialise`).
pub fn shine_psy_initialise(config: &mut ShineGlobalConfig40) -> i32 {
    config.psy = None;
    if config.quality == 0 {
        return 0;
    }
    let rate = config.mpeg.samplerate_index;
    let rate_us = rate as usize;
    let sfb = &SHINE_SCALE_FACT_BAND_INDEX[rate_us];
    let start = &PSY_PART_START[rate_us];
    let mut model = Box::new(PsyModel::default());
    model.rate = rate;
    model.kernels = config.kernels;
    model.npart = PSY_NPART[rate_us] as i32;
    model.channels =
        if config.wave.channels == 2 && config.mpeg.mode == crate::encoder40::SHINE_JOINT_STEREO {
            4
        } else {
            config.wave.channels
        };
    model.adapt_ath = 1;
    model.adjust_factor = PSY_ADJUST_INITIAL;
    for c in 0..PSY_CHANNELS {
        model.last_peaks[c] = [PSY_PEAK_FLOOR; 2];
        model.last_window_sum[c] = 3 * PSY_PEAK_FLOOR;
    }
    for i in 0..PSY_PE_HISTORY {
        model.pe_history[i] =
            (700i64 << 8) * config.mpeg.granules_per_frame as i64 * config.wave.channels as i64;
    }
    model.adjust_limit = PSY_ADJUST_ONE;

    // Nearest table bitrate, ties to the higher one.
    let mut row = 0usize;
    for i in 1..PSY_BITRATE_ROWS.len() {
        if 2 * config.mpeg.bitrate >= PSY_BITRATE_ROWS[i - 1].kbps + PSY_BITRATE_ROWS[i].kbps {
            row = i;
        }
    }
    model.row = Some(&PSY_BITRATE_ROWS[row]);
    let row_ref: &'static PsyBitrateRow = model.row.unwrap();
    model.low_mono = if model.channels == 1 && config.wave.samplerate <= PSY_MASK_ADJUST_LOW_RATE {
        1
    } else {
        0
    };
    for column in 1..=2usize {
        model.low_mono_adjust[column - 1] =
            low_mono_adjust(config.mpeg.bitrate, config.wave.samplerate, column);
    }

    let mut ath_line = [0i32; GRANULE_SIZE];
    for k in 0..GRANULE_SIZE {
        ath_line[k] = PSY_ATH_LINE[rate_us][k]
            + (((PSY_ATH_LINE_CURVE[rate_us][k] as i64) * (row_ref.ath_curve as i64)) >> 16) as i32;
    }
    loudness_weights(&mut model, &ath_line);

    {
        let mut sb = 0usize;
        for b in 0..model.npart as usize {
            let lines = start[b + 1] - start[b];
            let x = 2 * PSY_PART_BVAL[rate_us][b] - 20 * ONE;
            model.minval[b] = psy_minval(x, lines as i32, row_ref.minval_depth);
            let mut ath = ZERO;
            for k in start[b]..start[b + 1] {
                let k = k as usize;
                if ath == ZERO || ath_line[k] < ath {
                    ath = ath_line[k];
                }
            }
            model.ath_part[b] = ath.wrapping_add(row_ref.log2_ath_offset);
            while (sfb[sb] as usize) < (start[b] as usize) {
                sb += 1;
            }
            if (sfb[sb] as usize) == (start[b] as usize) {
                model.band_part[sb] = b as i32;
            }
        }
    }
    model.band_part[PSY_LONG_BANDS] = model.npart;
    for sb in 0..PSY_LONG_BANDS {
        let mut ath = ath_line[sfb[sb] as usize];
        for k in (sfb[sb] + 1)..sfb[sb + 1] {
            ath = ath.min(ath_line[k as usize]);
        }
        model.ath_band[sb] = ath.wrapping_add(row_ref.log2_ath_offset);
    }
    model.xmin_bands = if config.wave.samplerate <= 8000 {
        17
    } else {
        21
    };
    {
        let cutoff = lowpass_cutoff(config);
        model.lowpass = if cutoff != 0 { 1 } else { 0 };
        for k in 0..GRANULE_SIZE {
            model.lowpass_long[k] = lowpass_gain(
                k as i32,
                GRANULE_SIZE as i32,
                config.wave.samplerate,
                cutoff,
            );
        }
        for k in 0..192 {
            model.lowpass_short[k] = lowpass_gain(k as i32, 192, config.wave.samplerate, cutoff);
        }
    }

    {
        let sfb_s = &SHINE_SCALE_FACT_BAND_INDEX_SHORT[rate_us];
        let start_s = &PSY_PART_START_S[rate_us];
        let mut ath_s = [0i32; 192];
        for k in 0..192 {
            ath_s[k] = PSY_ATH_LINE_S[rate_us][k]
                + (((PSY_ATH_LINE_CURVE_S[rate_us][k] as i64) * (row_ref.ath_curve as i64)) >> 16)
                    as i32;
        }
        let mut sb = 0usize;
        for b in 0..PSY_NPART_S[rate_us] as usize {
            let x = PSY_PART_MINVAL_X_S[rate_us][b];
            let mut ath = ath_s[start_s[b] as usize];
            model.minval_s[b] = psy_minval(
                x,
                (start_s[b + 1] - start_s[b]) as i32,
                row_ref.minval_depth,
            );
            for k in (start_s[b] + 1)..start_s[b + 1] {
                ath = ath.min(ath_s[k as usize]);
            }
            model.ath_part_s[b] = ath.wrapping_add(row_ref.log2_ath_offset);
            while (sfb_s[sb] as usize) < (start_s[b] as usize) {
                sb += 1;
            }
            if (sfb_s[sb] as usize) == (start_s[b] as usize) {
                model.band_part_s[sb] = b as i32;
            }
        }
        model.band_part_s[PSY_SHORT_BANDS] = PSY_NPART_S[rate_us] as i32;
        for sb in 0..PSY_SHORT_BANDS {
            let mut ath = ath_s[sfb_s[sb] as usize];
            for k in (sfb_s[sb] + 1)..sfb_s[sb + 1] {
                ath = ath.min(ath_s[k as usize]);
            }
            model.ath_band_s[sb] = ath.wrapping_add(row_ref.log2_ath_offset);
        }
        model.xmin_bands_s = if config.wave.samplerate <= 8000 {
            9
        } else {
            12
        };
    }
    pad_spreading(
        PSY_NPART_S[rate_us] as usize,
        &PSY_SPREAD_LO_S[rate_us],
        &PSY_SPREAD_HI_S[rate_us],
        &PSY_SPREAD_OFFSET_S[rate_us],
        &PSY_SPREAD_S[rate_us],
        &mut model.spread_s,
    );
    pad_spreading(
        model.npart as usize,
        &PSY_SPREAD_LO[rate_us],
        &PSY_SPREAD_HI[rate_us],
        &PSY_SPREAD_OFFSET[rate_us],
        &PSY_SPREAD[rate_us],
        &mut model.spread,
    );
    tonal_lines(
        PSY_NPART_S[rate_us] as usize,
        &PSY_PART_START_S[rate_us],
        &mut model.tonal_lines_s,
    );
    tonal_lines(
        model.npart as usize,
        &PSY_PART_START[rate_us],
        &mut model.tonal_lines,
    );
    spread_inverses(
        PSY_NPART_S[rate_us] as usize,
        &PSY_SPREAD_LO_S[rate_us],
        &PSY_SPREAD_HI_S[rate_us],
        &mut model.spread_inverse_s,
    );
    spread_inverses(
        model.npart as usize,
        &PSY_SPREAD_LO[rate_us],
        &PSY_SPREAD_HI[rate_us],
        &mut model.spread_inverse,
    );
    model.layout[1] = PsyLayout {
        npart: PSY_NPART_S[rate_us] as i32,
        lines: 192,
        bands: PSY_SHORT_BANDS as i32,
        preecho: 0,
        log2_k: PSY_LOG2_K_SHORT,
        start: &PSY_PART_START_S[rate_us],
        mld: &PSY_PART_MLD_S[rate_us],
        masking_lower: &PSY_PART_MASKING_LOWER_S[rate_us],
        spread_lo: &PSY_SPREAD_LO_S[rate_us],
        spread_hi: &PSY_SPREAD_HI_S[rate_us],
    };
    model.layout[0] = PsyLayout {
        npart: model.npart,
        lines: GRANULE_SIZE as i32,
        bands: PSY_LONG_BANDS as i32,
        preecho: 1,
        log2_k: PSY_LOG2_K_LONG,
        start: &PSY_PART_START[rate_us],
        mld: &PSY_PART_MLD[rate_us],
        masking_lower: &PSY_PART_MASKING_LOWER[rate_us],
        spread_lo: &PSY_SPREAD_LO[rate_us],
        spread_hi: &PSY_SPREAD_HI[rate_us],
    };
    config.psy = Some(model);
    0
}

/// Scalefactors being allocated (C `scalefactors_t` in psy.c).
#[derive(Debug, Clone, Copy)]
pub struct Scalefactors {
    pub sf: [i32; PSY_ALLOCATION_BANDS],
    pub scale: i32,
    pub pre: i32,
}

impl Default for Scalefactors {
    fn default() -> Self {
        Self {
            sf: [0; PSY_ALLOCATION_BANDS],
            scale: 0,
            pre: 0,
        }
    }
}

/// Dequantiser parameters of one step size (C `dequantiser_t`).
#[derive(Debug, Clone, Copy)]
struct Dequantiser {
    quarter: u64,
    half: u64,
    right: i32,
    left: i32,
}

/// Inner loops per granule: bounds the encoding time.
const OUTER_ATTEMPTS: usize = 8;
/// The lowest step size the quantizer takes.
const STEP_MIN: i32 = -120;
/// A band that cannot be over has no need.
const NEED_NONE: i32 = i32::MIN;
/// The largest part2_3_length, 12 bits.
const PART2_3_MAX: i32 = 4095;
/// A granule takes at most 1/2 of the reservoir.
const RESV_SPEND_SHIFT: u32 = 1;
/// Channel weights compared 30 octaves down from the larger.
const SPLIT_OCTAVES: i32 = 30;
/// PREFLAG_SHARE = 4/5 of the bands from this one up can be over.
const PREFLAG_FIRST_BAND: i32 = 11;
/// The highest bitrate with preflag in MPEG-2 and 2.5.
const PREFLAG_LSF_KBPS: i32 = 40;
/// What preflag adds to the long-band scalefactors (ISO 11172-3 B.6).
const PRETAB: [i32; PSY_LONG_BANDS] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 3, 3, 3, 2, 0,
];

fn largest_scalefactor(bands: &PsyBands, sb: usize) -> i32 {
    if bands.is_short != 0 {
        return if sb < 18 { 15 } else { 7 };
    }
    if bands.lsf != 0 && bands.preflag != 0 {
        return if sb <= 10 { 7 } else { 3 };
    }
    if sb <= 10 {
        15
    } else {
        7
    }
}

/// The bands of coded channel ch of granule gr, for the allocation:
/// the long bands, or each short band of each window in coded order.
fn select_band_layout(ctx: &mut PsyCtx<'_>, gr: usize, ch: usize) {
    let rate = ctx.mpeg.samplerate_index as usize;
    let c = if ctx.model.ms != 0 { ch + 2 } else { ch };
    ctx.model.bands.is_short = (ctx.side_info.gr[gr][ch].block_type == BLOCK_SHORT) as i32;
    if ctx.model.bands.is_short == 0 {
        ctx.model.bands.count = PSY_LONG_BANDS as i32;
        ctx.model.bands.shaped = ctx.model.xmin_bands;
        ctx.model.bands.log2_k = PSY_LOG2_K_LONG;
        ctx.model.bands.edge[..=PSY_LONG_BANDS].copy_from_slice(&SHINE_SCALE_FACT_BAND_INDEX[rate]);
        for sb in 0..PSY_LONG_BANDS {
            ctx.model.bands.xmin[sb] = ctx.model.xmin[gr][ch][sb];
            ctx.model.bands.en[sb] = ctx.model.en[gr][c][sb];
        }
        return;
    }
    ctx.model.bands.count = (3 * PSY_SHORT_BANDS) as i32;
    ctx.model.bands.shaped = 3 * ctx.model.xmin_bands_s;
    ctx.model.bands.log2_k = PSY_LOG2_K_SHORT;
    let sfb = &SHINE_SCALE_FACT_BAND_INDEX_SHORT[rate];
    for sb in 0..PSY_SHORT_BANDS {
        let width = sfb[sb + 1] - sfb[sb];
        for window in 0..3 {
            ctx.model.bands.edge[3 * sb + window] = 3 * sfb[sb] + window as i32 * width;
            ctx.model.bands.xmin[3 * sb + window] = ctx.model.xmin_s[gr][ch][window][sb];
            ctx.model.bands.en[3 * sb + window] = ctx.model.en_s[gr][c][window][sb];
        }
    }
    ctx.model.bands.edge[3 * PSY_SHORT_BANDS] = GRANULE_SIZE as i32;
}

fn uses_preflag(bands: &PsyBands) -> bool {
    if bands.is_short != 0 || bands.shaped <= PREFLAG_FIRST_BAND {
        return false;
    }
    let mut audible = 0;
    for sb in PREFLAG_FIRST_BAND..bands.shaped {
        audible += (bands.xmin[sb as usize] < bands.en[sb as usize]) as i32;
    }
    5 * audible >= 4 * (bands.shaped - PREFLAG_FIRST_BAND)
}

/// Also empties the step cache, which holds the bands of one channel.
fn select_bands(ctx: &mut PsyCtx<'_>, gr: usize, ch: usize) {
    ctx.model.steps.state = [[PSY_STEP_EMPTY; PSY_STEP_SLOTS]; PSY_ALLOCATION_BANDS];
    select_band_layout(ctx, gr, ch);
    ctx.model.bands.lsf = (ctx.mpeg.version != crate::encoder40::SHINE_MPEG_I) as i32;
    ctx.model.bands.preflag = (uses_preflag(&ctx.model.bands)
        && (ctx.model.bands.lsf == 0 || ctx.mpeg.bitrate <= PREFLAG_LSF_KBPS))
        as i32;
    let count = ctx.model.bands.count;
    for sb in 0..count as usize {
        let (begin, end) = (ctx.model.bands.edge[sb], ctx.model.bands.edge[sb + 1]);
        ctx.model.bands.peak[sb] = crate::l3loop40::shine_band_peak(begin, end, &ctx.l3loop.xrabs);
    }
}

fn bits_for(mut value: i32) -> i32 {
    let mut bits = 0;
    while value != 0 {
        bits += 1;
        value >>= 1;
    }
    bits
}

fn group_max(sf: &[i32], first: usize, last: usize) -> i32 {
    let mut max = 0;
    for sb in first..=last {
        if sf[sb] > max {
            max = sf[sb];
        }
    }
    max
}

/// The cheapest coding of the scalefactors; returns part2_length.
fn scalefactor_coding(bands: &PsyBands, s: &Scalefactors, mpeg1: bool, compress: &mut u32) -> i32 {
    if bands.is_short != 0 {
        let mut slen = [0i32; 4];
        for group in 0..4 {
            slen[group] = bits_for(group_max(&s.sf, 9 * group, 9 * group + 8));
        }
        if mpeg1 {
            let need1 = slen[0].max(slen[1]);
            let need2 = slen[2].max(slen[3]);
            let mut best = -1;
            for c in 0..16usize {
                if SHINE_SLEN1_TAB[c] >= need1 && SHINE_SLEN2_TAB[c] >= need2 {
                    let bits = 18 * (SHINE_SLEN1_TAB[c] + SHINE_SLEN2_TAB[c]);
                    if best < 0 || bits < best {
                        best = bits;
                        *compress = c as u32;
                    }
                }
            }
            return best;
        }
        *compress = (((5 * slen[0] + slen[1]) << 4) + (slen[2] << 2) + slen[3]) as u32;
        return 9 * (slen[0] + slen[1] + slen[2] + slen[3]);
    }
    if mpeg1 {
        let need1 = bits_for(group_max(&s.sf, 0, 10));
        let need2 = bits_for(group_max(&s.sf, 11, 20));
        let mut best = -1;
        for c in 0..16usize {
            if SHINE_SLEN1_TAB[c] >= need1 && SHINE_SLEN2_TAB[c] >= need2 {
                let bits = 11 * SHINE_SLEN1_TAB[c] + 10 * SHINE_SLEN2_TAB[c];
                if best < 0 || bits < best {
                    best = bits;
                    *compress = c as u32;
                }
            }
        }
        return best;
    }
    if s.pre != 0 {
        let slen1 = bits_for(group_max(&s.sf, 0, 10));
        let slen2 = bits_for(group_max(&s.sf, 11, 20));
        *compress = (500 + 3 * slen1 + slen2) as u32;
        return 11 * slen1 + 10 * slen2;
    }
    let slen = [
        bits_for(group_max(&s.sf, 0, 5)),
        bits_for(group_max(&s.sf, 6, 10)),
        bits_for(group_max(&s.sf, 11, 15)),
        bits_for(group_max(&s.sf, 16, 20)),
    ];
    *compress = (((5 * slen[0] + slen[1]) << 4) + (slen[2] << 2) + slen[3]) as u32;
    6 * slen[0] + 5 * (slen[1] + slen[2] + slen[3])
}

/// A short block's global_gain is SHORT_HEADROOM_STEPS above its step.
fn largest_step(block_type: u32) -> i32 {
    MAX_STEPSIZE
        - if block_type == BLOCK_SHORT {
            SHORT_HEADROOM_STEPS
        } else {
            0
        }
}

#[inline(always)]
fn band_step(q: i32, s: &Scalefactors, sb: usize) -> i32 {
    // Callers iterate sb over bands.count (<= PSY_ALLOCATION_BANDS);
    // pre is set only on long blocks (uses_preflag), where sb < 22.
    unsafe { std::hint::assert_unchecked(sb < PSY_ALLOCATION_BANDS) };
    let pre = if s.pre != 0 {
        unsafe { std::hint::assert_unchecked(sb < PRETAB.len()) };
        PRETAB[sb]
    } else {
        0
    };
    q - 2 * (1 + s.scale) * (s.sf[sb] + pre)
}

fn step_slot(step: i32) -> usize {
    (step & (PSY_STEP_SLOTS as i32 - 1)) as usize
}

fn step_cached(cache: &PsyStepCache, sb: usize, step: i32) -> bool {
    // sb iterates bands.count; slot is masked to PSY_STEP_SLOTS.
    unsafe { std::hint::assert_unchecked(sb < PSY_ALLOCATION_BANDS) };
    cache.state[sb][step_slot(step)] != PSY_STEP_EMPTY && cache.step[sb][step_slot(step)] == step
}

/// Quantises band sb at a step, from the cache when it holds it.
/// Returns the band's largest ix. A band past IX_MAX is not kept.
#[inline(always)]
fn quantize_band(ctx: &mut PsyCtx<'_>, ix: &mut [i32], sb: usize, step: i32) -> i32 {
    let slot = step_slot(step);
    // sb iterates bands.count; edge values are line indices within
    // the granule by table construction.
    unsafe { std::hint::assert_unchecked(sb < PSY_ALLOCATION_BANDS) };
    let (first, end, peak) = (
        ctx.model.bands.edge[sb],
        ctx.model.bands.edge[sb + 1],
        ctx.model.bands.peak[sb],
    );
    unsafe {
        std::hint::assert_unchecked(
            (first as usize) <= (end as usize)
                && (end as usize) <= GRANULE_SIZE
                && (end as usize) <= ix.len(),
        )
    };
    if step_cached(&ctx.model.steps, sb, step) {
        let cached = &ctx.model.steps.ix[slot];
        let dst = ix;
        // Fixed 8-wide chunks: the widening copy vectorises
        // (pmovzxwd) where the dynamic-trip loop stays scalar.
        let (dch, drem) = dst[first as usize..end as usize].as_chunks_mut::<8>();
        let (sch, srem) = cached[first as usize..end as usize].as_chunks::<8>();
        for (d, s) in dch.iter_mut().zip(sch) {
            let wide: [i32; 8] = core::array::from_fn(|i| s[i] as i32);
            d.copy_from_slice(&wide);
        }
        for (d, s) in drem.iter_mut().zip(srem) {
            *d = *s as i32;
        }
        return ctx.model.steps.max[sb][slot];
    }
    let max = crate::l3loop40::shine_quantize_band(ix, first, end, step, peak, ctx.l3loop);
    ctx.model.steps.state[sb][slot] = PSY_STEP_EMPTY;
    if max > PSY_IX_MAX {
        return max;
    }
    {
        let src = ix;
        let (dch, drem) =
            ctx.model.steps.ix[slot][first as usize..end as usize].as_chunks_mut::<8>();
        let (sch, srem) = src[first as usize..end as usize].as_chunks::<8>();
        for (d, s) in dch.iter_mut().zip(sch) {
            let narrow: [u16; 8] = core::array::from_fn(|i| s[i] as u16);
            d.copy_from_slice(&narrow);
        }
        for (d, s) in drem.iter_mut().zip(srem) {
            *d = *s as u16;
        }
    }
    ctx.model.steps.step[sb][slot] = step;
    ctx.model.steps.max[sb][slot] = max;
    ctx.model.steps.state[sb][slot] = PSY_STEP_QUANTISED;
    max
}

/// Every band at its own step (q field). Returns the largest ix,
/// above IX_MAX when a step is too small or below the exact range.
#[multiversion::multiversion(targets = "simd")]
fn quantize_granule_to(
    ctx: &mut PsyCtx<'_>,
    ix: &mut [i32],
    q: i32,
    s: &Scalefactors,
    end: &mut i32,
) -> i32 {
    let (count, edges) = (ctx.model.bands.count, ctx.model.bands.edge);
    let mut max = 0;
    *end = 0;
    for sb in 0..count as usize {
        let step = band_step(q, s, sb);
        if step < STEP_MIN {
            return PSY_IX_MAX + 1;
        }
        let band_max = quantize_band(ctx, ix, sb, step);
        if band_max > max {
            max = band_max;
        }
        if band_max != 0 {
            *end = edges[sb + 1];
        }
    }
    max
}

fn quantize_granule(ctx: &mut PsyCtx<'_>, ix: &mut [i32], q: i32, s: &Scalefactors) -> i32 {
    let mut end = 0;
    quantize_granule_to(ctx, ix, q, s, &mut end)
}

/// The Huffman bits of the granule at step size q, or -1 if it
/// does not fit the budget.
fn bits_at(
    ctx: &mut PsyCtx<'_>,
    ix: &mut [i32],
    gr: usize,
    ch: usize,
    budget: i32,
    s: &Scalefactors,
    q: i32,
) -> i32 {
    let mut end = 0;
    if quantize_granule_to(ctx, ix, q, s, &mut end) > PSY_IX_MAX {
        return -1;
    }
    let bits = crate::l3loop40::shine_count_bits_up_to(
        ix,
        end,
        gr,
        ch,
        ctx.side_info,
        ctx.mpeg.samplerate_index,
        ctx.model.kernels,
        budget,
    );
    if bits <= budget {
        bits
    } else {
        -1
    }
}

/// A step size whose granule fits the budget while the next
/// smaller one does not, searched by widening from `start` then
/// bisecting. Returns the Huffman bits, or -1 when it does not fit
/// even at the largest step size.
fn fit(
    ctx: &mut PsyCtx<'_>,
    ix: &mut [i32],
    gr: usize,
    ch: usize,
    budget: i32,
    s: &Scalefactors,
    start: i32,
    q_out: &mut i32,
) -> i32 {
    let largest = largest_step(ctx.side_info.gr[gr][ch].block_type);
    let mut low;
    let mut high;
    let mut high_bits;
    let mut last = start;
    let mut bits = bits_at(ctx, ix, gr, ch, budget, s, start);
    let mut high_gi = ctx.side_info.gr[gr][ch];
    if bits >= 0 {
        high = start;
        high_bits = bits;
        low = start - 1;
        let mut width = 1;
        while low >= STEP_MIN {
            last = low;
            bits = bits_at(ctx, ix, gr, ch, budget, s, low);
            if bits < 0 {
                break;
            }
            high = low;
            high_bits = bits;
            high_gi = ctx.side_info.gr[gr][ch];
            low = if high - 2 * width < STEP_MIN - 1 {
                STEP_MIN - 1
            } else {
                high - 2 * width
            };
            width *= 2;
        }
    } else {
        low = start;
        high = start + 1;
        let mut width = 1;
        loop {
            if high > largest {
                high = largest;
            }
            last = high;
            high_bits = bits_at(ctx, ix, gr, ch, budget, s, high);
            if high_bits >= 0 {
                break;
            }
            if high == largest {
                return -1;
            }
            low = high;
            high = low + 2 * width;
            width *= 2;
        }
        high_gi = ctx.side_info.gr[gr][ch];
    }
    while high - low > 1 {
        let middle = low + (high - low) / 2;
        last = middle;
        bits = bits_at(ctx, ix, gr, ch, budget, s, middle);
        if bits >= 0 {
            high = middle;
            high_bits = bits;
            high_gi = ctx.side_info.gr[gr][ch];
        } else {
            low = middle;
        }
    }
    if last != high {
        quantize_granule(ctx, ix, high, s);
        ctx.side_info.gr[gr][ch] = high_gi;
    }
    *q_out = high;
    high_bits
}

/// x̂ = ix^(4/3) · 2^(step/4), from C `dequantiser`.
fn dequantiser(step: i32) -> Dequantiser {
    let whole = if step >= 0 {
        step / 4
    } else {
        -((3 - step) / 4)
    };
    let shift = whole + 31 - 44;
    let right = if shift < 0 { -shift } else { 0 };
    Dequantiser {
        quarter: PSY_QUARTER_STEP[(step - 4 * whole) as usize] as u64,
        half: if right != 0 { 1u64 << (right - 1) } else { 0 },
        right,
        left: if shift > 0 { shift } else { 0 },
    }
}

#[inline(always)]
fn line_error(xrabs: i32, ix: i32, d: &Dequantiser) -> u64 {
    // ix on the psy step paths is a quantizer output bounded by
    // PSY_IX_MAX (8192), exactly what the C psy_pow43 table size assumes.
    unsafe { std::hint::assert_unchecked((0..=8192).contains(&ix)) };
    let product = PSY_POW43[ix as usize] as u64 * d.quarter;
    let difference = xrabs as i64 - (((product.wrapping_add(d.half) >> d.right) << d.left) as i64);
    (if difference < 0 {
        difference.wrapping_neg()
    } else {
        difference
    }) as u64
}

/// The noise of band sb quantised at a step, log2 in the energy unit.
#[multiversion::multiversion(targets = "simd")]
fn measure_noise(
    bands: &PsyBands,
    xrabs: &[i32; GRANULE_SIZE],
    ix: &[i32],
    sb: usize,
    step: i32,
) -> i32 {
    let d = dequantiser(step);
    let first = bands.edge[sb];
    let lines = bands.edge[sb + 1] - first;
    unsafe { std::hint::assert_unchecked(sb + 1 < bands.edge.len()) };
    unsafe { std::hint::assert_unchecked(first as usize + lines as usize <= ix.len()) };
    let band_xrabs = &xrabs[first as usize..];
    let band_ix = &ix[first as usize..first as usize + lines as usize];
    let mut peak: u64 = 0;
    let mut sum: u64 = 0;
    let mut shift: i32 = 0;
    let band_xrabs = &band_xrabs[..lines as usize];
    for (&xr, &iv) in band_xrabs.iter().zip(band_ix.iter()) {
        let error = line_error(xr, iv, &d);
        peak = peak.max(error);
        sum = sum.wrapping_add(error.wrapping_mul(error));
    }
    if peak >> 28 != 0 {
        shift = highest_bit(peak) - 27;
        sum = 0;
        for (&xr, &iv) in band_xrabs.iter().zip(band_ix.iter()) {
            let error = line_error(xr, iv, &d) >> shift as u32;
            sum = sum.wrapping_add(error.wrapping_mul(error));
        }
    }
    scale(
        shine_psy_log2(sum),
        bands.log2_k.wrapping_add(2 * shift * ONE),
    )
}

fn noise_of_band(ctx: &mut PsyCtx<'_>, ix: &[i32], q: i32, s: &Scalefactors, sb: usize) -> i32 {
    let step = band_step(q, s, sb);
    let slot = step_slot(step);
    let cached = step_cached(&ctx.model.steps, sb, step);
    if cached && ctx.model.steps.state[sb][slot] == PSY_STEP_MEASURED {
        return ctx.model.steps.noise[sb][slot];
    }
    let noise = measure_noise(&ctx.model.bands, &ctx.l3loop.xrabs, ix, sb, step);
    if cached {
        ctx.model.steps.noise[sb][slot] = noise;
        ctx.model.steps.state[sb][slot] = PSY_STEP_MEASURED;
    }
    noise
}

/// A band allowed its whole energy is never over.
fn audible(bands: &PsyBands, sb: usize) -> bool {
    bands.xmin[sb] < bands.en[sb]
}

/// Whether band sb is over, and its noise above xmin in `excess`.
fn band_over(
    ctx: &mut PsyCtx<'_>,
    ix: &[i32],
    q: i32,
    s: &Scalefactors,
    sb: usize,
    excess: &mut i32,
) -> i32 {
    let (xmin, en) = (ctx.model.bands.xmin[sb], ctx.model.bands.en[sb]);
    if xmin >= en {
        return 0;
    }
    let noise = noise_of_band(ctx, ix, q, s, sb);
    *excess = noise.wrapping_sub(xmin);
    (noise > xmin) as i32
}

fn fits(
    ctx: &mut PsyCtx<'_>,
    ix: &mut [i32],
    gr: usize,
    ch: usize,
    s: &Scalefactors,
    max_bits: i32,
    start: i32,
) -> bool {
    let mut compress = 0u32;
    let part2 = scalefactor_coding(
        &ctx.model.bands,
        s,
        ctx.mpeg.version == crate::encoder40::SHINE_MPEG_I,
        &mut compress,
    );
    let mut q = 0;
    part2 <= max_bits && fit(ctx, ix, gr, ch, max_bits - part2, s, start, &mut q) >= 0
}

/// The largest step at which band sb alone keeps its noise within
/// its allowed distortion. A step too small for IX_MAX counts as
/// keeping it.
fn band_need(ctx: &mut PsyCtx<'_>, ix: &mut [i32], sb: usize, largest: i32) -> i32 {
    let mut low = STEP_MIN;
    let mut high = largest + 1;
    while high - low > 1 {
        let middle = low + (high - low) / 2;
        let max = quantize_band(ctx, ix, sb, middle);
        if max > PSY_IX_MAX
            || measure_noise(&ctx.model.bands, &ctx.l3loop.xrabs, ix, sb, middle)
                <= ctx.model.bands.xmin[sb]
        {
            low = middle;
        } else {
            high = middle;
        }
    }
    low
}

/// SHORT_START = 1/2 of the amplification that levels the bands, at
/// the scalefac_scale of s. Returns whether a scalefactor was cut
/// to its largest value.
fn scalefactors_from_needs(
    bands: &PsyBands,
    need: &[i32],
    reference: i32,
    s: &mut Scalefactors,
) -> i32 {
    let unit = 2 * (1 + s.scale);
    let mut cut = 0;
    for sb in 0..bands.shaped as usize {
        let largest = largest_scalefactor(bands, sb);
        s.sf[sb] = if need[sb] == NEED_NONE {
            0
        } else {
            (reference - need[sb] + unit) / (2 * unit)
        };
        if s.sf[sb] > largest {
            s.sf[sb] = largest;
            cut = 1;
        }
    }
    cut
}

/// The scalefactors a SHORT granule starts its outer loop from.
fn short_start(ctx: &mut PsyCtx<'_>, ix: &mut [i32], gr: usize, ch: usize, s: &mut Scalefactors) {
    let largest = largest_step(ctx.side_info.gr[gr][ch].block_type);
    let mut need = [NEED_NONE; PSY_ALLOCATION_BANDS];
    let mut reference = STEP_MIN;
    let mut any = false;
    let shaped = ctx.model.bands.shaped as usize;
    for sb in 0..shaped {
        if ctx.model.bands.xmin[sb] >= ctx.model.bands.en[sb] {
            continue;
        }
        need[sb] = band_need(ctx, ix, sb, largest);
        if need[sb] > reference {
            reference = need[sb];
        }
        any = true;
    }
    if !any {
        return;
    }
    s.scale = 0;
    if scalefactors_from_needs(&ctx.model.bands, &need, reference, s) != 0 {
        s.scale = 1;
        scalefactors_from_needs(&ctx.model.bands, &need, reference, s);
    }
}

/// Raises every band that is over and can be amplified, switching
/// to scalefac_scale = 1 when one reaches its largest scalefactor.
/// Returns the number of bands raised.
fn amplify(bands: &PsyBands, s: &mut Scalefactors, over: &[i32], bands_count: usize) -> i32 {
    let mut raised = 0;
    if s.scale == 0 {
        for sb in 0..bands_count {
            if over[sb] != 0 && s.sf[sb] == largest_scalefactor(bands, sb) {
                s.scale = 1;
                for b in 0..bands_count {
                    s.sf[b] = (s.sf[b] + 1) / 2;
                }
                break;
            }
        }
    }
    for sb in 0..bands_count {
        if over[sb] != 0 && s.sf[sb] < largest_scalefactor(bands, sb) {
            s.sf[sb] += 1;
            raised += 1;
        }
    }
    raised
}

/// Per-granule bit budget from perceptual entropy (C
/// `shine_psy_granule_bits`).
pub fn shine_psy_granule_bits(config: &mut ShineGlobalConfig40, gr: i32) {
    let mut ctx = PsyCtx::split(config).expect("psy model present");
    granule_bits_in(&mut ctx, gr)
}

fn granule_bits_in(ctx: &mut PsyCtx<'_>, gr: i32) {
    let gr = gr as usize;
    let channels = ctx.wave_channels;
    let base = if ctx.model.ms != 0 { 2 } else { 0 };
    let pe_granule = ctx.model.pe[gr][base] as i64
        + if channels == 2 {
            ctx.model.pe[gr][base + 1] as i64
        } else {
            0
        };
    let mean = ctx.mean_bits as i64;
    let reservoir = ctx.resv_size;
    let mut change: i64 = 0;
    if ctx.model.pe_filter > 0 {
        change = mean * PE_TAPS_SUM * ctx.mpeg.granules_per_frame as i64 * pe_granule
            / ctx.model.pe_filter
            - mean;
    }
    let limit = (reservoir >> RESV_SPEND_SHIFT) as i64;
    change = if change < 0 {
        0
    } else if change < limit {
        change
    } else {
        limit
    };
    ctx.model.reservoir[gr] = reservoir;
    ctx.model.granule_bits[gr] = (mean + change) as i32;
    if ctx.model.granule_bits[gr] > channels * PART2_3_MAX {
        ctx.model.granule_bits[gr] = channels * PART2_3_MAX;
    }
}

/// pe^power, as a fraction of the larger channel's weight.
fn split_weight(log2_weight: i64, largest: i64) -> u64 {
    let above_floor = log2_weight - largest + SPLIT_OCTAVES as i64 * ONE as i64;
    if above_floor < 0 {
        0
    } else {
        linear_energy(above_floor as i32)
    }
}

/// The bits of the first of two channels.
fn first_channel_bits(granule_bits: i32, pe: &[i32; 2], power: i32) -> i32 {
    if power == ONE {
        return ((granule_bits as i64) * pe[0] as i64 / (pe[0] as i64 + pe[1] as i64)) as i32;
    }
    let mut log2_weight = [0i64; 2];
    let mut weight = [0u64; 2];
    for c in 0..2 {
        log2_weight[c] = ((log2_q16(pe[c] as u64) as i64) * power as i64) >> 16;
    }
    let largest = log2_weight[0].max(log2_weight[1]);
    for c in 0..2 {
        weight[c] = split_weight(log2_weight[c], largest);
    }
    ((granule_bits as u64) * weight[0] / (weight[0] + weight[1])) as i32
}

/// The granule's bits, shared by perceptual entropy (C
/// `shine_psy_channel_bits`).
pub fn shine_psy_channel_bits(config: &ShineGlobalConfig40, gr: i32, ch: i32) -> i32 {
    let model = config.psy.as_ref().expect("psy model present");
    let gr = gr as usize;
    let granule_bits = model.granule_bits[gr];
    if config.wave.channels == 1 {
        return granule_bits;
    }
    let base = if model.ms != 0 { 2 } else { 0 };
    let pe = [model.pe[gr][base], model.pe[gr][base + 1]];
    let power = if model.ms != 0 {
        model.row.expect("psy row set by initialise").pe_split_power
    } else {
        ONE
    };
    let mut first = first_channel_bits(granule_bits, &pe, power);
    if first > PART2_3_MAX {
        first = PART2_3_MAX;
    }
    if granule_bits - first > PART2_3_MAX {
        first = granule_bits - PART2_3_MAX;
    }
    if ch != 0 {
        granule_bits - first
    } else {
        first
    }
}

/// Whether the granule at step size q, with scalefactors s, has no
/// band over and uses floor_bits to ceiling_bits Huffman bits.
/// Leaves it quantised in ix and counted in gi.
fn under_at(
    ctx: &mut PsyCtx<'_>,
    ix: &mut [i32],
    gr: usize,
    ch: usize,
    q: i32,
    s: &Scalefactors,
    floor_bits: i32,
    ceiling_bits: i32,
    bits: &mut i32,
) -> i32 {
    let mut end = 0;
    if quantize_granule_to(ctx, ix, q, s, &mut end) > PSY_IX_MAX {
        return 0;
    }
    *bits = crate::l3loop40::shine_count_bits_up_to(
        ix,
        end,
        gr,
        ch,
        ctx.side_info,
        ctx.mpeg.samplerate_index,
        ctx.model.kernels,
        ceiling_bits,
    );
    if *bits < floor_bits || *bits > ceiling_bits {
        return 0;
    }
    let shaped = ctx.model.bands.shaped;
    for sb in 0..shaped as usize {
        let mut excess = 0;
        if band_over(ctx, ix, q, s, sb, &mut excess) != 0 {
            return 0;
        }
    }
    1
}

/// The noise allocation of the model (C `shine_psy_allocate`).
/// Returns the granule's part2+part3 length.
#[multiversion::multiversion(targets = "simd")]
pub fn shine_psy_allocate(
    ctx: &mut PsyCtx<'_>,
    ix: &mut [i32],
    gr: i32,
    ch: i32,
    max_bits: i32,
) -> i32 {
    allocate_in(ctx, ix, gr, ch, max_bits)
}

fn allocate_in(ctx: &mut PsyCtx<'_>, ix: &mut [i32], gr: i32, ch: i32, max_bits: i32) -> i32 {
    let gr = gr as usize;
    let ch = ch as usize;
    select_bands(ctx, gr, ch);
    let (bands_count, is_short, lsf) = (
        ctx.model.bands.shaped,
        ctx.model.bands.is_short,
        ctx.model.bands.lsf,
    );
    let mut s = Scalefactors {
        pre: ctx.model.bands.preflag,
        ..Default::default()
    };
    let mut best_s = s;
    let mut best_gi = ctx.side_info.gr[gr][ch];
    let mut best_ix = [0i32; GRANULE_SIZE];
    let mut best_q = largest_step(ctx.side_info.gr[gr][ch].block_type);
    // Kept only if no attempt can be made: silence at the largest step.
    let last_step = ctx.model.last_step[ch];
    let mut q = last_step.min(best_q);
    if is_short != 0 && lsf == 0 {
        short_start(ctx, ix, gr, ch, &mut s);
        if !fits(ctx, ix, gr, ch, &s, max_bits, q) {
            s = Scalefactors::default();
        }
    }
    let mut best_bits: i32 = 0;
    let mut best_part2: i32 = 0;
    let mut best_compress: u32 = 0;
    let mut best_distortion: i64 = -1;
    for _attempt in 0..OUTER_ATTEMPTS {
        let mut over = [0i32; PSY_ALLOCATION_BANDS];
        let mut any_over = false;
        let mut compress: u32 = 0;
        let part2 = scalefactor_coding(
            &ctx.model.bands,
            &s,
            ctx.mpeg.version == crate::encoder40::SHINE_MPEG_I,
            &mut compress,
        );
        let mut distortion: i64 = 0;
        if part2 > max_bits {
            break;
        }
        let bits = fit(ctx, ix, gr, ch, max_bits - part2, &s, q, &mut q);
        if bits < 0 {
            break;
        }
        for sb in 0..bands_count as usize {
            let mut excess = 0;
            over[sb] = band_over(ctx, ix, q, &s, sb, &mut excess);
            if over[sb] != 0 {
                distortion += excess as i64;
                any_over = true;
            }
        }
        if best_distortion < 0 || distortion < best_distortion {
            best_distortion = distortion;
            best_s = s;
            best_q = q;
            best_bits = bits;
            best_part2 = part2;
            best_compress = compress;
            best_gi = ctx.side_info.gr[gr][ch];
            best_ix.copy_from_slice(ix);
        }
        if !any_over {
            break;
        }
        if amplify(&ctx.model.bands, &mut s, &over, bands_count as usize) == 0 {
            break;
        }
        let mut all_amplified = true;
        for sb in 0..bands_count as usize {
            all_amplified &= s.sf[sb] > 0 || !audible(&ctx.model.bands, sb);
        }
        if all_amplified {
            break;
        }
    }

    // With no band over, a larger step size that keeps it so, as
    // far as the reservoir has room for what it leaves.
    if best_distortion == 0 && ctx.resv_size < ctx.resv_max {
        let floor_bits = best_bits - (ctx.resv_max - ctx.resv_size);
        let mut low = best_q;
        let mut high = largest_step(ctx.side_info.gr[gr][ch].block_type) + 1;
        let mut bits: i32 = 0;
        while high - low > 1 {
            let middle = low + (high - low) / 2;
            if under_at(
                ctx, ix, gr, ch, middle, &best_s, floor_bits, best_bits, &mut bits,
            ) != 0
            {
                low = middle;
            } else {
                high = middle;
            }
        }
        if low > best_q
            && under_at(
                ctx, ix, gr, ch, low, &best_s, floor_bits, best_bits, &mut bits,
            ) != 0
        {
            best_q = low;
            best_bits = bits;
            best_gi = ctx.side_info.gr[gr][ch];
            best_ix.copy_from_slice(ix);
        }
    }

    ctx.side_info.gr[gr][ch] = best_gi;
    ctx.model.last_step[ch] = best_q;
    ix.copy_from_slice(&best_ix);
    if best_distortion >= 0 {
        best_bits = crate::l3loop40::shine_count_bits_split(
            ix,
            gr,
            ch,
            ctx.side_info,
            ctx.mpeg.samplerate_index,
            ctx.model.kernels,
            &mut ctx.model.region_sums,
        );
    }
    {
        let gi = &mut ctx.side_info.gr[gr][ch];
        gi.quantizer_step_size = best_q;
        gi.scalefac_scale = best_s.scale as u32;
        gi.preflag = best_s.pre as u32;
        gi.scalefac_compress = best_compress;
        gi.part2_length = best_part2 as u32;
    }
    for sb in 0..PSY_LONG_BANDS {
        ctx.scalefactor.l[gr][ch][sb] = if is_short != 0 { 0 } else { best_s.sf[sb] };
    }
    for sb in 0..PSY_SHORT_BANDS {
        for window in 0..3 {
            ctx.scalefactor.s[gr][ch][sb][window] = if is_short != 0 {
                best_s.sf[3 * sb + window]
            } else {
                0
            };
        }
    }
    best_part2 + best_bits
}
