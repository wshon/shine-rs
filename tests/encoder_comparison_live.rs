//! Live comparison against the Shine 4.0 C reference oracle.
//!
//! The oracle is the library-level harness built by
//! `scripts/oracle40/build.sh` (the unit the scratch oracle
//! matrices were validated with). It is located via
//! `$SHINE_C_ORACLE`, else `target/c-oracle/shine-oracle40`
//! (where CI builds it). With no oracle present the tests
//! skip with a message; with `$SHINE_C_ORACLE` set they must
//! run and match the C output byte-for-byte.

use sha2::{Digest, Sha256};
use shine_rs::mp3_encoder::{Mp3Encoder, Mp3EncoderConfig, StereoMode};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

static UNIQUE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

struct Wav {
    pcm: Vec<i16>,
    rate: u32,
    channels: u16,
}

fn read_wav(path: &str) -> Result<Wav, String> {
    let bytes = fs::read(path).map_err(|e| format!("read {path}: {e}"))?;
    let u16le = |o: usize| -> u16 { u16::from_le_bytes([bytes[o], bytes[o + 1]]) };
    let u32le = |o: usize| -> u32 {
        u32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]])
    };
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(format!("{path}: not a RIFF/WAVE file"));
    }
    let (mut rate, mut channels) = (0u32, 0u16);
    let mut pcm = Vec::new();
    let mut off = 12usize;
    while off + 8 <= bytes.len() {
        let id = &bytes[off..off + 4];
        let size = u32le(off + 4) as usize;
        let data = off + 8;
        match id {
            b"fmt " => {
                if u16le(data) != 1 || u16le(data + 14) != 16 {
                    return Err(format!("{path}: only PCM16 WAV is supported"));
                }
                channels = u16le(data + 2);
                rate = u32le(data + 4);
            }
            b"data" => {
                let end = (data + size).min(bytes.len());
                pcm = bytes[data..end]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| i16::from_le_bytes(*c))
                    .collect();
            }
            _ => {}
        }
        off = data + size + (size & 1);
    }
    if rate == 0 || channels == 0 || pcm.is_empty() {
        return Err(format!(
            "{path}: incomplete WAV (rate={rate} ch={channels})"
        ));
    }
    Ok(Wav {
        pcm,
        rate,
        channels,
    })
}

/// Locate the C oracle. `$SHINE_C_ORACLE` set => it must exist.
fn oracle() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("SHINE_C_ORACLE") {
        let p = PathBuf::from(p);
        assert!(p.exists(), "SHINE_C_ORACLE={} does not exist", p.display());
        return Some(p);
    }
    let p = PathBuf::from("target/c-oracle/shine-oracle40");
    p.exists().then_some(p)
}

fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    format!("{:x}", h.finalize())
}

fn encode_rust(wav: &Wav, bitrate: u32) -> Vec<u8> {
    let mut config = Mp3EncoderConfig::new()
        .sample_rate(wav.rate)
        .channels(wav.channels as u8)
        .bitrate(bitrate)
        .quality(1);
    if wav.channels == 1 {
        config = config.stereo_mode(StereoMode::Mono);
    }
    let mut enc = Mp3Encoder::new(config).expect("rust encoder must initialise");
    let mut out = Vec::new();
    for frame in enc
        .encode_interleaved(&wav.pcm)
        .expect("rust encode must succeed")
    {
        out.extend_from_slice(&frame);
    }
    out.extend_from_slice(&enc.finish().expect("rust finish must succeed"));
    out
}

fn encode_oracle(oracle: &Path, wav: &Wav, bitrate: u32, tag: &str, dir: &Path) -> Vec<u8> {
    let pcm_path = dir.join(format!("{tag}.pcm"));
    let out_path = dir.join(format!("{tag}.mp3"));
    let raw: Vec<u8> = wav.pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
    fs::write(&pcm_path, raw).expect("write oracle input");
    let mode = if wav.channels == 1 { 3 } else { 0 };
    let status = Command::new(oracle)
        .args([
            wav.rate.to_string(),
            bitrate.to_string(),
            wav.channels.to_string(),
            mode.to_string(),
            "1".to_string(),
            pcm_path.to_string_lossy().into_owned(),
            out_path.to_string_lossy().into_owned(),
        ])
        .status()
        .expect("spawn C oracle");
    assert!(status.success(), "C oracle failed for {tag}");
    fs::read(&out_path).expect("read oracle output")
}

fn compare(input_file: &str, bitrate: u32) {
    let Some(oracle) = oracle() else {
        eprintln!("Skipping {input_file}: no C oracle (set SHINE_C_ORACLE or build via scripts/oracle40/build.sh target/c-oracle/shine-oracle40)");
        return;
    };
    let mut wav = read_wav(input_file).expect("test WAV must parse");
    // Whole 1152-per-channel passes only, so neither side's
    // tail padding semantics enter the comparison.
    let pass = 1152 * wav.channels as usize;
    wav.pcm.truncate(wav.pcm.len() / pass * pass);
    assert!(!wav.pcm.is_empty(), "{input_file}: no whole frames");

    let tag = format!(
        "cmp_{}_{}_{}",
        Path::new(input_file)
            .file_stem()
            .unwrap()
            .to_string_lossy()
            .replace('-', "_"),
        bitrate,
        UNIQUE.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let dir = std::env::temp_dir().join(format!("shine_cmp_{}_{tag}", std::process::id()));
    fs::create_dir_all(&dir).expect("create temp dir");

    let rust = encode_rust(&wav, bitrate);
    let reference = encode_oracle(&oracle, &wav, bitrate, &tag, &dir);
    let _ = fs::remove_dir_all(&dir);

    println!(
        "  Rust:  {} bytes, sha256 {}",
        rust.len(),
        &sha256_hex(&rust)[..16]
    );
    println!(
        "  Shine: {} bytes, sha256 {}",
        reference.len(),
        &sha256_hex(&reference)[..16]
    );
    assert_eq!(
        rust, reference,
        "{input_file} @ {bitrate} kbps: Rust output differs from Shine 4.0 C"
    );
}

#[test]
fn test_default_file_comparison() {
    compare("tests/audio/inputs/basic/sample-3s.wav", 128);
}

#[test]
fn test_voice_file_comparison() {
    compare(
        "tests/audio/inputs/basic/voice-recorder-testing-1-2-3-sound-file.wav",
        128,
    );
}

#[test]
fn test_large_file_comparison() {
    compare("tests/audio/inputs/basic/Free_Test_Data_500KB_WAV.wav", 128);
}

#[test]
fn test_different_bitrates() {
    for bitrate in [128, 192, 256] {
        compare("tests/audio/inputs/basic/sample-3s.wav", bitrate);
    }
}
