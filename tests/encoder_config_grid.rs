//! Configuration-grid robustness: every encodable
//! rate/bitrate/channel/quality combination must encode
//! deterministic output without panicking.
//!
//! Invalid combinations (rate/bitrate pairs the format does
//! not allow) are skipped via clean initialisation errors;
//! the test asserts the grid actually covered most combos so
//! a validation regression cannot silently shrink it.

use shine_rs::mp3_encoder::{Mp3Encoder, Mp3EncoderConfig};

fn make_config(rate: u32, bitrate: u32, channels: u8, quality: i32) -> Mp3EncoderConfig {
    Mp3EncoderConfig::new()
        .sample_rate(rate)
        .channels(channels)
        .bitrate(bitrate)
        .quality(quality)
}

fn encode_all(config: Mp3EncoderConfig, pcm: &[i16]) -> Option<Vec<u8>> {
    let mut enc = Mp3Encoder::new(config).ok()?;
    let mut out = Vec::new();
    for frame in enc.encode_interleaved(pcm).ok()? {
        out.extend_from_slice(&frame);
    }
    out.extend_from_slice(&enc.finish().ok()?);
    Some(out)
}

#[test]
fn config_grid_encodes_deterministically() {
    let rates = [
        8000u32, 11025, 12000, 16000, 22050, 24000, 32000, 44100, 48000,
    ];
    let bitrates = [8u32, 32, 64, 128, 320];
    let mut tested = 0usize;

    for &rate in &rates {
        // ~0.1 s of deterministic pseudo-audio per channel.
        let frames = (rate as usize / 10).max(1152);
        for &bitrate in &bitrates {
            for channels in [1u8, 2] {
                for quality in [0, 1] {
                    let pcm: Vec<i16> = (0..frames * channels as usize)
                        .map(|i| ((i * 37) % 20000) as i16 - 10000)
                        .collect();
                    let Some(first) =
                        encode_all(make_config(rate, bitrate, channels, quality), &pcm)
                    else {
                        continue; // invalid combination, cleanly rejected
                    };
                    assert!(
                        !first.is_empty(),
                        "empty output for rate={rate} bitrate={bitrate} \
                         channels={channels} quality={quality}"
                    );
                    let second = encode_all(make_config(rate, bitrate, channels, quality), &pcm)
                        .expect("second encode must also succeed");
                    assert_eq!(
                        first, second,
                        "non-deterministic output for rate={rate} bitrate={bitrate} \
                         channels={channels} quality={quality}"
                    );
                    tested += 1;
                }
            }
        }
    }

    // 66 of the 180 grid combinations are encodable; the guard
    // is against silent shrinkage, not an exact count.
    assert!(tested > 60, "grid covered only {tested} combinations");
}
