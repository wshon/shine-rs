//! The MDCT and attack-peak kernels of the AVX2 set, written on
//! fearless_simd's `kernel!` macro: the same integer operations
//! as the hand-written AVX2 set, bit-identical to it, but every
//! intrinsic call sits behind an `Avx2` proof token instead of
//! an `unsafe fn`, so this file contains no `unsafe` at all.
//! The wrappers in `kernels` select it only when the runtime
//! level check passes. Measured slightly ahead of the hand
//! versions; the filter and line-energies kernels stay
//! hand-written upstream (kernels_avx2) where they are faster.

#![cfg(target_arch = "x86_64")]
// Loops index lanes/steps in the C transliteration order.
#![allow(clippy::needless_range_loop)]

use crate::kernels::{EIGHTH_TURN, SIN_PI_3, THREE_EIGHTHS_TURN};
use crate::tables40::*;
use fearless_simd::{prelude::*, Avx2, Level};
use std::arch::x86_64::*;

/// One 32-bit value per lane.
type L4 = __m128i;
/// One 64-bit value per lane.
type W4 = __m256i;

const LANES: usize = 4;

#[derive(Clone, Copy)]
struct Complex4 {
    re: L4,
    im: L4,
}

// The helper chain below mirrors kernels_avx2.rs one-to-one; each
// `*_k` kernel takes the level-proof token first and forwards it.

fearless_simd::kernel!(
    #[inline]
    fn load4_k(avx2: Avx2, s: &[i32]) -> L4 {
        fearless_simd::i32x4::from_slice(avx2, s).into()
    }
);

fearless_simd::kernel!(
    #[inline]
    fn lane_add_k(_avx2: Avx2, a: L4, b: L4) -> L4 {
        _mm_add_epi32(a, b)
    }
);

fearless_simd::kernel!(
    #[inline]
    fn lane_sub_k(_avx2: Avx2, a: L4, b: L4) -> L4 {
        _mm_sub_epi32(a, b)
    }
);

fearless_simd::kernel!(
    #[inline]
    fn lane_neg_k(_avx2: Avx2, a: L4) -> L4 {
        _mm_sub_epi32(_mm_setzero_si128(), a)
    }
);

fearless_simd::kernel!(
    #[inline]
    fn widen_k(_avx2: Avx2, x: L4) -> W4 {
        _mm256_cvtepi32_epi64(x)
    }
);

// vpmuldq: the WIDE_T products of lanes `x` and the scalar `f`.
fearless_simd::kernel!(
    #[inline]
    fn multiply_k(_avx2: Avx2, x: L4, f: i32) -> W4 {
        _mm256_mul_epi32(_mm256_cvtepi32_epi64(x), _mm256_set1_epi64x(f as i64))
    }
);

// The low 32 bits of `x >> shift` (kernels_x86.c `shift_narrow_avx2`).
fearless_simd::kernel!(
    #[inline]
    fn shift_narrow_k(_avx2: Avx2, x: W4, shift: i32) -> L4 {
        let shifted = if shift < 32 {
            _mm256_permutevar8x32_epi32(
                _mm256_srl_epi64(x, _mm_cvtsi32_si128(shift)),
                _mm256_setr_epi32(0, 2, 4, 6, 0, 2, 4, 6),
            )
        } else {
            _mm256_permutevar8x32_epi32(
                _mm256_sra_epi32(x, _mm_cvtsi32_si128(shift - 32)),
                _mm256_setr_epi32(1, 3, 5, 7, 1, 3, 5, 7),
            )
        };
        _mm256_castsi256_si128(shifted)
    }
);

fearless_simd::kernel!(
    #[inline]
    fn round_shift_w_k(avx2: Avx2, value: W4, shift: u32) -> L4 {
        shift_narrow_k(
            avx2,
            _mm256_add_epi64(value, _mm256_set1_epi64x(1i64 << (shift - 1))),
            shift as i32,
        )
    }
);

fearless_simd::kernel!(
    #[inline]
    fn transpose4_k(_avx2: Avx2, v: &mut [L4; 4]) {
        let low01 = _mm_unpacklo_epi32(v[0], v[1]);
        let low23 = _mm_unpacklo_epi32(v[2], v[3]);
        let high01 = _mm_unpackhi_epi32(v[0], v[1]);
        let high23 = _mm_unpackhi_epi32(v[2], v[3]);
        v[0] = _mm_unpacklo_epi64(low01, low23);
        v[1] = _mm_unpackhi_epi64(low01, low23);
        v[2] = _mm_unpacklo_epi64(high01, high23);
        v[3] = _mm_unpackhi_epi64(high01, high23);
    }
);

// Lane `l` of `lines[k]` to `out[l * stride + k]`, for the first
// `count` lanes (kernels_lanes.h `store_lines` with TRANSPOSE).
fearless_simd::kernel!(
    fn store_lines_k(
        avx2: Avx2,
        lines: &[L4],
        n: usize,
        out: &mut [i32],
        stride: usize,
        count: usize,
    ) {
        let mut k = 0;
        while k + LANES <= n {
            let mut runs: [L4; 4] = [lines[k], lines[k + 1], lines[k + 2], lines[k + 3]];
            transpose4_k(avx2, &mut runs);
            for l in 0..count {
                let v: fearless_simd::i32x4<Avx2> = runs[l].simd_into(avx2);
                v.store_slice(&mut out[l * stride + k..l * stride + k + 4]);
            }
            k += LANES;
        }
        while k < n {
            let mut tmp = [0i32; 4];
            let v: fearless_simd::i32x4<Avx2> = lines[k].simd_into(avx2);
            v.store_slice(&mut tmp);
            for l in 0..count {
                out[l * stride + k] = tmp[l];
            }
            k += 1;
        }
    }
);

// Row-addressed store for the analysis filter: lane `l` of
// `lines[k]` goes to row `row_base + l`, column `k` — the same
// final positions as the flat store above (the rows are
// contiguous), but addressed per row so every store is in bounds.
fearless_simd::kernel!(
    fn store_lines_rows_k(
        avx2: Avx2,
        lines: &[L4],
        n: usize,
        s: &mut [[i32; 32]; 18],
        row_base: usize,
        count: usize,
    ) {
        let mut k = 0;
        while k + LANES <= n {
            let mut runs: [L4; 4] = [lines[k], lines[k + 1], lines[k + 2], lines[k + 3]];
            transpose4_k(avx2, &mut runs);
            for l in 0..count {
                let v: fearless_simd::i32x4<Avx2> = runs[l].simd_into(avx2);
                v.store_slice(&mut s[row_base + l][k..k + 4]);
            }
            k += LANES;
        }
        while k < n {
            let mut tmp = [0i32; 4];
            let v: fearless_simd::i32x4<Avx2> = lines[k].simd_into(avx2);
            v.store_slice(&mut tmp);
            for l in 0..count {
                s[row_base + l][k] = tmp[l];
            }
            k += 1;
        }
    }
);

fearless_simd::kernel!(
    #[inline]
    fn c_add_k(avx2: Avx2, a: Complex4, b: Complex4) -> Complex4 {
        Complex4 {
            re: lane_add_k(avx2, a.re, b.re),
            im: lane_add_k(avx2, a.im, b.im),
        }
    }
);

fearless_simd::kernel!(
    #[inline]
    fn c_sub_k(avx2: Avx2, a: Complex4, b: Complex4) -> Complex4 {
        Complex4 {
            re: lane_sub_k(avx2, a.re, b.re),
            im: lane_sub_k(avx2, a.im, b.im),
        }
    }
);

fearless_simd::kernel!(
    #[inline]
    fn c_times_minus_i_k(avx2: Avx2, a: Complex4) -> Complex4 {
        Complex4 {
            re: a.im,
            im: lane_neg_k(avx2, a.re),
        }
    }
);

// (re + i im) (cos - i sin) / 2**shift, from the Q31 (cos, sin).
fearless_simd::kernel!(
    #[inline]
    fn c_rotate_k(avx2: Avx2, re: L4, im: L4, turn: &[i32; 2], shift: u32) -> Complex4 {
        Complex4 {
            re: round_shift_w_k(
                avx2,
                _mm256_add_epi64(multiply_k(avx2, re, turn[0]), multiply_k(avx2, im, turn[1])),
                shift,
            ),
            im: round_shift_w_k(
                avx2,
                _mm256_sub_epi64(multiply_k(avx2, im, turn[0]), multiply_k(avx2, re, turn[1])),
                shift,
            ),
        }
    }
);

fearless_simd::kernel!(
    #[inline]
    fn dft3_k(
        avx2: Avx2,
        x0: Complex4,
        x1: Complex4,
        x2: Complex4,
    ) -> (Complex4, Complex4, Complex4) {
        let (mut x0, mut x1, mut x2) = (x0, x1, x2);
        let sum = c_add_k(avx2, x1, x2);
        let difference = c_sub_k(avx2, x1, x2);
        let middle = Complex4 {
            re: lane_sub_k(avx2, x0.re, round_shift_w_k(avx2, widen_k(avx2, sum.re), 1)),
            im: lane_sub_k(avx2, x0.im, round_shift_w_k(avx2, widen_k(avx2, sum.im), 1)),
        };
        let side = Complex4 {
            re: round_shift_w_k(avx2, multiply_k(avx2, difference.re, SIN_PI_3), 31),
            im: round_shift_w_k(avx2, multiply_k(avx2, difference.im, SIN_PI_3), 31),
        };
        x0 = c_add_k(avx2, x0, sum);
        x1.re = lane_add_k(avx2, middle.re, side.im);
        x1.im = lane_sub_k(avx2, middle.im, side.re);
        x2.re = lane_sub_k(avx2, middle.re, side.im);
        x2.im = lane_add_k(avx2, middle.im, side.re);
        (x0, x1, x2)
    }
);

fearless_simd::kernel!(
    fn dft9_k(avx2: Avx2, input: &[Complex4; 9], out: &mut [Complex4; 9]) {
        let mut x = *input;
        for n in 0..3 {
            let (a, b, c) = dft3_k(avx2, x[n], x[n + 3], x[n + 6]);
            x[n] = a;
            x[n + 3] = b;
            x[n + 6] = c;
        }
        x[4] = c_rotate_k(avx2, x[4].re, x[4].im, &SHINE_DFT9_TWIDDLE[0], 31);
        x[5] = c_rotate_k(avx2, x[5].re, x[5].im, &SHINE_DFT9_TWIDDLE[1], 31);
        x[7] = c_rotate_k(avx2, x[7].re, x[7].im, &SHINE_DFT9_TWIDDLE[1], 31);
        x[8] = c_rotate_k(avx2, x[8].re, x[8].im, &SHINE_DFT9_TWIDDLE[2], 31);
        for k in 0..3 {
            let (a, b, c) = dft3_k(avx2, x[3 * k], x[3 * k + 1], x[3 * k + 2]);
            x[3 * k] = a;
            x[3 * k + 1] = b;
            x[3 * k + 2] = c;
            for j in 0..3 {
                out[k + 3 * j] = x[3 * k + j];
            }
        }
    }
);

fearless_simd::kernel!(
    #[inline]
    fn dft4c_k(avx2: Avx2, input: &[Complex4], stride: usize, out: &mut [Complex4; 4]) {
        let even0 = c_add_k(avx2, input[0], input[2 * stride]);
        let even1 = c_sub_k(avx2, input[0], input[2 * stride]);
        let odd0 = c_add_k(avx2, input[stride], input[3 * stride]);
        let odd1 = c_times_minus_i_k(avx2, c_sub_k(avx2, input[stride], input[3 * stride]));
        out[0] = c_add_k(avx2, even0, odd0);
        out[1] = c_add_k(avx2, even1, odd1);
        out[2] = c_sub_k(avx2, even0, odd0);
        out[3] = c_sub_k(avx2, even1, odd1);
    }
);

fearless_simd::kernel!(
    fn dft8_k(avx2: Avx2, input: &[Complex4; 8], out: &mut [Complex4; 8]) {
        let zero = Complex4 {
            re: _mm_setzero_si128(),
            im: _mm_setzero_si128(),
        };
        let mut even = [zero; 4];
        let mut odd = [zero; 4];
        dft4c_k(avx2, input, 2, &mut even);
        dft4c_k(avx2, &input[1..], 2, &mut odd);
        odd[1] = c_rotate_k(avx2, odd[1].re, odd[1].im, &EIGHTH_TURN, 31);
        odd[2] = c_times_minus_i_k(avx2, odd[2]);
        odd[3] = c_rotate_k(avx2, odd[3].re, odd[3].im, &THREE_EIGHTHS_TURN, 31);
        for k in 0..4 {
            out[k] = c_add_k(avx2, even[k], odd[k]);
            out[k + 4] = c_sub_k(avx2, even[k], odd[k]);
        }
    }
);

fearless_simd::kernel!(
    fn dft_k(avx2: Avx2, size: usize, input: &[Complex4], out: &mut [Complex4]) {
        match size {
            3 => {
                let (a, b, c) = dft3_k(avx2, input[0], input[1], input[2]);
                out[0] = a;
                out[1] = b;
                out[2] = c;
            }
            4 => {
                let mut tmp = [Complex4 {
                    re: _mm_setzero_si128(),
                    im: _mm_setzero_si128(),
                }; 4];
                dft4c_k(avx2, input, 1, &mut tmp);
                out[..4].copy_from_slice(&tmp);
            }
            8 => {
                let mut tmp = [Complex4 {
                    re: _mm_setzero_si128(),
                    im: _mm_setzero_si128(),
                }; 8];
                let arr: &[Complex4; 8] = input[..8].try_into().unwrap();
                dft8_k(avx2, arr, &mut tmp);
                out[..8].copy_from_slice(&tmp);
            }
            _ => {
                let mut tmp = [Complex4 {
                    re: _mm_setzero_si128(),
                    im: _mm_setzero_si128(),
                }; 9];
                let arr: &[Complex4; 9] = input[..9].try_into().unwrap();
                dft9_k(avx2, arr, &mut tmp);
                out[..9].copy_from_slice(&tmp);
            }
        }
    }
);

// DCT-IV of size n through a DFT of n/2 between two twiddles
// (kernels_lanes.h `dct4`).
fearless_simd::kernel!(
    #[allow(clippy::too_many_arguments)]
    fn dct4_k(
        avx2: Avx2,
        input: &[L4],
        stride: usize,
        n: usize,
        twiddle: &[[i32; 2]],
        pre_shift: u32,
        post_shift: u32,
        out: &mut [L4],
    ) {
        let zero = Complex4 {
            re: _mm_setzero_si128(),
            im: _mm_setzero_si128(),
        };
        let mut folded = [zero; 9];
        let mut spectrum = [zero; 9];
        for j in 0..n / 2 {
            folded[j] = c_rotate_k(
                avx2,
                input[stride * 2 * j],
                input[stride * (n - 1 - 2 * j)],
                &twiddle[j],
                pre_shift,
            );
        }
        dft_k(avx2, n / 2, &folded, &mut spectrum);
        for k in 0..n / 2 {
            let z = spectrum[k];
            out[2 * k] = round_shift_w_k(
                avx2,
                _mm256_add_epi64(
                    multiply_k(avx2, z.re, twiddle[k][0]),
                    multiply_k(avx2, z.im, twiddle[k][1]),
                ),
                post_shift,
            );
            out[n - 1 - 2 * k] = round_shift_w_k(
                avx2,
                _mm256_sub_epi64(
                    multiply_k(avx2, z.re, twiddle[k][1]),
                    multiply_k(avx2, z.im, twiddle[k][0]),
                ),
                post_shift,
            );
        }
    }
);

fearless_simd::kernel!(
    fn mdct_fold_k(avx2: Avx2, input: &[L4], window: &[i32], n: usize, u: &mut [L4]) {
        let quarter = n / 4;
        let mirror = 3 * n / 4 - 1;
        for k in 0..quarter {
            u[k] = round_shift_w_k(
                avx2,
                _mm256_sub_epi64(
                    _mm256_sub_epi64(
                        _mm256_setzero_si256(),
                        multiply_k(avx2, input[mirror - k], window[mirror - k]),
                    ),
                    multiply_k(avx2, input[mirror + 1 + k], window[mirror + 1 + k]),
                ),
                32,
            );
        }
        for k in quarter..n / 2 {
            u[k] = round_shift_w_k(
                avx2,
                _mm256_sub_epi64(
                    multiply_k(avx2, input[k - quarter], window[k - quarter]),
                    multiply_k(avx2, input[mirror - k], window[mirror - k]),
                ),
                32,
            );
        }
    }
);

// The long MDCT of each subband, lanes are consecutive subbands
// (kernels_lanes.h `mdct_bands` at LANES=4; kernels_x86.c
// `mdct_avx2`).
fearless_simd::kernel!(
    fn mdct_kernel(
        avx2: Avx2,
        previous: &[[i32; 32]; 18],
        current: &[[i32; 32]; 18],
        window: &[i32; 36],
        long_out: &mut [i32],
        short_out: Option<&mut [[i32; 192]; 3]>,
    ) {
        let mut short_out = short_out;
        for band in (0..32).step_by(LANES) {
            let mut input = [_mm_setzero_si128(); 36];
            for k in 0..18 {
                input[k] = load4_k(avx2, &previous[k][band..band + LANES]);
                input[k + 18] = load4_k(avx2, &current[k][band..band + LANES]);
            }
            let mut u = [_mm_setzero_si128(); 18];
            let mut lines = [_mm_setzero_si128(); 18];
            mdct_fold_k(avx2, &input, window, 36, &mut u);
            dct4_k(avx2, &u, 1, 18, &SHINE_DCT4_TWIDDLE_18, 33, 31, &mut lines);
            store_lines_k(avx2, &lines, 18, &mut long_out[band * 18..], 18, LANES);
            let Some(short) = short_out.as_deref_mut() else {
                continue;
            };
            for w in 0..3 {
                let mut lines6 = [_mm_setzero_si128(); 6];
                mdct_fold_k(
                    avx2,
                    &input[6 + 6 * w..],
                    &SHINE_MDCT_WINDOW_SHORT,
                    12,
                    &mut u,
                );
                dct4_k(avx2, &u, 1, 6, &SHINE_DCT4_TWIDDLE_6, 31, 33, &mut lines6);
                store_lines_k(avx2, &lines6, 6, &mut short[w][6 * band..], 6, LANES);
            }
        }
    }
);

// ---- attack peaks (kernels_x86.c `attack_peaks_avx2`) ----

fearless_simd::kernel!(
    #[inline]
    fn load_samples_k(avx2: Avx2, s: &[i16]) -> __m256i {
        _mm256_cvtepi16_epi32(fearless_simd::i16x8::from_slice(avx2, s).into())
    }
);

fearless_simd::kernel!(
    #[inline]
    fn max_epi64_k(_avx2: Avx2, a: __m256i, b: __m256i) -> __m256i {
        _mm256_blendv_epi8(b, a, _mm256_cmpgt_epi64(a, b))
    }
);

// h = in * 65536 + high * 256 + low (kernels_x86.c
// `attack_filter_run_avx2`). `x` is the input starting at the
// window's first sample (9 samples of headroom before it).
fearless_simd::kernel!(
    fn attack_filter_run_k(
        avx2: Avx2,
        x: &[i16],
        high_taps: &[__m256i; 5],
        low_taps: &[__m256i; 5],
        h: &mut [__m256i; 2],
    ) {
        let mut high = _mm256_setzero_si256();
        let mut low = high;
        for j in 0..5 {
            let pair = _mm256_add_epi32(
                load_samples_k(avx2, &x[2 * j..2 * j + 8]),
                load_samples_k(avx2, &x[18 - 2 * j..26 - 2 * j]),
            );
            high = _mm256_add_epi32(high, _mm256_mullo_epi32(pair, high_taps[j]));
            low = _mm256_add_epi32(low, _mm256_mullo_epi32(pair, low_taps[j]));
        }
        let scaled = _mm256_add_epi32(_mm256_slli_epi32(load_samples_k(avx2, &x[9..17]), 8), high);
        h[0] = _mm256_add_epi64(
            _mm256_slli_epi64(_mm256_cvtepi32_epi64(_mm256_castsi256_si128(scaled)), 8),
            _mm256_cvtepi32_epi64(_mm256_castsi256_si128(low)),
        );
        h[1] = _mm256_add_epi64(
            _mm256_slli_epi64(
                _mm256_cvtepi32_epi64(_mm256_extracti128_si256::<1>(scaled)),
                8,
            ),
            _mm256_cvtepi32_epi64(_mm256_extracti128_si256::<1>(low)),
        );
    }
);

fearless_simd::kernel!(
    fn attack_kernel(
        avx2: Avx2,
        input: &[i16],
        taps: &[i32; 5],
        h: &mut [i64; 576],
        peaks: &mut [i64; 9],
    ) {
        let mut high_taps = [_mm256_setzero_si256(); 5];
        let mut low_taps = [_mm256_setzero_si256(); 5];
        for j in 0..5 {
            high_taps[j] = _mm256_set1_epi32(taps[j] / 256);
            low_taps[j] = _mm256_set1_epi32(taps[j] % 256);
        }
        for run in 0..9 {
            let mut highest = _mm256_setzero_si256();
            let mut negated_lowest = highest;
            let mut n = 64 * run;
            while n < 64 * run + 64 {
                let mut out = [_mm256_setzero_si256(); 2];
                attack_filter_run_k(avx2, &input[n..], &high_taps, &low_taps, &mut out);
                for half in 0..2 {
                    let v: fearless_simd::i64x4<Avx2> = out[half].simd_into(avx2);
                    v.store_slice(&mut h[n + 4 * half..n + 4 * half + 4]);
                    highest = max_epi64_k(avx2, highest, out[half]);
                    negated_lowest = max_epi64_k(
                        avx2,
                        negated_lowest,
                        _mm256_sub_epi64(_mm256_setzero_si256(), out[half]),
                    );
                }
                n += 8;
            }
            let best = max_epi64_k(avx2, highest, negated_lowest);
            let mut lanes = [0i64; 4];
            let vb: fearless_simd::i64x4<Avx2> = best.simd_into(avx2);
            vb.store_slice(&mut lanes);
            let mut largest = lanes[0];
            for l in 1..4 {
                if lanes[l] > largest {
                    largest = lanes[l];
                }
            }
            peaks[run] = largest;
        }
    }
);

/// Attack filter peaks through the fearless_simd AVX2 level.
/// Bit-identical to `kernels_avx2::attack_peaks_avx2`.
pub fn attack_peaks_fearless(
    input: &[i16],
    taps: &[i32; 5],
    h: &mut [i64; 576],
    peaks: &mut [i64; 9],
) {
    match Level::new().as_avx2() {
        Some(avx2) => attack_kernel(avx2, input, taps, h, peaks),
        None => crate::kernels::attack_peaks(input, taps, h, peaks),
    }
}

/// Long/short MDCT of a granule through the fearless_simd AVX2
/// level; scalar fallback where the level is unavailable. The
/// plain contract applies and the result is bit-identical to
/// `kernels_avx2::mdct_avx2`.
pub fn mdct_fearless(
    previous: &[[i32; 32]; 18],
    current: &[[i32; 32]; 18],
    window: &[i32; 36],
    long_out: &mut [i32],
    short_out: Option<&mut [[i32; 192]; 3]>,
) {
    match Level::new().as_avx2() {
        Some(avx2) => mdct_kernel(avx2, previous, current, window, long_out, short_out),
        None => crate::kernels::mdct_plain(previous, current, window, long_out, short_out),
    }
}
