//! Input-rate resampling (`shine_initialise_at`) tests.
//!
//! Down-conversion must be deterministic, must reject
//! upsampling/invalid rates instead of panicking, and must
//! flush cleanly on tiny inputs. The pinned SHA-256 values
//! were produced by this encoder after byte-for-byte
//! verification against the Shine 4.0 C reference (the
//! oracle matrix), so a drift here means output changed.

use sha2::{Digest, Sha256};
use shine_rs::{shine_initialise_at, shine_set_config_mpeg_defaults, ShineConfig};

fn sine_pcm(rate: i32, frames: usize) -> Vec<i16> {
    let mut v = Vec::with_capacity(frames * 2);
    for i in 0..frames {
        let t = i as f32 / rate as f32;
        let l = (t * 440.0 * std::f32::consts::TAU).sin() * 10000.0;
        let r = (t * 330.0 * std::f32::consts::TAU).sin() * 8000.0;
        v.push(l as i16);
        v.push(r as i16);
    }
    v
}

fn encode_resampled(input_rate: i32, output_rate: i32, pcm: &[i16]) -> Vec<u8> {
    let mut config = ShineConfig::default();
    shine_set_config_mpeg_defaults(&mut config.mpeg);
    config.wave.samplerate = input_rate;
    config.wave.channels = 2;
    let mut enc = shine_initialise_at(&config, output_rate)
        .expect("valid resample configuration must initialise");
    let mut out = Vec::new();
    // The low-level entry encodes exactly one input pass per
    // call (the C contract), so pad the tail pass with silence
    // instead of feeding a partial chunk.
    let mut padded = pcm.to_vec();
    let pass = 1152 * 2;
    padded.resize(pcm.len().div_ceil(pass) * pass, 0);
    for chunk in padded.chunks(pass) {
        let (bytes, _n) = enc.shine_encode_buffer_interleaved(chunk);
        out.extend_from_slice(bytes);
    }
    let (bytes, _n) = enc.shine_flush();
    out.extend_from_slice(bytes);
    enc.shine_close();
    out
}

fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    format!("{:x}", h.finalize())
}

#[test]
fn resample_48k_to_44100_matches_reference() {
    let pcm = sine_pcm(48000, 24000);
    let a = encode_resampled(48000, 44100, &pcm);
    let b = encode_resampled(48000, 44100, &pcm);
    assert_eq!(a, b, "resampled output must be deterministic");
    assert!(a.len() > 1000, "unexpectedly small output: {}", a.len());
    assert_eq!(
        sha256_hex(&a),
        "846484046aa52f367535f619f115404b44375363e7a726106776e1ff606acf0b",
        "48000->44100 output drifted from the C-verified reference"
    );
}

#[test]
fn resample_48k_to_32000_matches_reference() {
    let pcm = sine_pcm(48000, 24000);
    let a = encode_resampled(48000, 32000, &pcm);
    assert!(a.len() > 1000, "unexpectedly small output: {}", a.len());
    assert_eq!(
        sha256_hex(&a),
        "3316e0bba5bb47e8ccd063565fd983323f53329ae710f8a5ebceae06cca51801",
        "48000->32000 output drifted from the C-verified reference"
    );
}

#[test]
fn resample_identity_rate() {
    let pcm = sine_pcm(44100, 11025);
    let a = encode_resampled(44100, 44100, &pcm);
    assert!(a.len() > 1000, "unexpectedly small output: {}", a.len());
}

#[test]
fn resample_rejects_upsampling_and_bad_rates() {
    let mut config = ShineConfig::default();
    shine_set_config_mpeg_defaults(&mut config.mpeg);
    config.wave.channels = 2;

    config.wave.samplerate = 44100;
    assert!(
        shine_initialise_at(&config, 48000).is_none(),
        "upsampling must be rejected"
    );
    assert!(
        shine_initialise_at(&config, 12345).is_none(),
        "unsupported output rate must be rejected"
    );
    config.wave.samplerate = 0;
    assert!(
        shine_initialise_at(&config, 44100).is_none(),
        "zero input rate must be rejected"
    );
}

#[test]
fn resample_tiny_input_flushes() {
    // Far less than one output frame: flush must still emit
    // the padded tail instead of losing the input.
    let pcm = sine_pcm(48000, 100);
    let out = encode_resampled(48000, 44100, &pcm);
    assert!(!out.is_empty(), "tiny input must flush to some output");
}
