//! Low-Level Encoder API Tests
//!
//! This test suite validates the low-level Shine 4.0 API functions
//! that directly mirror the C implementation (`ShineEncoder40`
//! handle with method-based encoding).

use shine_rs::encoder40::{SHINE_MONO, SHINE_STEREO};
use shine_rs::{shine_initialise, shine_set_config_mpeg_defaults, ShineConfig};

/// A valid stereo 44.1kHz/128kbps config (wave fields are set by
/// the caller in C, so they are not part of the mpeg defaults).
fn default_config() -> ShineConfig {
    let mut config = ShineConfig::default();
    shine_set_config_mpeg_defaults(&mut config.mpeg);
    config.wave.samplerate = 44100;
    config.wave.channels = 2;
    config
}

#[test]
fn test_config_initialization() {
    let mut config = ShineConfig::default();

    // Test default MPEG configuration
    shine_set_config_mpeg_defaults(&mut config.mpeg);

    // Verify default values
    assert_eq!(config.mpeg.bitrate, 128);
    assert_eq!(config.mpeg.quality, 1);

    config.wave.samplerate = 44100;
    config.wave.channels = 2;
    assert_eq!(config.wave.samplerate, 44100);
    assert_eq!(config.wave.channels, 2);
    assert!(shine_initialise(&config).is_some());

    println!("✅ Config initialization successful");
}

#[test]
fn test_encoder_lifecycle() {
    let config = default_config();

    // Initialize encoder
    let mut encoder = match shine_initialise(&config) {
        Some(enc) => {
            println!("✅ Encoder initialization successful");
            enc
        }
        None => panic!("❌ Encoder initialization failed"),
    };

    // Test encoding with dummy data
    let samples_per_frame = 1152;
    let dummy_data = vec![0i16; samples_per_frame * 2]; // stereo

    let (frame_data, written) = encoder.shine_encode_buffer_interleaved(&dummy_data);
    assert!(written >= 0, "❌ Encoding failed: {}", written);
    println!("✅ Encoding successful: {} bytes written", written);

    if written > 0 {
        // Basic validation of output
        assert!(frame_data.len() >= written as usize);
        println!("✅ Frame data validation passed");
    }

    // Test flush
    let (_flush_data, flush_written) = encoder.shine_flush();
    println!("✅ Flush successful: {} bytes written", flush_written);

    // Close encoder
    encoder.shine_close();
    println!("✅ Encoder closed successfully");
}

#[test]
fn test_different_configurations() {
    let test_configs = [
        (44100, 2, 128), // 44.1kHz stereo 128kbps
        (44100, 1, 128), // 44.1kHz mono 128kbps
        (48000, 2, 192), // 48kHz stereo 192kbps
    ];

    for (sample_rate, channels, bitrate) in &test_configs {
        let mut config = ShineConfig::default();
        shine_set_config_mpeg_defaults(&mut config.mpeg);

        config.wave.samplerate = *sample_rate;
        config.wave.channels = *channels;
        config.mpeg.bitrate = *bitrate;
        config.mpeg.mode = if *channels == 1 {
            SHINE_MONO
        } else {
            SHINE_STEREO
        };

        match shine_initialise(&config) {
            Some(mut encoder) => {
                println!(
                    "✅ Config {}Hz {}ch {}kbps: initialization successful",
                    sample_rate, channels, bitrate
                );

                // Test one frame
                let samples_per_frame = 1152;
                let dummy_data = vec![0i16; samples_per_frame * (*channels as usize)];

                let (_, written) = encoder.shine_encode_buffer_interleaved(&dummy_data);
                assert!(
                    written >= 0,
                    "❌ Config {}Hz {}ch {}kbps: encoding failed: {}",
                    sample_rate,
                    channels,
                    bitrate,
                    written
                );
                println!(
                    "✅ Config {}Hz {}ch {}kbps: encoding successful ({} bytes)",
                    sample_rate, channels, bitrate, written
                );

                encoder.shine_close();
            }
            None => panic!(
                "❌ Config {}Hz {}ch {}kbps: initialization failed",
                sample_rate, channels, bitrate
            ),
        }
    }
}

#[test]
fn test_error_conditions() {
    // Test invalid configuration
    let mut config = ShineConfig::default();
    config.wave.samplerate = 0; // Invalid sample rate
    config.wave.channels = 0; // Invalid channel count

    match shine_initialise(&config) {
        Some(_) => panic!("❌ Should have failed with invalid configuration"),
        None => println!("✅ Correctly rejected invalid configuration"),
    }

    // Test with valid config
    let config = default_config();

    if let Some(encoder) = shine_initialise(&config) {
        println!("✅ Valid configuration accepted");
        encoder.shine_close();
    }
}

#[test]
fn test_multiple_frames() {
    let config = default_config();

    let mut encoder = shine_initialise(&config).expect("Failed to initialize encoder");

    let samples_per_frame = 1152;
    let frame_count = 5;
    let mut total_output = 0;

    for frame_num in 0..frame_count {
        // Generate different data for each frame
        let dummy_data: Vec<i16> = (0..samples_per_frame * 2)
            .map(|i| ((i + frame_num * 1000) % 32767) as i16)
            .collect();

        let (_, written) = encoder.shine_encode_buffer_interleaved(&dummy_data);
        assert!(
            written >= 0,
            "❌ Frame {} encoding failed: {}",
            frame_num,
            written
        );
        total_output += written;
        println!("✅ Frame {}: {} bytes", frame_num, written);
    }

    // Flush remaining data
    let (_, flush_written) = encoder.shine_flush();
    total_output += flush_written;

    println!(
        "✅ Multiple frames test: {} total bytes output",
        total_output
    );

    encoder.shine_close();
}

#[cfg(test)]
mod property_tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 10,
            verbose: 0,
            max_shrink_iters: 0,
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn test_encoder_with_random_data(
            sample_rate in prop::sample::select(&[44100u32, 48000]),
            channels in 1u32..=2,
            bitrate in prop::sample::select(&[128u32, 192, 256])
        ) {
            let mut config = ShineConfig::default();
            shine_set_config_mpeg_defaults(&mut config.mpeg);

            config.wave.samplerate = sample_rate as i32;
            config.wave.channels = channels as i32;
            config.mpeg.bitrate = bitrate as i32;
            config.mpeg.mode = if channels == 1 { SHINE_MONO } else { SHINE_STEREO };

            if let Some(mut encoder) = shine_initialise(&config) {
                let samples_per_frame = 1152;
                let dummy_data = vec![0i16; samples_per_frame * (channels as usize)];

                // Should not panic or crash
                let (_, written) =
                    encoder.shine_encode_buffer_interleaved(&dummy_data);

                prop_assert!(written >= 0, "Encoder should succeed on valid config");

                encoder.shine_close();
            }
        }
    }
}
