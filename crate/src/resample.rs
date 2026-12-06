//! Input-rate converter (Shine 4.0 `resample.c`,
//! doc/psy/resampling.md): a polyphase FIR from the input rate to
//! the encoding rate, coefficients interpolated from the prototype
//! table in Q15. No conversion happens unless the encoder was
//! opened with `shine_initialise_at` at a lower rate.

use crate::tables40::{SHINE_RESAMPLE_PROTOTYPE, SHINE_SAMPLERATES};

/// Half length of the prototype filter, in output periods: the delay
/// of the converter in output samples.
pub const RESAMPLE_ZEROS: i32 = 32;
/// Points of the prototype per output period.
pub const RESAMPLE_POINTS: i32 = 32;

/// Coefficients in Q15.
const COEFFICIENT_BITS: u32 = 15;
/// Most input samples per call.
const MAX_INPUT: i32 = 2 * 576;
/// The lowest rate is a sixth of the highest: most taps per phase.
const MAX_TAPS: usize = (2 * 6 * RESAMPLE_ZEROS + 2) as usize;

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
    pub coefficients: Vec<i16>,
    pub history: [Vec<i16>; 2],
}

/// Each half of a phase, zero-padded to a multiple of 8 so that its
/// dot product has a trip count that compilers vectorise without an
/// epilogue.
fn padded_half(taps: i32) -> i32 {
    (taps / 2 + 7) & !7
}

/// The rate to encode an input at, `samplerate` itself for no
/// conversion (C `shine_resample_rate`): the lowest table rate,
/// at least 16 kHz and at most 4/5 of the input (so the input
/// band fits), whose Nyquist covers the cutoff and whose bitrate
/// is encodable.
pub fn shine_resample_rate(samplerate: i32, bitrate: i32, cutoff: i32) -> i32 {
    let mut best = samplerate;
    if cutoff == 0 {
        return samplerate;
    }
    for &rate in SHINE_SAMPLERATES.iter() {
        if rate < best
            && rate >= 16000
            && 5 * rate <= 4 * samplerate
            && 50i64 * cutoff as i64 <= 23i64 * rate as i64
            && crate::encoder40::shine_check_config(rate, bitrate) >= 0
        {
            best = rate;
        }
    }
    best
}

fn greatest_common_divisor(mut a: i32, mut b: i32) -> i32 {
    while b != 0 {
        let rest = a % b;
        a = b;
        b = rest;
    }
    a
}

/// The prototype at `numerator / denominator` points from its
/// centre, in Q30, by cubic interpolation of the table.
fn prototype(numerator: i64, denominator: i32) -> i64 {
    let denominator = denominator as i64;
    let point = numerator / denominator;
    let t = ((numerator % denominator) << 15) / denominator;
    if point >= (RESAMPLE_ZEROS * RESAMPLE_POINTS) as i64 {
        return 0;
    }
    // y[-1] to y[2] are the table at point - 1 to point + 2.
    let base = point as usize;
    let y_m1 = SHINE_RESAMPLE_PROTOTYPE[base] as i64;
    let y0 = SHINE_RESAMPLE_PROTOTYPE[base + 1] as i64;
    let y1 = SHINE_RESAMPLE_PROTOTYPE[base + 2] as i64;
    let y2 = SHINE_RESAMPLE_PROTOTYPE[base + 3] as i64;
    let c1 = 6 * y1 - 2 * y_m1 - 3 * y0 - y2;
    let c2 = 3 * (y_m1 + y1) - 6 * y0;
    let c3 = y2 - y_m1 + 3 * (y0 - y1);
    y0 + (t * (c1 + t * (c2 + t * c3 / 32768) / 32768) / 32768) / 6
}

/// The coefficients of one phase, summing to exactly 1. Returns
/// whether each half has the headroom of a 32-bit sum.
fn phase_coefficients(up: i32, down: i32, taps: i32, phase: i32, coefficients: &mut [i16]) -> bool {
    let first = -((RESAMPLE_ZEROS as i64 * down as i64 / up as i64) as i32);
    let mut raw = [0i64; MAX_TAPS];
    let mut sum: i64 = 0;
    for (j, slot) in raw.iter_mut().enumerate().take(taps as usize) {
        let offset = (first + j as i32) as i64 * up as i64 - phase as i64;
        *slot = prototype(offset.abs() * RESAMPLE_POINTS as i64, down);
        sum += *slot;
    }
    let mut total: i32 = 0;
    let mut largest = 0usize;
    for j in 0..taps as usize {
        let scaled0 = raw[j] * (2i64 << COEFFICIENT_BITS);
        // Rounded to nearest, halves away from zero.
        let scaled = (scaled0 + if scaled0 < 0 { -sum } else { sum }) / (2 * sum);
        coefficients[j] = scaled as i16;
        total += scaled as i32;
        if raw[j] > raw[largest] {
            largest = j;
        }
    }
    coefficients[largest] =
        coefficients[largest].wrapping_add(((1i32 << COEFFICIENT_BITS) - total) as i16);

    for half in 0..2 {
        let mut absolute: i32 = 0;
        for j in 0..(taps / 2) as usize {
            absolute += (coefficients[half * (taps as usize) / 2 + j] as i32).abs();
        }
        if absolute >= (2 << COEFFICIENT_BITS) {
            return false;
        }
    }
    true
}

fn store_padded(coefficients: &[i16], taps: i32, padded: &mut [i16]) {
    let half = (taps / 2) as usize;
    let padded_half = padded_half(taps) as usize;
    padded[..half].copy_from_slice(&coefficients[..half]);
    padded[padded_half..padded_half + half].copy_from_slice(&coefficients[half..2 * half]);
}

/// Open a converter (C `shine_resampler_open`); None when a phase
/// lacks the headroom of a 32-bit half sum (the C failure path).
pub fn shine_resampler_open(
    input_rate: i32,
    output_rate: i32,
    channels: i32,
) -> Option<Box<Resampler>> {
    let divisor = greatest_common_divisor(input_rate, output_rate);
    let up = output_rate / divisor;
    let down = input_rate / divisor;
    let step = down / up;
    let remainder = down % up;
    let lead = RESAMPLE_ZEROS * down / up;
    let taps = 2 * lead + 2;
    let padded = padded_half(taps);
    // The second half's dot product reads padded - taps / 2 samples
    // past the last tap.
    let capacity = taps + step + 1 + MAX_INPUT + padded - taps / 2;

    let mut resampler = Box::new(Resampler {
        channels,
        up,
        down,
        taps,
        step,
        remainder,
        coefficients: vec![0; (up * 2 * padded) as usize],
        history: [
            vec![0; capacity.max(0) as usize],
            vec![0; capacity.max(0) as usize],
        ],
        ..Default::default()
    });
    let mut phase_taps = [0i16; MAX_TAPS];
    for phase in 0..up {
        if !phase_coefficients(up, down, taps, phase, &mut phase_taps) {
            return None;
        }
        let start = (phase * 2 * padded) as usize;
        store_padded(
            &phase_taps[..taps as usize],
            taps,
            &mut resampler.coefficients[start..start + 2 * padded as usize],
        );
    }

    // Output sample k is centred RESAMPLE_ZEROS output periods
    // before input sample k * down / up. The history starts with
    // the silence that precedes the input.
    let before = (RESAMPLE_ZEROS * down + up - 1) / up;
    resampler.phase = before * up - RESAMPLE_ZEROS * down;
    resampler.fill = before + lead;
    Some(resampler)
}

/// Most samples `shine_resample` writes for `count` input samples
/// (C `shine_resample_bound`).
pub fn shine_resample_bound(resampler: &Resampler, count: i32) -> i32 {
    (((count as i64) * resampler.up as i64 + resampler.down as i64 - 1) / resampler.down as i64)
        as i32
        + 1
}

fn filter(samples: &[i16], coefficients: &[i16], half: usize, padded: usize) -> i16 {
    let mut first: i32 = 0;
    let mut second: i32 = 0;
    for j in 0..padded {
        first = first.wrapping_add(samples[j] as i32 * coefficients[j] as i32);
    }
    for j in 0..padded {
        second = second.wrapping_add(samples[half + j] as i32 * coefficients[padded + j] as i32);
    }
    let sum = ((first as i64 + second as i64 + (1i64 << (COEFFICIENT_BITS - 1)))
        >> COEFFICIENT_BITS) as i32;
    if sum > 32767 {
        32767
    } else if sum < -32768 {
        -32768
    } else {
        sum as i16
    }
}

/// Convert `count` samples per channel (C `shine_resample`).
/// `input[ch]` must hold `count` stride-spaced samples and
/// `output[ch]` room for `shine_resample_bound` samples (checked
/// indexing panics otherwise).
pub fn shine_resample(
    resampler: &mut Resampler,
    input: &[&[i16]],
    stride: i32,
    count: i32,
    output: &mut [&mut [i16]],
) -> i32 {
    let taps = resampler.taps;
    let padded = padded_half(taps) as usize;
    let half = (taps / 2) as usize;
    let fill = resampler.fill + count;
    let mut position = 0i32;
    let mut phase = resampler.phase;
    let mut written = 0i32;

    for ch in 0..resampler.channels as usize {
        for i in 0..count {
            resampler.history[ch][(resampler.fill + i) as usize] = input[ch][(i * stride) as usize];
        }
        position = 0;
        phase = resampler.phase;
        written = 0;
        while position + taps <= fill {
            let value = filter(
                &resampler.history[ch][position as usize..],
                &resampler.coefficients[phase as usize * 2 * padded..],
                half,
                padded,
            );
            output[ch][written as usize] = value;
            written += 1;
            position += resampler.step;
            phase += resampler.remainder;
            if phase >= resampler.up {
                phase -= resampler.up;
                position += 1;
            }
        }
        resampler.history[ch].copy_within(position as usize..fill as usize, 0);
    }
    resampler.fill = fill - position;
    resampler.phase = phase;
    written
}

#[cfg(test)]
mod tests {
    use super::shine_resample_rate;

    #[test]
    fn resample_rate_picks_lowest_fitting_rate() {
        // No cutoff: identity.
        assert_eq!(shine_resample_rate(48000, 128, 0), 48000);
        // 12 kHz cutoff at 128 kbps: 32 kHz is the lowest table
        // rate whose Nyquist covers it within 4/5 of the input.
        assert_eq!(shine_resample_rate(48000, 128, 12000), 32000);
        // 10 kHz from 44.1 kHz: 22050 fits.
        assert_eq!(shine_resample_rate(44100, 128, 10000), 22050);
        // 20 kHz cannot fit within 4/5 of 44.1 kHz: identity.
        assert_eq!(shine_resample_rate(44100, 128, 20000), 44100);
    }
}
