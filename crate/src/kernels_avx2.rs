//! The AVX2 kernel set of Shine 4.0 (`kernels_x86.c` on
//! `kernels_lanes.h` at LANES=4): the same integer operations as the
//! plain set, on 4-lane vectors, bit-identical to it. Every function
//! is `#[target_feature(enable = "avx2")]`; callers reach them only
//! through the dispatch wrappers in `kernels`, after runtime
//! detection at encoder initialisation.
//!
//! Lane types: `L4` is one i32 per lane, `W4` one i64 per lane. The
//! 32x32->64-bit products are `_mm256_mul_epi32` (vpmuldq), the
//! instruction the baseline instruction set lacks.

#![cfg(target_arch = "x86_64")]
// Loops index lanes/steps in the C transliteration order.
#![allow(clippy::needless_range_loop)]

use crate::kernels::{round_half, EIGHTH_TURN, SIN_PI_3, THREE_EIGHTHS_TURN};
use crate::tables40::*;
use std::arch::x86_64::*;

/// One 32-bit value per lane.
type L4 = __m128i;
/// One 64-bit value per lane.
type W4 = __m256i;

const LANES: usize = 4;
/// Folded filter width (kernels_body.h `FOLDED_WIDTH`).
const FOLDED_WIDTH: usize = 33;

#[target_feature(enable = "avx2")]
#[inline]
unsafe fn load4(p: *const i32) -> L4 {
    _mm_loadu_si128(p as *const __m128i)
}

#[target_feature(enable = "avx2")]
#[inline]
unsafe fn lane_add(a: L4, b: L4) -> L4 {
    _mm_add_epi32(a, b)
}

#[target_feature(enable = "avx2")]
#[inline]
unsafe fn lane_sub(a: L4, b: L4) -> L4 {
    _mm_sub_epi32(a, b)
}

#[target_feature(enable = "avx2")]
#[inline]
unsafe fn lane_neg(a: L4) -> L4 {
    _mm_sub_epi32(_mm_setzero_si128(), a)
}

#[target_feature(enable = "avx2")]
#[inline]
unsafe fn widen(x: L4) -> W4 {
    _mm256_cvtepi32_epi64(x)
}

/// vpmuldq: the WIDE_T products of lanes `x` and the scalar `f`.
#[target_feature(enable = "avx2")]
#[inline]
unsafe fn multiply(x: L4, f: i32) -> W4 {
    _mm256_mul_epi32(_mm256_cvtepi32_epi64(x), _mm256_set1_epi64x(f as i64))
}

/// The low 32 bits of `x >> shift` (kernels_x86.c `shift_narrow_avx2`):
/// AVX2 has no 64-bit arithmetic shift; for shift < 32 the low
/// halves of a logical shift, otherwise the high ones of an
/// arithmetic 32-bit shift.
#[target_feature(enable = "avx2")]
#[inline]
unsafe fn shift_narrow(x: W4, shift: i32) -> L4 {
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

#[target_feature(enable = "avx2")]
#[inline]
unsafe fn round_shift_w(value: W4, shift: u32) -> L4 {
    shift_narrow(
        _mm256_add_epi64(value, _mm256_set1_epi64x(1i64 << (shift - 1))),
        shift as i32,
    )
}

#[target_feature(enable = "avx2")]
#[inline]
unsafe fn transpose4(v: &mut [L4; 4]) {
    let low01 = _mm_unpacklo_epi32(v[0], v[1]);
    let low23 = _mm_unpacklo_epi32(v[2], v[3]);
    let high01 = _mm_unpackhi_epi32(v[0], v[1]);
    let high23 = _mm_unpackhi_epi32(v[2], v[3]);
    v[0] = _mm_unpacklo_epi64(low01, low23);
    v[1] = _mm_unpackhi_epi64(low01, low23);
    v[2] = _mm_unpacklo_epi64(high01, high23);
    v[3] = _mm_unpackhi_epi64(high01, high23);
}

/// Lane `l` of `lines[k]` to `out[l * stride + k]`, for the first
/// `count` lanes (kernels_lanes.h `store_lines` with TRANSPOSE).
#[target_feature(enable = "avx2")]
unsafe fn store_lines(lines: &[L4], n: usize, out: &mut [i32], stride: usize, count: usize) {
    let mut k = 0;
    while k + LANES <= n {
        let mut runs: [L4; 4] = [lines[k], lines[k + 1], lines[k + 2], lines[k + 3]];
        transpose4(&mut runs);
        for l in 0..count {
            let dst = out.as_mut_ptr().add(l * stride + k);
            _mm_storeu_si128(dst as *mut __m128i, runs[l]);
        }
        k += LANES;
    }
    while k < n {
        let mut tmp = [0i32; 4];
        _mm_storeu_si128(tmp.as_mut_ptr() as *mut __m128i, lines[k]);
        for l in 0..count {
            out[l * stride + k] = tmp[l];
        }
        k += 1;
    }
}

#[derive(Clone, Copy)]
struct Complex4 {
    re: L4,
    im: L4,
}

#[target_feature(enable = "avx2")]
#[inline]
unsafe fn c_add(a: Complex4, b: Complex4) -> Complex4 {
    Complex4 {
        re: lane_add(a.re, b.re),
        im: lane_add(a.im, b.im),
    }
}

#[target_feature(enable = "avx2")]
#[inline]
unsafe fn c_sub(a: Complex4, b: Complex4) -> Complex4 {
    Complex4 {
        re: lane_sub(a.re, b.re),
        im: lane_sub(a.im, b.im),
    }
}

#[target_feature(enable = "avx2")]
#[inline]
unsafe fn c_times_minus_i(a: Complex4) -> Complex4 {
    Complex4 {
        re: a.im,
        im: lane_neg(a.re),
    }
}

/// (re + i im) (cos - i sin) / 2**shift, from the Q31 (cos, sin).
#[target_feature(enable = "avx2")]
unsafe fn c_rotate(re: L4, im: L4, turn: &[i32; 2], shift: u32) -> Complex4 {
    Complex4 {
        re: round_shift_w(
            _mm256_add_epi64(multiply(re, turn[0]), multiply(im, turn[1])),
            shift,
        ),
        im: round_shift_w(
            _mm256_sub_epi64(multiply(im, turn[0]), multiply(re, turn[1])),
            shift,
        ),
    }
}

#[target_feature(enable = "avx2")]
unsafe fn dft3_avx2(
    mut x0: Complex4,
    mut x1: Complex4,
    mut x2: Complex4,
) -> (Complex4, Complex4, Complex4) {
    let sum = c_add(x1, x2);
    let difference = c_sub(x1, x2);
    let middle = Complex4 {
        re: lane_sub(x0.re, round_shift_w(widen(sum.re), 1)),
        im: lane_sub(x0.im, round_shift_w(widen(sum.im), 1)),
    };
    let side = Complex4 {
        re: round_shift_w(multiply(difference.re, SIN_PI_3), 31),
        im: round_shift_w(multiply(difference.im, SIN_PI_3), 31),
    };
    x0 = c_add(x0, sum);
    x1.re = lane_add(middle.re, side.im);
    x1.im = lane_sub(middle.im, side.re);
    x2.re = lane_sub(middle.re, side.im);
    x2.im = lane_add(middle.im, side.re);
    (x0, x1, x2)
}

#[target_feature(enable = "avx2")]
unsafe fn dft9_avx2(input: &[Complex4; 9], out: &mut [Complex4; 9]) {
    let mut x = *input;
    for n in 0..3 {
        let (a, b, c) = dft3_avx2(x[n], x[n + 3], x[n + 6]);
        x[n] = a;
        x[n + 3] = b;
        x[n + 6] = c;
    }
    x[4] = c_rotate(x[4].re, x[4].im, &SHINE_DFT9_TWIDDLE[0], 31);
    x[5] = c_rotate(x[5].re, x[5].im, &SHINE_DFT9_TWIDDLE[1], 31);
    x[7] = c_rotate(x[7].re, x[7].im, &SHINE_DFT9_TWIDDLE[1], 31);
    x[8] = c_rotate(x[8].re, x[8].im, &SHINE_DFT9_TWIDDLE[2], 31);
    for k in 0..3 {
        let (a, b, c) = dft3_avx2(x[3 * k], x[3 * k + 1], x[3 * k + 2]);
        x[3 * k] = a;
        x[3 * k + 1] = b;
        x[3 * k + 2] = c;
        for j in 0..3 {
            out[k + 3 * j] = x[3 * k + j];
        }
    }
}

#[target_feature(enable = "avx2")]
unsafe fn dft4_avx2(input: &[Complex4], stride: usize, out: &mut [Complex4; 4]) {
    let even0 = c_add(input[0], input[2 * stride]);
    let even1 = c_sub(input[0], input[2 * stride]);
    let odd0 = c_add(input[stride], input[3 * stride]);
    let odd1 = c_times_minus_i(c_sub(input[stride], input[3 * stride]));
    out[0] = c_add(even0, odd0);
    out[1] = c_add(even1, odd1);
    out[2] = c_sub(even0, odd0);
    out[3] = c_sub(even1, odd1);
}

#[target_feature(enable = "avx2")]
unsafe fn dft8_avx2(input: &[Complex4; 8], out: &mut [Complex4; 8]) {
    let zero = Complex4 {
        re: _mm_setzero_si128(),
        im: _mm_setzero_si128(),
    };
    let mut even = [zero; 4];
    let mut odd = [zero; 4];
    dft4_avx2(input, 2, &mut even);
    dft4_avx2(&input[1..], 2, &mut odd);
    odd[1] = c_rotate(odd[1].re, odd[1].im, &EIGHTH_TURN, 31);
    odd[2] = c_times_minus_i(odd[2]);
    odd[3] = c_rotate(odd[3].re, odd[3].im, &THREE_EIGHTHS_TURN, 31);
    for k in 0..4 {
        out[k] = c_add(even[k], odd[k]);
        out[k + 4] = c_sub(even[k], odd[k]);
    }
}

#[target_feature(enable = "avx2")]
unsafe fn dft_avx2(size: usize, input: &[Complex4], out: &mut [Complex4]) {
    match size {
        3 => {
            let (a, b, c) = dft3_avx2(input[0], input[1], input[2]);
            out[0] = a;
            out[1] = b;
            out[2] = c;
        }
        4 => {
            let mut tmp = [Complex4 {
                re: _mm_setzero_si128(),
                im: _mm_setzero_si128(),
            }; 4];
            dft4_avx2(input, 1, &mut tmp);
            out[..4].copy_from_slice(&tmp);
        }
        8 => {
            let mut tmp = [Complex4 {
                re: _mm_setzero_si128(),
                im: _mm_setzero_si128(),
            }; 8];
            let arr: &[Complex4; 8] = input[..8].try_into().unwrap();
            dft8_avx2(arr, &mut tmp);
            out[..8].copy_from_slice(&tmp);
        }
        _ => {
            let mut tmp = [Complex4 {
                re: _mm_setzero_si128(),
                im: _mm_setzero_si128(),
            }; 9];
            let arr: &[Complex4; 9] = input[..9].try_into().unwrap();
            dft9_avx2(arr, &mut tmp);
            out[..9].copy_from_slice(&tmp);
        }
    }
}

/// DCT-IV of size n through a DFT of n/2 between two twiddles
/// (kernels_lanes.h `dct4`).
#[target_feature(enable = "avx2")]
unsafe fn dct4_avx2(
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
        folded[j] = c_rotate(
            input[stride * 2 * j],
            input[stride * (n - 1 - 2 * j)],
            &twiddle[j],
            pre_shift,
        );
    }
    dft_avx2(n / 2, &folded, &mut spectrum);
    for k in 0..n / 2 {
        let z = spectrum[k];
        out[2 * k] = round_shift_w(
            _mm256_add_epi64(multiply(z.re, twiddle[k][0]), multiply(z.im, twiddle[k][1])),
            post_shift,
        );
        out[n - 1 - 2 * k] = round_shift_w(
            _mm256_sub_epi64(multiply(z.re, twiddle[k][1]), multiply(z.im, twiddle[k][0])),
            post_shift,
        );
    }
}

/// out[k] = sum of in[stride * m] * table[k][m] / 2**32, rounded once
/// (kernels_lanes.h `cosine_product`).
#[target_feature(enable = "avx2")]
unsafe fn cosine_product_avx2(
    input: &[L4],
    stride: usize,
    n: usize,
    table: &[&[i32]],
    out: &mut [L4],
) {
    for k in 0..n {
        let mut sum = multiply(input[0], table[k][0]);
        for m in 1..n {
            sum = _mm256_add_epi64(sum, multiply(input[stride * m], table[k][m]));
        }
        out[k] = round_shift_w(sum, 32);
    }
}

#[target_feature(enable = "avx2")]
unsafe fn dct3_merge_avx2(even: &[L4], odd: &[L4], n: usize, out: &mut [L4]) {
    for i in 0..n {
        out[i] = lane_add(even[i], odd[i]);
        out[2 * n - 1 - i] = lane_sub(even[i], odd[i]);
    }
}

/// DCT-III of size 32 split into smaller DCTs (kernels_lanes.h
/// `filter_dct3_32`).
#[target_feature(enable = "avx2")]
unsafe fn filter_dct3_32_avx2(a: &[L4; 32], s: &mut [L4; 32]) {
    let t3: [&[i32]; 2] = [&SHINE_DCT3_2[0], &SHINE_DCT3_2[1]];
    let t4_2: [&[i32]; 2] = [&SHINE_DCT4_2[0], &SHINE_DCT4_2[1]];
    let t4_4: [&[i32]; 4] = [
        &SHINE_DCT4_4[0],
        &SHINE_DCT4_4[1],
        &SHINE_DCT4_4[2],
        &SHINE_DCT4_4[3],
    ];
    let z = _mm_setzero_si128();
    let mut even2 = [z; 2];
    let mut odd2 = [z; 2];
    let mut even4 = [z; 4];
    let mut odd4 = [z; 4];
    let mut even8 = [z; 8];
    let mut odd8 = [z; 8];
    let mut even16 = [z; 16];
    let mut odd16 = [z; 16];

    cosine_product_avx2(a, 16, 2, &t3, &mut even2);
    cosine_product_avx2(&a[8..], 16, 2, &t4_2, &mut odd2);
    dct3_merge_avx2(&even2, &odd2, 2, &mut even4);
    cosine_product_avx2(&a[4..], 8, 4, &t4_4, &mut odd4);
    dct3_merge_avx2(&even4, &odd4, 4, &mut even8);
    dct4_avx2(&a[2..], 4, 8, &SHINE_DCT4_TWIDDLE_8, 31, 32, &mut odd8);
    dct3_merge_avx2(&even8, &odd8, 8, &mut even16);
    dct4_avx2(&a[1..], 2, 16, &SHINE_DCT4_TWIDDLE_16, 31, 32, &mut odd16);
    dct3_merge_avx2(&even16, &odd16, 16, s);
}

/// The windows of a run of 8 taps, as vpmuldq multiplies them: the
/// even taps in `even`, the odd ones in `odd`, each in the low half
/// of a 64-bit lane, negated when `negate` (kernels_x86.c
/// `fold_window_avx2`).
struct FoldWindow {
    even: [__m256i; 8],
    odd: [__m256i; 8],
}

#[target_feature(enable = "avx2")]
unsafe fn fold_window(window: *const i32, negate: bool) -> FoldWindow {
    let mut taps = FoldWindow {
        even: [_mm256_setzero_si256(); 8],
        odd: [_mm256_setzero_si256(); 8],
    };
    for j in 0..8 {
        let mut run = _mm256_loadu_si256(window.add(64 * j) as *const __m256i);
        if negate {
            run = _mm256_sub_epi32(_mm256_setzero_si256(), run);
        }
        taps.even[j] = run;
        taps.odd[j] = _mm256_srli_epi64::<32>(run);
    }
    taps
}

/// The windowed sums y[i] of a filter step for 8 consecutive i, from
/// the samples x at the first of them.
#[target_feature(enable = "avx2")]
unsafe fn fold_sums(x: *const i32, taps: &FoldWindow) -> (__m256i, __m256i) {
    let mut even_sums = _mm256_setzero_si256();
    let mut odd_sums = even_sums;
    for j in 0..8 {
        let run = _mm256_loadu_si256(x.add(64 * j) as *const __m256i);
        even_sums = _mm256_add_epi64(even_sums, _mm256_mul_epi32(run, taps.even[j]));
        odd_sums = _mm256_add_epi64(
            odd_sums,
            _mm256_mul_epi32(_mm256_srli_epi64::<32>(run), taps.odd[j]),
        );
    }
    (even_sums, odd_sums)
}

/// (ahead + behind) / 2**32, rounded, in the high half of each
/// 64-bit lane, from the run behind in reverse lane order.
#[target_feature(enable = "avx2")]
#[inline]
unsafe fn fold_pair(ahead: __m256i, behind: __m256i) -> __m256i {
    let half = _mm256_set1_epi64x(1i64 << 31);
    _mm256_add_epi64(
        _mm256_add_epi64(ahead, _mm256_permute4x64_epi64::<0x1B>(behind)),
        half,
    )
}

/// `filter_fold_run` on 8 taps. Lane l of the run behind pairs with
/// tap 7 - l: its odd taps meet the even ones ahead.
#[target_feature(enable = "avx2")]
unsafe fn fold_run_avx2(x: &[i32], first: usize, folded: &mut [[i32; FOLDED_WIDTH]; 18]) {
    let ahead = 16 + first;
    let behind = ((9i32 - first as i32) & 63) as usize;
    let window = SHINE_ENWINDOW.as_ptr();
    let ahead_taps = fold_window(window.add(ahead), false);
    let behind_taps = fold_window(window.add(behind), first > 16);
    for step in 0..18 {
        let in_ptr = x.as_ptr().add(32 * (17 - step));
        let (ahead_even, ahead_odd) = fold_sums(in_ptr.add(ahead), &ahead_taps);
        let (behind_even, behind_odd) = fold_sums(in_ptr.add(behind), &behind_taps);
        let even = fold_pair(ahead_even, behind_odd);
        let odd = fold_pair(ahead_odd, behind_even);
        let dst = folded[step].as_mut_ptr().add(first);
        _mm256_storeu_si256(
            dst as *mut __m256i,
            _mm256_blend_epi32::<0xAA>(_mm256_srli_epi64::<32>(even), odd),
        );
    }
}

/// folded[step][0] = a[0] = y[16] (kernels_lanes.h
/// `filter_fold_centre`, scalar in the C too).
#[target_feature(enable = "avx2")]
unsafe fn filter_fold_centre(x: &[i32], folded: &mut [[i32; FOLDED_WIDTH]; 18]) {
    for step in 0..18 {
        let in_ptr = x.as_ptr().add(32 * (17 - step) + 16);
        let mut sum: i64 = 0;
        for j in 0..8 {
            let sample = *in_ptr.add(64 * j) as i64;
            let tap = SHINE_ENWINDOW[64 * j + 16] as i64;
            sum = sum.wrapping_add(sample.wrapping_mul(tap));
        }
        folded[step][0] = round_half(sum);
    }
}

/// The first `count` lanes are the filter steps from `step` on
/// (kernels_lanes.h `filter_dct3_batch` with TRANSPOSE).
#[target_feature(enable = "avx2")]
unsafe fn filter_dct3_batch_avx2(
    folded: &[[i32; FOLDED_WIDTH]; 18],
    step: usize,
    count: usize,
    s: &mut [[i32; 32]; 18],
) {
    let mut a = [_mm_setzero_si128(); 32];
    let mut subbands = [_mm_setzero_si128(); 32];
    for n in (0..32).step_by(LANES) {
        for l in 0..LANES {
            let row = step + if l < count { l } else { 0 };
            a[n + l] = load4(folded[row].as_ptr().add(n));
        }
        let chunk: &mut [L4; 4] = (&mut a[n..n + 4]).try_into().unwrap();
        transpose4(chunk);
    }
    filter_dct3_32_avx2(&a, &mut subbands);
    store_lines(&subbands, 32, &mut s[step], 32, count);
}

/// The analysis filter over a granule (kernels_x86.c `filter_avx2`
/// via `filter_granule_avx2`).
///
/// # Safety
/// Requires AVX2 (the caller detects it); `x` must hold at least
/// 1056 samples, as in `filter_plain`.
pub fn filter_avx2(x: &[i32], s: &mut [[i32; 32]; 18]) {
    if is_x86_feature_detected!("avx2") {
        // SAFETY: AVX2 support verified by the detection above.
        unsafe { filter_avx2_impl(x, s) }
    } else {
        crate::kernels::filter_plain(x, s)
    }
}

#[target_feature(enable = "avx2")]
unsafe fn filter_avx2_impl(x: &[i32], s: &mut [[i32; 32]; 18]) {
    let mut folded = [[0i32; FOLDED_WIDTH]; 18];
    filter_fold_centre(x, &mut folded);
    for first in (1..=32).step_by(8) {
        fold_run_avx2(x, first, &mut folded);
    }
    for step in (0..16).step_by(LANES) {
        filter_dct3_batch_avx2(&folded, step, LANES, s);
    }
    filter_dct3_batch_avx2(&folded, 16, 2, s);
}

/// The windowed MDCT input folded to the DCT-IV input, halved
/// (kernels_lanes.h `mdct_fold`).
#[target_feature(enable = "avx2")]
unsafe fn mdct_fold_avx2(input: &[L4], window: &[i32], n: usize, u: &mut [L4]) {
    let quarter = n / 4;
    let mirror = 3 * n / 4 - 1;
    for k in 0..quarter {
        u[k] = round_shift_w(
            _mm256_sub_epi64(
                _mm256_sub_epi64(
                    _mm256_setzero_si256(),
                    multiply(input[mirror - k], window[mirror - k]),
                ),
                multiply(input[mirror + 1 + k], window[mirror + 1 + k]),
            ),
            32,
        );
    }
    for k in quarter..n / 2 {
        u[k] = round_shift_w(
            _mm256_sub_epi64(
                multiply(input[k - quarter], window[k - quarter]),
                multiply(input[mirror - k], window[mirror - k]),
            ),
            32,
        );
    }
}

/// The long MDCT of each subband, lanes are consecutive subbands
/// (kernels_lanes.h `mdct_bands` at LANES=4; kernels_x86.c
/// `mdct_avx2`).
///
/// # Safety
/// Requires AVX2; `long_out` must hold at least 576 values and
/// `short_out`, when given, the plain contract's arrays.
pub fn mdct_avx2(
    previous: &[[i32; 32]; 18],
    current: &[[i32; 32]; 18],
    window: &[i32; 36],
    long_out: &mut [i32],
    short_out: Option<&mut [[i32; 192]; 3]>,
) {
    if is_x86_feature_detected!("avx2") {
        // SAFETY: AVX2 support verified by the detection above.
        unsafe { mdct_avx2_impl(previous, current, window, long_out, short_out) }
    } else {
        crate::kernels::mdct_plain(previous, current, window, long_out, short_out)
    }
}

#[target_feature(enable = "avx2")]
unsafe fn mdct_avx2_impl(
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
            input[k] = load4(previous[k].as_ptr().add(band));
            input[k + 18] = load4(current[k].as_ptr().add(band));
        }
        let mut u = [_mm_setzero_si128(); 18];
        let mut lines = [_mm_setzero_si128(); 18];
        mdct_fold_avx2(&input, window, 36, &mut u);
        dct4_avx2(&u, 1, 18, &SHINE_DCT4_TWIDDLE_18, 33, 31, &mut lines);
        store_lines(&lines, 18, &mut long_out[band * 18..], 18, LANES);
        let Some(short) = short_out.as_deref_mut() else {
            continue;
        };
        for w in 0..3 {
            let mut lines6 = [_mm_setzero_si128(); 6];
            mdct_fold_avx2(&input[6 + 6 * w..], &SHINE_MDCT_WINDOW_SHORT, 12, &mut u);
            dct4_avx2(&u, 1, 6, &SHINE_DCT4_TWIDDLE_6, 31, 33, &mut lines6);
            store_lines(&lines6, 6, &mut short[w][6 * band..], 6, LANES);
        }
    }
}

/// The largest of n quantised values, and in *nonzero how many are
/// not 0 (kernels_x86.c `ix_max_nonzero_avx2`). Values are counts,
/// so the signed lane compare is the C unsigned compare's result.
///
/// # Safety
/// Requires AVX2.
pub fn ix_max_nonzero_avx2(ix: &[i32], nonzero: &mut i32) -> u32 {
    if is_x86_feature_detected!("avx2") {
        // SAFETY: AVX2 support verified by the detection above.
        unsafe { ix_max_nonzero_avx2_impl(ix, nonzero) }
    } else {
        crate::kernels::ix_max_nonzero(ix, nonzero)
    }
}

#[target_feature(enable = "avx2")]
unsafe fn ix_max_nonzero_avx2_impl(ix: &[i32], nonzero: &mut i32) -> u32 {
    let zero = _mm256_setzero_si256();
    let ones = _mm256_set1_epi32(-1);
    let mut max = zero;
    let mut nonzero_lanes = zero;
    let mut i = 0;
    while i < ix.len() {
        let count = (ix.len() - i).min(8);
        let run = if count == 8 {
            _mm256_loadu_si256(ix.as_ptr().add(i) as *const __m256i)
        } else {
            let mut buf = [0i32; 8];
            buf[..count].copy_from_slice(&ix[i..i + count]);
            _mm256_loadu_si256(buf.as_ptr() as *const __m256i)
        };
        max = _mm256_blendv_epi8(max, run, _mm256_cmpgt_epi32(run, max));
        // COUNT(run != 0): the compare gives all-ones lanes, negated
        // to 1 per non-zero lane.
        let is_zero = _mm256_cmpeq_epi32(run, zero);
        nonzero_lanes = _mm256_add_epi32(
            nonzero_lanes,
            _mm256_sub_epi32(zero, _mm256_andnot_si256(is_zero, ones)),
        );
        i += count;
    }
    let mut max_lanes = [0i32; 8];
    let mut nz_lanes = [0i32; 8];
    _mm256_storeu_si256(max_lanes.as_mut_ptr() as *mut __m256i, max);
    _mm256_storeu_si256(nz_lanes.as_mut_ptr() as *mut __m256i, nonzero_lanes);
    let mut largest = 0u32;
    let mut count = 0u32;
    for l in 0..8 {
        if (max_lanes[l] as u32) > largest {
            largest = max_lanes[l] as u32;
        }
        count = count.wrapping_add(nz_lanes[l] as u32);
    }
    *nonzero = count as i32;
    largest
}

/// The 8 int16_t from `in`, widened.
#[target_feature(enable = "avx2")]
#[inline]
unsafe fn load_samples(p: *const i16) -> __m256i {
    _mm256_cvtepi16_epi32(_mm_loadu_si128(p as *const __m128i))
}

#[target_feature(enable = "avx2")]
#[inline]
unsafe fn max_epi64(a: __m256i, b: __m256i) -> __m256i {
    _mm256_blendv_epi8(b, a, _mm256_cmpgt_epi64(a, b))
}

/// h = in * 65536 + high * 256 + low (kernels_x86.c
/// `attack_filter_run_avx2`).
#[target_feature(enable = "avx2")]
unsafe fn attack_filter_run(
    input: *const i16,
    high_taps: &[__m256i; 5],
    low_taps: &[__m256i; 5],
    h: &mut [__m256i; 2],
) {
    let mut high = _mm256_setzero_si256();
    let mut low = high;
    for j in 0..5 {
        let pair = _mm256_add_epi32(
            load_samples(input.wrapping_offset(-9 + 2 * j as isize)),
            load_samples(input.wrapping_offset(9 - 2 * j as isize)),
        );
        high = _mm256_add_epi32(high, _mm256_mullo_epi32(pair, high_taps[j]));
        low = _mm256_add_epi32(low, _mm256_mullo_epi32(pair, low_taps[j]));
    }
    let scaled = _mm256_add_epi32(_mm256_slli_epi32(load_samples(input), 8), high);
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

/// The attack filter of the 576 samples starting 9 into `input`,
/// and the largest magnitude in each run of 64 (kernels_x86.c
/// `attack_peaks_avx2`). `input` starts 9 samples before the
/// window, as the C pointer does.
///
/// # Safety
/// Requires AVX2; `input` must hold at least 594 samples, as in
/// `attack_peaks`.
pub fn attack_peaks_avx2(input: &[i16], taps: &[i32; 5], h: &mut [i64; 576], peaks: &mut [i64; 9]) {
    if is_x86_feature_detected!("avx2") {
        // SAFETY: AVX2 support verified by the detection above.
        unsafe { attack_peaks_avx2_impl(input, taps, h, peaks) }
    } else {
        crate::kernels::attack_peaks(input, taps, h, peaks)
    }
}

#[target_feature(enable = "avx2")]
unsafe fn attack_peaks_avx2_impl(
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
    let base = input.as_ptr().add(9);
    for run in 0..9 {
        let mut highest = _mm256_setzero_si256();
        let mut negated_lowest = highest;
        let mut n = 64 * run;
        while n < 64 * run + 64 {
            let mut out = [_mm256_setzero_si256(); 2];
            attack_filter_run(base.add(n), &high_taps, &low_taps, &mut out);
            for half in 0..2 {
                let dst = h.as_mut_ptr().add(n + 4 * half);
                _mm256_storeu_si256(dst as *mut __m256i, out[half]);
                highest = max_epi64(highest, out[half]);
                negated_lowest = max_epi64(
                    negated_lowest,
                    _mm256_sub_epi64(_mm256_setzero_si256(), out[half]),
                );
            }
            n += 8;
        }
        let best = max_epi64(highest, negated_lowest);
        let mut lanes = [0i64; 4];
        _mm256_storeu_si256(lanes.as_mut_ptr() as *mut __m256i, best);
        let mut largest = lanes[0];
        for l in 1..4 {
            if lanes[l] > largest {
                largest = lanes[l];
            }
        }
        peaks[run] = largest;
    }
}

/// Squares of magnitudes at scale 2^-shift replacing those in
/// `energy`, sums into `energy_t` (kernels_x86.c
/// `line_energies_avx2`).
///
/// # Safety
/// Requires AVX2; the three slices must have equal length.
pub fn line_energies_avx2(
    magnitude: &[u32],
    shift: u32,
    shift_t: u32,
    rescale: u32,
    energy: &mut [u64],
    energy_t: &mut [u64],
) {
    if is_x86_feature_detected!("avx2") {
        // SAFETY: AVX2 support verified by the detection above.
        unsafe { line_energies_avx2_impl(magnitude, shift, shift_t, rescale, energy, energy_t) }
    } else {
        crate::kernels::line_energies(magnitude, shift, shift_t, rescale, energy, energy_t)
    }
}

#[target_feature(enable = "avx2")]
unsafe fn line_energies_avx2_impl(
    magnitude: &[u32],
    shift: u32,
    shift_t: u32,
    rescale: u32,
    energy: &mut [u64],
    energy_t: &mut [u64],
) {
    let by = _mm_cvtsi32_si128(shift as i32);
    let by_t = _mm_cvtsi32_si128(shift_t as i32);
    let by_rescale = _mm_cvtsi32_si128(rescale as i32);
    let lines = magnitude.len();
    let mut k = 0;
    while k + 4 <= lines {
        let m = _mm256_cvtepu32_epi64(_mm_loadu_si128(magnitude.as_ptr().add(k) as *const __m128i));
        let square = _mm256_mul_epu32(m, m);
        let before = _mm256_loadu_si256(energy.as_ptr().add(k) as *const __m256i);
        let dst_t = energy_t.as_mut_ptr().add(k) as *mut __m256i;
        _mm256_storeu_si256(
            dst_t,
            _mm256_add_epi64(
                _mm256_srl_epi64(square, by_t),
                _mm256_srl_epi64(before, by_rescale),
            ),
        );
        let dst = energy.as_mut_ptr().add(k) as *mut __m256i;
        _mm256_storeu_si256(dst, _mm256_srl_epi64(square, by));
        k += 4;
    }
    if k < lines {
        crate::kernels::line_energies(
            &magnitude[k..],
            shift,
            shift_t,
            rescale,
            &mut energy[k..],
            &mut energy_t[k..],
        );
    }
}
