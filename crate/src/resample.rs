//! Input-rate converter state (Shine 4.0 `resample.c`, doc/psy/
//! resampling.md). The converter itself is ported in the resampling
//! phase of the 4.0 migration; this module defines the state layout
//! mirroring `struct shine_resampler` and the entry points used by
//! the encoder, with TODO bodies (rate passthrough / failure) until
//! then. `shine_resampler_open` returning None is the C OOM path,
//! which `shine_initialise_at` already handles.

/// Half length of the prototype filter, in output periods: the delay
/// of the converter in output samples.
pub const RESAMPLE_ZEROS: i32 = 32;
/// Points of the prototype per output period.
pub const RESAMPLE_POINTS: i32 = 32;

/// The converter from the input rate to the encoding rate
/// (C `struct shine_resampler`).
#[derive(Debug, Clone, Default)]
pub struct Resampler {
    pub channels: i32,
    pub up: i32,
    pub down: i32,
    pub taps: i32,
    pub step: i32,
    pub remainder: i32,
    pub phase: i32,
    pub fill: i32,
    pub coefficients: Vec<i32>,
    pub history: [Vec<i16>; 2],
}

/// The rate to encode an input at, `samplerate` itself for no
/// conversion (C `shine_resample_rate`).
/// TODO(resample): port the rate table.
pub fn shine_resample_rate(samplerate: i32, _bitrate: i32, _cutoff: i32) -> i32 {
    samplerate
}

/// Open a converter (C `shine_resampler_open`); None on failure.
/// TODO(resample): port the coefficient setup.
pub fn shine_resampler_open(
    _input_rate: i32,
    _output_rate: i32,
    _channels: i32,
) -> Option<Box<Resampler>> {
    None
}

/// Most samples `shine_resample` writes for `count` input samples
/// (C `shine_resample_bound`). TODO(resample).
pub fn shine_resample_bound(_resampler: &Resampler, count: i32) -> i32 {
    count
}

/// Convert `count` samples per channel (C `shine_resample`).
/// TODO(resample): port the polyphase conversion.
pub fn shine_resample(
    _resampler: &mut Resampler,
    _input: &[*const i16],
    _stride: i32,
    _count: i32,
    _output: &mut [*mut i16],
) -> i32 {
    0
}
