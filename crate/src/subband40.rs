//! Polyphase analysis filterbank entry (Shine 4.0 `l3subband.c`).

use crate::kernels::filter_dispatch;
use crate::types40::{FILTER_INPUT, GRANULE_SIZE, SUBBAND_HISTORY};

/// The next granule of the channel goes in front of the samples kept
/// from the previous one (C `push_granule`).
///
/// Safety: `buffer` must point to at least 576 stride-spaced readable
/// samples (the encoder passes guarantee a full granule per call).
pub fn push_granule(x: &mut [i32; FILTER_INPUT], buffer: &mut *const i16, stride: i32) {
    x.copy_within(0..SUBBAND_HISTORY, GRANULE_SIZE);
    let stride = stride as usize;
    unsafe {
        for i in 0..GRANULE_SIZE {
            x[GRANULE_SIZE - 1 - i] = (*buffer.add(i * stride) as i32) * 65536;
        }
        *buffer = buffer.add(GRANULE_SIZE * stride);
    }
}

/// The polyphase analysis filter over the next granule: 18 steps of
/// 32 PCM samples, taken `stride` apart, to 18 samples of each of
/// the 32 subbands (C `shine_window_filter_subband`).
pub fn shine_window_filter_subband(
    x: &mut [i32; FILTER_INPUT],
    buffer: &mut *const i16,
    stride: i32,
    s: &mut [[i32; 32]; 18],
    kernels: i32,
) {
    push_granule(x, buffer, stride);
    filter_dispatch(kernels, x, s);
}
