//! MDCT of the frame's granules (Shine 4.0 `l3mdct.c`).

use crate::kernels::mdct_dispatch;
use crate::psy::shine_psy_lowpass_lines;
use crate::subband40::shine_window_filter_subband;
use crate::tables40::{SHINE_MDCT_ALIAS_CA, SHINE_MDCT_ALIAS_CS, SHINE_MDCT_WINDOW};
use crate::types40::{
    SideInfo, BLOCK_SHORT, FILTER_INPUT, GRANULE_SIZE, MAX_CHANNELS, MAX_GRANULES, SBLIMIT,
};

/// The analysis filter inverts the odd samples of the odd subbands.
fn restore_inverted_samples(s: &mut [[i32; 32]; 18]) {
    for k in (1..18).step_by(2) {
        for band in (1..32).step_by(2) {
            s[k][band] = s[k][band].wrapping_neg();
        }
    }
}

/// (dre, dim) = (are, aim) * (bre, bim) / 2**31 (C `cmuls`).
fn alias_reduction(lines: &mut [i32]) {
    for band in 1..32 {
        for k in 0..8 {
            let are = lines[band * 18 + k] as i64;
            let aim = lines[(band - 1) * 18 + (17 - k)] as i64;
            let bre = SHINE_MDCT_ALIAS_CS[k] as i64;
            let bim = SHINE_MDCT_ALIAS_CA[k] as i64;
            let tre = ((are * bre - aim * bim) >> 31) as i32;
            let dim = ((are * bim + aim * bre) >> 31) as i32;
            lines[band * 18 + k] = tre;
            lines[(band - 1) * 18 + (17 - k)] = dim;
        }
    }
}

/// Short coefficients in coded order: by scalefactor band, then
/// window (C `reorder_short`).
fn reorder_short(short: &[[i32; 192]; 3], sfb: &[i32; 14], out: &mut [i32; 576]) {
    for band in 0..13 {
        let start = sfb[band] as usize;
        let width = (sfb[band + 1] - sfb[band]) as usize;
        for window in 0..3 {
            for i in 0..width {
                out[3 * start + window * width + i] = short[window][start + i];
            }
        }
    }
}

/// The psy spectra `shine_mdct_sub` writes analysis into, split
/// out of the model so the input history can be lent as buffers
/// at the same time.
pub struct PsySpectra<'a> {
    pub analysis_long: &'a mut [[[i32; 576]; 2]; 2],
    pub short_lines: &'a mut [[[[i32; 192]; 3]; 2]; 2],
    pub lowpass_long: &'a [i32; 576],
    pub lowpass_short: &'a [i32; 192],
    pub lowpass: i32,
}

/// Disjoint borrows of the encoder config for `shine_mdct_sub`
/// (the same split `PsyCtx` applies), so callers can lend
/// `psy.input` as the subband buffers while these are borrowed.
pub struct MdctParts<'a> {
    pub channels: i32,
    pub granules: i32,
    pub kernels: i32,
    pub samplerate_index: i32,
    pub side_info: &'a SideInfo,
    pub subband_x: &'a mut [[i32; FILTER_INPUT]; MAX_CHANNELS],
    pub l3_sb_sample: &'a mut [[[[i32; SBLIMIT]; 18]; MAX_GRANULES + 1]; MAX_CHANNELS],
    pub mdct_freq: &'a mut [[[i32; GRANULE_SIZE]; MAX_GRANULES]; MAX_CHANNELS],
    pub psy: Option<PsySpectra<'a>>,
}

/// Filterbank + MDCT of every granule of the frame (C
/// `shine_mdct_sub`). A short granule also gets a long MDCT for the
/// model (into `psy.analysis_long`); every granule gets short
/// analysis spectra when the model is present.
pub fn shine_mdct_sub(parts: &mut MdctParts<'_>, stride: i32, bufs: &mut [&[i16]; MAX_CHANNELS]) {
    let channels = parts.channels;
    let granules = parts.granules;
    let kernels = parts.kernels;
    for ch_rev in 0..channels {
        let ch = (channels - 1 - ch_rev) as usize;
        for gr in 0..granules {
            let gr = gr as usize;
            let block_type = parts.side_info.gr[gr][ch].block_type;
            shine_window_filter_subband(
                &mut parts.subband_x[ch],
                &mut bufs[ch],
                stride,
                &mut parts.l3_sb_sample[ch][gr + 1],
                kernels,
            );
            restore_inverted_samples(&mut parts.l3_sb_sample[ch][gr + 1]);
            let previous = parts.l3_sb_sample[ch][gr];
            let current = parts.l3_sb_sample[ch][gr + 1];
            let window = &SHINE_MDCT_WINDOW[block_type as usize];
            if block_type == BLOCK_SHORT {
                let spectra = parts.psy.as_mut().expect("short block without psy model");
                mdct_dispatch(
                    kernels,
                    &previous,
                    &current,
                    window,
                    &mut spectra.analysis_long[ch][gr],
                    Some(&mut spectra.short_lines[ch][gr]),
                );
                alias_reduction(&mut spectra.analysis_long[ch][gr]);
                shine_psy_lowpass_lines(
                    spectra.lowpass_long,
                    spectra.lowpass_short,
                    spectra.lowpass != 0,
                    &mut spectra.analysis_long[ch][gr],
                    Some(&mut spectra.short_lines[ch][gr]),
                );
                let short = spectra.short_lines[ch][gr];
                let sfb = crate::tables40::SHINE_SCALE_FACT_BAND_INDEX_SHORT
                    [parts.samplerate_index as usize];
                reorder_short(&short, &sfb, &mut parts.mdct_freq[ch][gr]);
            } else if let Some(spectra) = parts.psy.as_mut() {
                let short_lines = &mut spectra.short_lines[ch][gr];
                mdct_dispatch(
                    kernels,
                    &previous,
                    &current,
                    window,
                    &mut parts.mdct_freq[ch][gr],
                    Some(short_lines),
                );
                alias_reduction(&mut parts.mdct_freq[ch][gr]);
                shine_psy_lowpass_lines(
                    spectra.lowpass_long,
                    spectra.lowpass_short,
                    spectra.lowpass != 0,
                    &mut parts.mdct_freq[ch][gr],
                    Some(&mut spectra.short_lines[ch][gr]),
                );
            } else {
                mdct_dispatch(
                    kernels,
                    &previous,
                    &current,
                    window,
                    &mut parts.mdct_freq[ch][gr],
                    None,
                );
                alias_reduction(&mut parts.mdct_freq[ch][gr]);
            }
        }
        parts.l3_sb_sample[ch][0] = parts.l3_sb_sample[ch][granules as usize];
    }
}
