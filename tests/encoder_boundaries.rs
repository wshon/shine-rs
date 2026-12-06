//! Boundary-input robustness tests.
//!
//! Extreme samples (full scale, `i16::MIN`), empty/tiny inputs
//! and invalid configurations must never panic. In debug builds
//! overflow-checks are on, so arithmetic slips surface here.

use shine_rs::mp3_encoder::{Mp3Encoder, Mp3EncoderConfig};
use shine_rs::{shine_initialise, shine_set_config_mpeg_defaults, ShineConfig};

fn stereo_config() -> ShineConfig {
    let mut config = ShineConfig::default();
    shine_set_config_mpeg_defaults(&mut config.mpeg);
    config.wave.samplerate = 44100;
    config.wave.channels = 2;
    config
}

fn high_level() -> Mp3Encoder {
    Mp3Encoder::new(
        Mp3EncoderConfig::new()
            .sample_rate(44100)
            .channels(2)
            .bitrate(128),
    )
    .expect("valid config must initialise")
}

#[test]
fn full_scale_dc_and_alternating() {
    // Full-scale positive, negative and alternating extremes in
    // both channels must encode without panicking (the historic
    // `i32::MIN` abs-overflow class of bugs lives here).
    let mut enc = high_level();
    let mut emitted = 0usize;
    for &(a, b) in &[
        (i16::MAX, i16::MAX),
        (i16::MIN, i16::MIN),
        (i16::MAX, i16::MIN),
        (i16::MIN, i16::MAX),
    ] {
        let pcm: Vec<i16> = std::iter::repeat_n([a, b], 1152).flatten().collect();
        let frames = enc
            .encode_interleaved(&pcm)
            .expect("full-scale input must encode");
        emitted += frames.iter().map(Vec::len).sum::<usize>();
    }
    let tail = enc.finish().expect("finish");
    // The psy lookahead delays output by a frame, so per-call
    // frame counts may be zero; the total must not be.
    assert!(emitted + tail.len() > 0);
}

#[test]
fn low_level_full_scale_square() {
    let mut enc = shine_initialise(&stereo_config()).expect("initialise");
    let pcm: Vec<i16> = (0..1152 * 4)
        .map(|i| if i % 2 == 0 { i16::MIN } else { i16::MAX })
        .collect();
    for chunk in pcm.chunks(1152 * 2) {
        let (_bytes, n) = enc.shine_encode_buffer_interleaved(chunk);
        assert!(n >= 0);
    }
    let (_bytes, _n) = enc.shine_flush();
    enc.shine_close();
}

#[test]
fn empty_and_tiny_inputs() {
    let mut enc = high_level();
    // Empty input is a deliberate error, not a panic or a no-op.
    assert!(enc.encode_interleaved(&[]).is_err());
    for len in [1usize, 3, 100] {
        // Odd sample counts exercise partial-frame buffering.
        let pcm = vec![1234i16; len * 2];
        enc.encode_interleaved(&pcm).expect("tiny input");
    }
    let tail = enc.finish().expect("finish after tiny inputs");
    assert!(!tail.is_empty(), "flush must emit the buffered tail");
}

#[test]
fn double_flush_is_harmless() {
    let mut enc = shine_initialise(&stereo_config()).expect("initialise");
    let pcm = vec![999i16; 1152 * 2];
    let _ = enc.shine_encode_buffer_interleaved(&pcm);
    let (_first, n1) = enc.shine_flush();
    let (second, n2) = enc.shine_flush();
    assert!(n1 >= 0 && n2 >= 0);
    assert!(second.is_empty() || n2 == 0);
    enc.shine_close();
}

#[test]
fn invalid_configs_are_rejected() {
    // High level: zero/unsupported rates and bitrates fail
    // cleanly instead of panicking or silently mis-encoding.
    assert!(Mp3EncoderConfig::new().sample_rate(0).validate().is_err());
    assert!(Mp3Encoder::new(Mp3EncoderConfig::new().sample_rate(12345)).is_err());
    assert!(Mp3Encoder::new(Mp3EncoderConfig::new().bitrate(0)).is_err());

    // Low level: the C-style initialiser returns None.
    let mut config = stereo_config();
    config.wave.samplerate = 0;
    assert!(shine_initialise(&config).is_none());

    let mut config = stereo_config();
    config.mpeg.bitrate = 999;
    assert!(shine_initialise(&config).is_none());
}
