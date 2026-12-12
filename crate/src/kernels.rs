//! Scalar ("plain") kernels of Shine 4.0: the polyphase filter bank's
//! DCT-III-32, the long/short MDCT, and the psy attack/energy helpers.
//!
//! The C reference defines its result with the plain set (`kernels.c`,
//! `kernels_body.h`, `kernels_lanes.h` at LANES=1); the NEON/AVX2 sets
//! are bit-identical to it. The AVX2 set lives in `kernels_avx2` and
//! is reached through the dispatch wrappers at the bottom of this
//! module. All arithmetic is the C integer arithmetic: i32 wrapping
//! adds/subs (bounded in range by the C design comments, wrapping so
//! debug builds cannot panic) and i64 products with the same shifts.

use crate::tables40::*;

/// `2**31 sin(pi / 3)` (kernels_body.h).
pub(crate) const SIN_PI_3: i32 = 1859775393;
/// cos/sin of pi/4, Q31.
pub(crate) const EIGHTH_TURN: [i32; 2] = [1518500250, 1518500250];
/// cos/sin of 3pi/4, Q31.
pub(crate) const THREE_EIGHTHS_TURN: [i32; 2] = [-1518500250, 1518500250];

/// value / 2**32, rounded (kernels_body.h `round_half`).
pub(crate) fn round_half(value: i64) -> i32 {
    ((value.wrapping_add(1i64 << 31)) >> 32) as i32
}

/// `(value + 2**(shift-1)) >> shift`, low 32 bits (kernels_lanes.h
/// `round_shift` at shifting narrow, arithmetic shift).
fn round_shift(value: i64, shift: u32) -> i32 {
    (value.wrapping_add(1i64 << (shift - 1)) >> shift) as i32
}

/// 64-bit windowed sums for one filter step (kernels_body.h
/// `filter_window`): y[i] = sum_j x[64j+i] * enwindow[64j+i].
fn filter_window(x: &[i32], y: &mut [i64; 64]) {
    y.fill(0);
    for j in 0..8 {
        for i in 0..64 {
            y[i] = y[i].wrapping_add(x[64 * j + i] as i64 * SHINE_ENWINDOW[64 * j + i] as i64);
        }
    }
}

/// a[0] = y[16] rounded; a[n] collects cos((2i+1) n pi / 64) terms
/// (kernels_body.h `filter_fold`).
fn filter_fold(y: &[i64; 64], a: &mut [i32; 32]) {
    a[0] = round_half(y[16]);
    for n in 1..=16 {
        a[n] = round_half(y[16 + n].wrapping_add(y[16 - n]));
    }
    for n in 17..32 {
        a[n] = round_half(y[16 + n].wrapping_sub(y[80 - n]));
    }
}

#[derive(Clone, Copy)]
struct Complex {
    re: i32,
    im: i32,
}

fn c_add(a: Complex, b: Complex) -> Complex {
    Complex {
        re: a.re.wrapping_add(b.re),
        im: a.im.wrapping_add(b.im),
    }
}
fn c_sub(a: Complex, b: Complex) -> Complex {
    Complex {
        re: a.re.wrapping_sub(b.re),
        im: a.im.wrapping_sub(b.im),
    }
}
fn c_times_minus_i(a: Complex) -> Complex {
    Complex {
        re: a.im,
        im: a.re.wrapping_neg(),
    }
}

/// (re + i im) (cos - i sin) / 2**shift, Q31 turn (kernels_lanes.h
/// `rotate`).
fn c_rotate(re: i32, im: i32, turn: &[i32; 2], shift: u32) -> Complex {
    Complex {
        re: round_shift(
            re as i64 * turn[0] as i64 + im as i64 * turn[1] as i64,
            shift,
        ),
        im: round_shift(
            im as i64 * turn[0] as i64 - re as i64 * turn[1] as i64,
            shift,
        ),
    }
}

fn dft3(x0in: Complex, x1in: Complex, x2in: Complex) -> (Complex, Complex, Complex) {
    let (mut x0, mut x1, mut x2) = (x0in, x1in, x2in);
    let sum = c_add(x1, x2);
    let difference = c_sub(x1, x2);
    let middle = Complex {
        re: x0.re.wrapping_sub(round_shift(sum.re as i64, 1)),
        im: x0.im.wrapping_sub(round_shift(sum.im as i64, 1)),
    };
    let side = Complex {
        re: round_shift(difference.re as i64 * SIN_PI_3 as i64, 31),
        im: round_shift(difference.im as i64 * SIN_PI_3 as i64, 31),
    };
    x0 = c_add(x0, sum);
    x1.re = middle.re.wrapping_add(side.im);
    x1.im = middle.im.wrapping_sub(side.re);
    x2.re = middle.re.wrapping_sub(side.im);
    x2.im = middle.im.wrapping_add(side.re);
    (x0, x1, x2)
}

fn dft9(input: &[Complex; 9], out: &mut [Complex; 9]) {
    let mut x = *input;
    for n in 0..3 {
        let (a, b, c) = dft3(x[n], x[n + 3], x[n + 6]);
        x[n] = a;
        x[n + 3] = b;
        x[n + 6] = c;
    }
    x[4] = c_rotate(x[4].re, x[4].im, &SHINE_DFT9_TWIDDLE[0], 31);
    x[5] = c_rotate(x[5].re, x[5].im, &SHINE_DFT9_TWIDDLE[1], 31);
    x[7] = c_rotate(x[7].re, x[7].im, &SHINE_DFT9_TWIDDLE[1], 31);
    x[8] = c_rotate(x[8].re, x[8].im, &SHINE_DFT9_TWIDDLE[2], 31);
    for k in 0..3 {
        let (a, b, c) = dft3(x[3 * k], x[3 * k + 1], x[3 * k + 2]);
        x[3 * k] = a;
        x[3 * k + 1] = b;
        x[3 * k + 2] = c;
        for j in 0..3 {
            out[k + 3 * j] = x[3 * k + j];
        }
    }
}

fn dft4_stride(input: &[Complex], stride: usize, out: &mut [Complex; 4]) {
    let even0 = c_add(input[0], input[2 * stride]);
    let even1 = c_sub(input[0], input[2 * stride]);
    let odd0 = c_add(input[stride], input[3 * stride]);
    let odd1 = c_times_minus_i(c_sub(input[stride], input[3 * stride]));
    out[0] = c_add(even0, odd0);
    out[1] = c_add(even1, odd1);
    out[2] = c_sub(even0, odd0);
    out[3] = c_sub(even1, odd1);
}

fn dft8(input: &[Complex; 8], out: &mut [Complex; 8]) {
    let mut even = [Complex { re: 0, im: 0 }; 4];
    let mut odd = [Complex { re: 0, im: 0 }; 4];
    dft4_stride(input, 2, &mut even);
    dft4_stride(&input[1..], 2, &mut odd);
    odd[1] = c_rotate(odd[1].re, odd[1].im, &EIGHTH_TURN, 31);
    odd[2] = c_times_minus_i(odd[2]);
    odd[3] = c_rotate(odd[3].re, odd[3].im, &THREE_EIGHTHS_TURN, 31);
    for k in 0..4 {
        out[k] = c_add(even[k], odd[k]);
        out[k + 4] = c_sub(even[k], odd[k]);
    }
}

fn dft(size: usize, input: &[Complex], out: &mut [Complex]) {
    match size {
        3 => {
            let (a, b, c) = dft3(input[0], input[1], input[2]);
            out[0] = a;
            out[1] = b;
            out[2] = c;
        }
        4 => {
            let mut tmp = [Complex { re: 0, im: 0 }; 4];
            dft4_stride(input, 1, &mut tmp);
            out[..4].copy_from_slice(&tmp);
        }
        8 => {
            let mut tmp = [Complex { re: 0, im: 0 }; 8];
            let arr: &[Complex; 8] = input[..8].try_into().unwrap();
            dft8(arr, &mut tmp);
            out[..8].copy_from_slice(&tmp);
        }
        _ => {
            let mut tmp = [Complex { re: 0, im: 0 }; 9];
            let arr: &[Complex; 9] = input[..9].try_into().unwrap();
            dft9(arr, &mut tmp);
            out[..9].copy_from_slice(&tmp);
        }
    }
}

/// DCT-IV of size n through a DFT of n/2 between two twiddles
/// (kernels_lanes.h `dct4`).
fn dct4<const N: usize>(
    input: &[i32],
    stride: usize,
    n: usize,
    twiddle: &[[i32; 2]; N],
    pre_shift: u32,
    post_shift: u32,
    out: &mut [i32],
) {
    let mut folded = [Complex { re: 0, im: 0 }; 9];
    let mut spectrum = [Complex { re: 0, im: 0 }; 9];
    debug_assert!(n / 2 <= 9);
    for j in 0..n / 2 {
        folded[j] = c_rotate(
            input[stride * 2 * j],
            input[stride * (n - 1 - 2 * j)],
            &twiddle[j],
            pre_shift,
        );
    }
    dft(n / 2, &folded, &mut spectrum);
    for k in 0..n / 2 {
        let z = spectrum[k];
        out[2 * k] = round_shift(
            z.re as i64 * twiddle[k][0] as i64 + z.im as i64 * twiddle[k][1] as i64,
            post_shift,
        );
        out[n - 1 - 2 * k] = round_shift(
            z.re as i64 * twiddle[k][1] as i64 - z.im as i64 * twiddle[k][0] as i64,
            post_shift,
        );
    }
}

/// out[k] = sum_m in[stride*m] * table[k][m] / 2**32, rounded once
/// (kernels_lanes.h `cosine_product`).
fn cosine_product(input: &[i32], stride: usize, n: usize, table: &[&[i32]], out: &mut [i32]) {
    for k in 0..n {
        let mut sum = input[0] as i64 * table[k][0] as i64;
        for m in 1..n {
            sum = sum.wrapping_add(input[stride * m] as i64 * table[k][m] as i64);
        }
        out[k] = round_shift(sum, 32);
    }
}

fn dct3_merge(even: &[i32], odd: &[i32], n: usize, out: &mut [i32]) {
    for i in 0..n {
        out[i] = even[i].wrapping_add(odd[i]);
        out[2 * n - 1 - i] = even[i].wrapping_sub(odd[i]);
    }
}

/// DCT-III of size 32 split into smaller DCTs (kernels_lanes.h
/// `filter_dct3_32`).
fn filter_dct3_32(a: &[i32; 32], s: &mut [i32; 32]) {
    let t3: [&[i32]; 2] = [&SHINE_DCT3_2[0], &SHINE_DCT3_2[1]];
    let t4_2: [&[i32]; 2] = [&SHINE_DCT4_2[0], &SHINE_DCT4_2[1]];
    let t4_4: [&[i32]; 4] = [
        &SHINE_DCT4_4[0],
        &SHINE_DCT4_4[1],
        &SHINE_DCT4_4[2],
        &SHINE_DCT4_4[3],
    ];
    let mut even2 = [0i32; 2];
    let mut odd2 = [0i32; 2];
    let mut even4 = [0i32; 4];
    let mut odd4 = [0i32; 4];
    let mut even8 = [0i32; 8];
    let mut odd8 = [0i32; 8];
    let mut even16 = [0i32; 16];
    let mut odd16 = [0i32; 16];

    cosine_product(a, 16, 2, &t3, &mut even2);
    cosine_product(&a[8..], 16, 2, &t4_2, &mut odd2);
    dct3_merge(&even2, &odd2, 2, &mut even4);
    cosine_product(&a[4..], 8, 4, &t4_4, &mut odd4);
    dct3_merge(&even4, &odd4, 4, &mut even8);
    dct4(&a[2..], 4, 8, &SHINE_DCT4_TWIDDLE_8, 31, 32, &mut odd8);
    dct3_merge(&even8, &odd8, 8, &mut even16);
    dct4(&a[1..], 2, 16, &SHINE_DCT4_TWIDDLE_16, 31, 32, &mut odd16);
    dct3_merge(&even16, &odd16, 16, s);
}

/// The analysis filter over a granule: `x` holds its 576 samples then
/// the 480 before them, newest first, in Q31; `s` gets the 32 subband
/// samples of each of the 18 steps (kernels.c `filter_plain`).
pub fn filter_plain(x: &[i32], s: &mut [[i32; 32]; 18]) {
    debug_assert!(x.len() >= 1056);
    for step in 0..18 {
        let mut y = [0i64; 64];
        let mut a = [0i32; 32];
        filter_window(&x[32 * (17 - step)..], &mut y);
        filter_fold(&y, &mut a);
        filter_dct3_32(&a, &mut s[step]);
    }
}

/// The windowed MDCT input of size n folded to the DCT-IV input of
/// size n/2, halved (kernels_lanes.h `mdct_fold`).
fn mdct_fold(input: &[i32], window: &[i32], n: usize, u: &mut [i32]) {
    let quarter = n / 4;
    let mirror = 3 * n / 4 - 1;
    for k in 0..quarter {
        u[k] = round_shift(
            (input[mirror - k] as i64 * window[mirror - k] as i64)
                .wrapping_neg()
                .wrapping_sub(input[mirror + 1 + k] as i64 * window[mirror + 1 + k] as i64),
            32,
        );
    }
    for k in quarter..n / 2 {
        u[k] = round_shift(
            (input[k - quarter] as i64 * window[k - quarter] as i64)
                .wrapping_sub(input[mirror - k] as i64 * window[mirror - k] as i64),
            32,
        );
    }
}

/// The long MDCT of each subband of a granule under `window`, from its
/// 18 previous and 18 current samples, and the three short ones, 6
/// lines per subband and window, when `short_out` is given
/// (kernels.c `mdct_plain` via `mdct_bands` at LANES=1). Outputs are
/// scaled by 1/4 (MDCT headroom).
pub fn mdct_plain(
    previous: &[[i32; 32]; 18],
    current: &[[i32; 32]; 18],
    window: &[i32; 36],
    long_out: &mut [i32],
    short_out: Option<&mut [[i32; 192]; 3]>,
) {
    let mut short_out = short_out;
    for band in 0..32 {
        let mut input = [0i32; 36];
        for k in 0..18 {
            input[k] = previous[k][band];
            input[k + 18] = current[k][band];
        }
        let mut u = [0i32; 18];
        let mut lines = [0i32; 18];
        mdct_fold(&input, window, 36, &mut u);
        dct4(&u, 1, 18, &SHINE_DCT4_TWIDDLE_18, 33, 31, &mut lines);
        long_out[band * 18..band * 18 + 18].copy_from_slice(&lines);
        let Some(short) = short_out.as_deref_mut() else {
            continue;
        };
        for w in 0..3 {
            let mut u6 = [0i32; 18];
            let mut l6 = [0i32; 6];
            mdct_fold(&input[6 + 6 * w..], &SHINE_MDCT_WINDOW_SHORT, 12, &mut u6);
            dct4(&u6, 1, 6, &SHINE_DCT4_TWIDDLE_6, 31, 33, &mut l6);
            short[w][6 * band..6 * band + 6].copy_from_slice(&l6);
        }
    }
}

/// Largest of n quantised values and how many are not 0
/// (kernels_body.h `ix_max_nonzero`).
pub fn ix_max_nonzero(ix: &[i32], nonzero: &mut i32) -> u32 {
    let mut max = 0u32;
    let mut count = 0i32;
    for &v in ix {
        max = (v as u32).max(max);
        count += (v != 0) as i32;
    }
    *nonzero = count;
    max
}

/// The attack filter of the 576 samples starting 9 into `input`
/// (which reads 9 samples on either side), into `h`, and the largest
/// magnitude of h in each run of 64 (kernels_body.h `attack_peaks`).
/// `input` starts 9 samples before the window, as the C pointer does.
pub fn attack_peaks(input: &[i16], taps: &[i32; 5], h: &mut [i64; 576], peaks: &mut [i64; 9]) {
    debug_assert!(input.len() >= 594);
    for i in 0..576 {
        let (mut high, mut low) = (0i32, 0i32);
        for j in 0..5 {
            // C: in[i - 9 + 2j] + in[i + 9 - 2j] with in at window-9.
            let pair = input[i + 2 * j] as i32 + input[i + 18 - 2 * j] as i32;
            high += taps[j] / 256 * pair;
            low += taps[j] % 256 * pair;
        }
        h[i] = input[i + 9] as i64 * 65536 + high as i64 * 256 + low as i64;
    }
    for (run, peak) in peaks.iter_mut().enumerate() {
        let mut p = 0i64;
        for &v in &h[64 * run..64 * run + 64] {
            let magnitude = v.abs();
            if magnitude > p {
                p = magnitude;
            }
        }
        *peak = p;
    }
}

/// Squares of magnitudes at scale 2^-shift replacing those in
/// `energy`, sums into `energy_t` (kernels_body.h `line_energies`).
pub fn line_energies(
    magnitude: &[u32],
    shift: u32,
    shift_t: u32,
    rescale: u32,
    energy: &mut [u64],
    energy_t: &mut [u64],
) {
    for (k, &m) in magnitude.iter().enumerate() {
        let square = m as u64 * m as u64;
        energy_t[k] = (square >> shift_t) + (energy[k] >> rescale);
        energy[k] = square >> shift;
    }
}

/// The portable scalar kernel set (C `shine_kernels_plain`).
pub const KERNELS_PLAIN: i32 = 0;
/// The AVX2 kernel set (C `shine_kernels_avx2`), where available.
pub const KERNELS_AVX2: i32 = 1;
/// The fearless_simd set: MDCT and attack peaks on
/// fearless_simd, the rest on the AVX2 set.
pub const KERNELS_FEARLESS: i32 = 2;

/// Whether the running processor supports the AVX2 kernel set.
pub fn kernels_avx2_supported() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        std::arch::is_x86_feature_detected!("avx2")
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

/// Choose the kernel set for an encoder (C `shine_kernels_select`):
/// `requested` (`"avx2"` / `"plain"` / `"fearless"`), else the
/// `SHINE_KERNELS` environment variable, else the most preferred set
/// the processor supports (AVX2 where present, then plain). Returns
/// None when a forced set is unknown or unavailable, failing the
/// initialisation like the C.
pub fn shine_kernels_select(requested: Option<&str>) -> Option<i32> {
    let forced = requested
        .map(str::to_string)
        .or_else(|| std::env::var("SHINE_KERNELS").ok())
        .filter(|name| !name.is_empty());
    match forced.as_deref() {
        Some("plain") => Some(KERNELS_PLAIN),
        Some("fearless") => {
            if kernels_avx2_supported() {
                Some(KERNELS_FEARLESS)
            } else {
                None
            }
        }
        Some("avx2") => {
            if kernels_avx2_supported() {
                Some(KERNELS_AVX2)
            } else {
                None
            }
        }
        Some(_) => None,
        None => {
            if kernels_avx2_supported() {
                Some(KERNELS_AVX2)
            } else {
                Some(KERNELS_PLAIN)
            }
        }
    }
}

/// The name of a kernel set (C `shine_kernels_name`).
pub fn shine_kernels_name(set: i32) -> &'static str {
    match set {
        KERNELS_AVX2 => "avx2",
        KERNELS_FEARLESS => "fearless",
        _ => "plain",
    }
}

/// Analysis filter over a granule, on the selected kernel set.
pub fn filter_dispatch(set: i32, x: &[i32], s: &mut [[i32; 32]; 18]) {
    #[cfg(target_arch = "x86_64")]
    if set == KERNELS_AVX2 || set == KERNELS_FEARLESS {
        crate::kernels_avx2::filter_avx2(x, s);
        return;
    }
    filter_plain(x, s)
}

/// Long/short MDCT of a granule, on the selected kernel set.
pub fn mdct_dispatch(
    set: i32,
    previous: &[[i32; 32]; 18],
    current: &[[i32; 32]; 18],
    window: &[i32; 36],
    long_out: &mut [i32],
    short_out: Option<&mut [[i32; 192]; 3]>,
) {
    #[cfg(target_arch = "x86_64")]
    if set == KERNELS_FEARLESS {
        crate::kernels_fearless::mdct_fearless(previous, current, window, long_out, short_out);
        return;
    }
    #[cfg(target_arch = "x86_64")]
    if set == KERNELS_AVX2 {
        crate::kernels_avx2::mdct_avx2(previous, current, window, long_out, short_out);
        return;
    }
    mdct_plain(previous, current, window, long_out, short_out)
}

/// Largest quantised value and count of non-zero values, on the
/// selected kernel set.
pub fn ix_max_nonzero_dispatch(set: i32, ix: &[i32], nonzero: &mut i32) -> u32 {
    #[cfg(target_arch = "x86_64")]
    if set == KERNELS_AVX2 || set == KERNELS_FEARLESS {
        return crate::kernels_avx2::ix_max_nonzero_avx2(ix, nonzero);
    }
    ix_max_nonzero(ix, nonzero)
}

/// Attack filter peaks, on the selected kernel set. `input` starts
/// 9 samples before the window, as in `attack_peaks`.
pub fn attack_peaks_dispatch(
    set: i32,
    input: &[i16],
    taps: &[i32; 5],
    h: &mut [i64; 576],
    peaks: &mut [i64; 9],
) {
    #[cfg(target_arch = "x86_64")]
    if set == KERNELS_FEARLESS {
        crate::kernels_fearless::attack_peaks_fearless(input, taps, h, peaks);
        return;
    }
    #[cfg(target_arch = "x86_64")]
    if set == KERNELS_AVX2 {
        crate::kernels_avx2::attack_peaks_avx2(input, taps, h, peaks);
        return;
    }
    attack_peaks(input, taps, h, peaks)
}

/// Line energies, on the selected kernel set.
pub fn line_energies_dispatch(
    set: i32,
    magnitude: &[u32],
    shift: u32,
    shift_t: u32,
    rescale: u32,
    energy: &mut [u64],
    energy_t: &mut [u64],
) {
    #[cfg(target_arch = "x86_64")]
    if set == KERNELS_AVX2 || set == KERNELS_FEARLESS {
        crate::kernels_avx2::line_energies_avx2(
            magnitude, shift, shift_t, rescale, energy, energy_t,
        );
        return;
    }
    line_energies(magnitude, shift, shift_t, rescale, energy, energy_t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn select_honours_requested_names() {
        assert_eq!(shine_kernels_select(Some("plain")), Some(KERNELS_PLAIN));
        assert_eq!(shine_kernels_select(Some("bogus")), None);
        assert_eq!(
            shine_kernels_select(Some("avx2")),
            kernels_avx2_supported().then_some(KERNELS_AVX2)
        );
        assert_eq!(
            shine_kernels_select(Some("fearless")),
            kernels_avx2_supported().then_some(KERNELS_FEARLESS)
        );
    }

    #[test]
    fn select_empty_name_falls_back() {
        // An empty forced name behaves like no request at all
        // (environment variable, else the processor default).
        assert_eq!(shine_kernels_select(Some("")), shine_kernels_select(None));
    }
}
