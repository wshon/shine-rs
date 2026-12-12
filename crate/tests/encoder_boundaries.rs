// Regressions for MP3 quantization and frame completeness.
use shine_rs::{
    quantization,
    types::{L3Loop, ShineGlobalConfig, GRANULE_SIZE},
};

#[test]
fn minimum_mdct_coefficient_can_be_quantized() {
    let mut config = ShineGlobalConfig::default();
    quantization::shine_loop_initialise(&mut config);
    let mut spectrum = [0; GRANULE_SIZE];
    spectrum[0] = i32::MIN;
    let l3loop: &mut L3Loop = &mut config.l3loop;
    for (i, value) in spectrum.iter().enumerate() {
        l3loop.xrabs[i] = quantization::labs(*value);
    }
    l3loop.xrmax = *l3loop.xrabs.iter().max().unwrap();
    let mut quantized = [0; GRANULE_SIZE];
    let max = quantization::quantize_with_l3loop(&mut quantized, -60, l3loop);
    assert!(max > 0);
    assert!(quantized.iter().all(|value| *value >= 0));
}

#[test]
fn ancillary_padding_preserves_frame_boundaries() {
    assert_complete_frames(8_000);
}

#[test]
fn finish_writes_partial_output_word() {
    assert_complete_frames(22_050);
    assert_complete_frames(44_100);
}

#[test]
fn supported_sample_rates_produce_complete_frames() {
    for rate in [
        8_000, 11_025, 12_000, 16_000, 22_050, 24_000, 32_000, 44_100, 48_000,
    ] {
        assert_complete_frames(rate);
    }
}

fn assert_complete_frames(sample_rate: usize) {
    let samples: Vec<i16> = (0..sample_rate)
        .map(|i| {
            ((std::f32::consts::TAU * 440.0 * i as f32 / sample_rate as f32).sin()
                * i16::MAX as f32) as i16
        })
        .collect();
    let config = shine_rs::Mp3EncoderConfig::new()
        .sample_rate(sample_rate as u32)
        .bitrate(64)
        .channels(1)
        .stereo_mode(shine_rs::StereoMode::Mono);
    let encoded = shine_rs::encode_pcm_to_mp3(config, &samples).unwrap();
    let samples_per_frame = if sample_rate >= 32_000 { 1152 } else { 576 };
    let frame_bytes = samples_per_frame * 64_000 / (8 * sample_rate);
    let mut offset = 0;
    let mut frames = 0;
    while offset < encoded.len() {
        assert!(offset + 4 <= encoded.len(), "truncated frame at {offset}");
        assert_eq!(encoded[offset], 0xff, "frame sync at {offset}");
        assert_eq!(encoded[offset + 1] & 0xe0, 0xe0);
        let padding = (encoded[offset + 2] >> 1) & 1;
        offset += frame_bytes + padding as usize;
        frames += 1;
    }
    assert_eq!(offset, encoded.len(), "incomplete MP3 frame");
    // The 4.0 psychoacoustic lookahead drains extra silent
    // frames on flush, so the frame count is a lower bound
    // (input frames) rather than an exact value.
    let expected = samples.len().div_ceil(samples_per_frame);
    assert!(frames >= expected, "{frames} frames < {expected} needed");
}

#[test]
fn full_scale_extremes_encode_without_panic() {
    let config = shine_rs::Mp3EncoderConfig::new()
        .sample_rate(44100)
        .channels(2)
        .bitrate(128);
    let mut enc = shine_rs::Mp3Encoder::new(config).expect("valid config");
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
    assert!(emitted + tail.len() > 0);
}

#[test]
fn empty_and_invalid_inputs_are_errors_not_panics() {
    let config = shine_rs::Mp3EncoderConfig::new()
        .sample_rate(44100)
        .channels(2)
        .bitrate(128);
    let mut enc = shine_rs::Mp3Encoder::new(config).expect("valid config");
    // Empty input is a deliberate error, not a panic or a no-op.
    assert!(enc.encode_interleaved(&[]).is_err());
    assert!(shine_rs::Mp3EncoderConfig::new()
        .sample_rate(0)
        .validate()
        .is_err());
    assert!(
        shine_rs::Mp3Encoder::new(shine_rs::Mp3EncoderConfig::new().sample_rate(12345)).is_err()
    );
}

#[test]
fn double_flush_is_harmless() {
    let mut config = shine_rs::ShineConfig::default();
    shine_rs::shine_set_config_mpeg_defaults(&mut config.mpeg);
    config.wave.samplerate = 44100;
    config.wave.channels = 2;
    let mut enc = shine_rs::shine_initialise(&config).expect("initialise");
    let pcm = vec![999i16; 1152 * 2];
    let _ = enc.shine_encode_buffer_interleaved(&pcm);
    let (_first, n1) = enc.shine_flush();
    let (second, n2) = enc.shine_flush();
    assert!(n1 >= 0 && n2 >= 0);
    assert!(second.is_empty() || n2 == 0);
    enc.shine_close();
}
