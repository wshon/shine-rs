//! Polyphase analysis filterbank entry (Shine 4.0 `l3subband.c`).

use crate::kernels::filter_dispatch;
use crate::types40::{FILTER_INPUT, GRANULE_SIZE, SUBBAND_HISTORY};

/// The next granule of the channel goes in front of the samples kept
/// from the previous one (C `push_granule`). `buffer` is the
/// remaining input for the channel; it must hold a full granule of
/// stride-spaced samples (checked indexing panics otherwise).
pub fn push_granule(x: &mut [i32; FILTER_INPUT], buffer: &mut &[i16], stride: i32) {
    x.copy_within(0..SUBBAND_HISTORY, GRANULE_SIZE);
    let stride = stride as usize;
    let span = (GRANULE_SIZE * stride).min(buffer.len());
    let granule = &buffer[..span];
    for i in 0..GRANULE_SIZE {
        x[GRANULE_SIZE - 1 - i] = (granule[i * stride] as i32) * 65536;
    }
    let adv = (GRANULE_SIZE * stride).min(buffer.len());
    *buffer = &buffer[adv..];
}

/// The polyphase analysis filter over the next granule: 18 steps of
/// 32 PCM samples, taken `stride` apart, to 18 samples of each of
/// the 32 subbands (C `shine_window_filter_subband`).
pub fn shine_window_filter_subband(
    x: &mut [i32; FILTER_INPUT],
    buffer: &mut &[i16],
    stride: i32,
    s: &mut [[i32; 32]; 18],
    kernels: i32,
) {
    push_granule(x, buffer, stride);
    filter_dispatch(kernels, x, s);
}
