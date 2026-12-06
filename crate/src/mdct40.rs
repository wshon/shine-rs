//! MDCT of the frame's granules (Shine 4.0 `l3mdct.c`).

use crate::kernels::mdct_dispatch;
use crate::psy::shine_psy_lowpass_lines;
use crate::subband40::shine_window_filter_subband;
use crate::tables40::{SHINE_MDCT_ALIAS_CA, SHINE_MDCT_ALIAS_CS, SHINE_MDCT_WINDOW};
use crate::types40::{ShineGlobalConfig40, BLOCK_SHORT, MAX_CHANNELS};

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

/// Filterbank + MDCT of every granule of the frame (C
/// `shine_mdct_sub`). A short granule also gets a long MDCT for the
/// model (into `psy.analysis_long`); every granule gets short
/// analysis spectra when the model is present.
pub fn shine_mdct_sub(
    config: &mut ShineGlobalConfig40,
    stride: i32,
    bufs: &mut [&[i16]; MAX_CHANNELS],
) {
    let channels = config.wave.channels;
    let granules = config.mpeg.granules_per_frame;
    let kernels = config.kernels;
    for ch_rev in 0..channels {
        let ch = (channels - 1 - ch_rev) as usize;
        for gr in 0..granules {
            let gr = gr as usize;
            let block_type = config.side_info.gr[gr][ch].block_type;
            shine_window_filter_subband(
                &mut config.subband.x[ch],
                &mut bufs[ch],
                stride,
                &mut config.l3_sb_sample[ch][gr + 1],
                kernels,
            );
            restore_inverted_samples(&mut config.l3_sb_sample[ch][gr + 1]);
            let previous = config.l3_sb_sample[ch][gr];
            let current = config.l3_sb_sample[ch][gr + 1];
            let window = &SHINE_MDCT_WINDOW[block_type as usize];
            if block_type == BLOCK_SHORT {
                let psy = config
                    .psy
                    .as_deref_mut()
                    .expect("short block without psy model");
                mdct_dispatch(
                    kernels,
                    &previous,
                    &current,
                    window,
                    &mut psy.analysis_long[ch][gr],
                    Some(&mut psy.short_lines[ch][gr]),
                );
                alias_reduction(&mut psy.analysis_long[ch][gr]);
                shine_psy_lowpass_lines(
                    &psy.lowpass_long,
                    &psy.lowpass_short,
                    psy.lowpass != 0,
                    &mut psy.analysis_long[ch][gr],
                    Some(&mut psy.short_lines[ch][gr]),
                );
                let short = psy.short_lines[ch][gr];
                let sfb = crate::tables40::SHINE_SCALE_FACT_BAND_INDEX_SHORT
                    [config.mpeg.samplerate_index as usize];
                reorder_short(&short, &sfb, &mut config.mdct_freq[ch][gr]);
            } else if let Some(psy) = config.psy.as_deref_mut() {
                let short_lines = &mut psy.short_lines[ch][gr];
                mdct_dispatch(
                    kernels,
                    &previous,
                    &current,
                    window,
                    &mut config.mdct_freq[ch][gr],
                    Some(short_lines),
                );
                alias_reduction(&mut config.mdct_freq[ch][gr]);
                shine_psy_lowpass_lines(
                    &psy.lowpass_long,
                    &psy.lowpass_short,
                    psy.lowpass != 0,
                    &mut config.mdct_freq[ch][gr],
                    Some(&mut psy.short_lines[ch][gr]),
                );
            } else {
                mdct_dispatch(
                    kernels,
                    &previous,
                    &current,
                    window,
                    &mut config.mdct_freq[ch][gr],
                    None,
                );
                alias_reduction(&mut config.mdct_freq[ch][gr]);
            }
        }
        config.l3_sb_sample[ch][0] = config.l3_sb_sample[ch][granules as usize];
    }
}
