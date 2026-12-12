//! Every kernel set must produce byte-identical output.
//!
//! The plain, hand-written AVX2 and fearless_simd sets are
//! alternative implementations of the same integer arithmetic;
//! this pins their outputs together so a divergence in any set
//! is caught in CI, not by users listening to broken audio.

use shine_rs::kernels::kernels_avx2_supported;
use shine_rs::mp3_encoder::{Mp3Encoder, Mp3EncoderConfig};

fn test_pcm() -> Vec<i16> {
    // 0.25 s stereo: two detuned sines, fully deterministic.
    let frames = 11025;
    let mut pcm = Vec::with_capacity(frames * 2);
    for i in 0..frames {
        let t = i as f32 / 44100.0;
        let l = (t * 440.0 * std::f32::consts::TAU).sin() * 12000.0;
        let r = (t * 554.0 * std::f32::consts::TAU).sin() * 9000.0;
        pcm.push(l as i16);
        pcm.push(r as i16);
    }
    pcm
}

fn encode_with(kernels: &str, quality: i32, pcm: &[i16]) -> Vec<u8> {
    let config = Mp3EncoderConfig::new()
        .sample_rate(44100)
        .channels(2)
        .bitrate(128)
        .quality(quality)
        .kernels(kernels);
    let mut enc = Mp3Encoder::new(config)
        .unwrap_or_else(|e| panic!("kernels={kernels} quality={quality}: {e}"));
    let mut out = Vec::new();
    for frame in enc.encode_interleaved(pcm).expect("encode") {
        out.extend_from_slice(&frame);
    }
    out.extend_from_slice(&enc.finish().expect("finish"));
    out
}

#[test]
fn kernel_sets_produce_identical_output() {
    if !kernels_avx2_supported() {
        eprintln!("AVX2 unavailable on this machine; kernel-set equality is trivial");
        return;
    }
    let pcm = test_pcm();
    for quality in [1, 0] {
        let plain = encode_with("plain", quality, &pcm);
        assert!(!plain.is_empty());
        for kernels in ["avx2", "fearless"] {
            let other = encode_with(kernels, quality, &pcm);
            assert_eq!(
                other, plain,
                "kernels={kernels} quality={quality} diverged from plain"
            );
        }
    }
}

#[test]
fn unknown_kernel_set_is_rejected() {
    let config = Mp3EncoderConfig::new().kernels("bogus");
    assert!(Mp3Encoder::new(config).is_err());
}
