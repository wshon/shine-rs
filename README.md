[中文文档](README_zh_CN.md)

# Shine-RS

A pure Rust MP3 encoder implementation based on the Shine library. This project strictly follows the Shine C reference implementation, providing complete MP3 Layer III encoding with support for various sample rates, bitrates, and channel configurations.

Since 0.2.0 the primary implementation is a full port of **Shine 4.0** (`toots/shine` 4.0.0), byte-identical to the C reference: the default quality 1 enables the psychoacoustic model (masking thresholds, noise allocation, bit reservoir, transient short blocks, per-frame mid/side, lowpass), quality 0 is the fast no-model path. Input-rate resampling (`shine_initialise_at`) and the Info frame are included. The pre-4.0 modules remain available under their module paths. Upgrading from 0.1.x: see *Migrating from 0.1.x* in the [changelog](crate/CHANGELOG.md).

**Repository**: https://github.com/wshon/shine-rs

[![License: LGPL-2.0](https://img.shields.io/badge/License-LGPL%202.0-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.70+-orange.svg)](https://www.rust-lang.org)

## Features

- 🦀 **Pure Rust** — memory-safe and performant
- 🎯 **Shine 4.0-compatible** — the 4.0 stack matches Shine 4.0 C exactly for identical output
- 🎧 **Psychoacoustic model** — quality 1 (default) with masking, short blocks, M/S coding and reservoir; quality 0 for speed
- 🔄 **Resampling** — encode at a lower rate than the input (`-r`, `shine_initialise_at`)
- 🚀 **AVX2 kernels** — runtime-detected SIMD set, on by default where supported (`SHINE_KERNELS` / `kernels` to select; plain fallback)
- 🎵 **Full MP3 Layer III** — complete encoding pipeline
- ⚡ **Great performance** — beats gcc-built Shine C at every ISA level (1.27–1.33x) and roughly matches clang-built C (1.04–1.18x by level); see [Performance](#performance-and-compatibility)
- 🔧 **Flexible** — multiple sample rates, bitrates, and channel modes
- 📊 **Standard-compliant** — ISO/IEC 11172-3
- 🧪 **Well-tested** — unit tests, integration tests, and reference validation
- 🛠️ **CLI tool** — WAV to MP3 conversion and test-data collection utilities
- 📋 **Debug support** — optional logging and frame limit feature

## Supported Formats

### Sample Rates
- **MPEG-1**: 32000, 44100, 48000 Hz
- **MPEG-2**: 16000, 22050, 24000 Hz
- **MPEG-2.5**: 8000, 11025, 12000 Hz

### Bitrates
- **MPEG-1**: 32-320 kbps
- **MPEG-2**: 8-160 kbps
- **MPEG-2.5**: 8-64 kbps

### Channel Modes
- Mono
- Stereo
- Joint Stereo
- Dual Channel

## Quick Start

### CLI Tool

```bash
# Basic: WAV to MP3
cargo run -- tests/audio/inputs/basic/sample-3s.wav output.mp3

# Specify bitrate and joint stereo
cargo run -- -b 192 -j input.wav output.mp3

# Fast path without the psychoacoustic model
cargo run -- -Q 0 input.wav output.mp3

# Resample to the recommended encoding rate
cargo run -- -r input.wav output.mp3

# Verbose frame-by-frame output
cargo run -- -v input.wav output.mp3
```

### As a Library

```toml
[dependencies]
shine-rs = { git = "https://github.com/wshon/shine-rs" }
```

```rust
use shine_rs::{Mp3Encoder, Mp3EncoderConfig, StereoMode};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Create encoder configuration
    let config = Mp3EncoderConfig::new()
        .sample_rate(44100)
        .bitrate(128)
        .channels(2)
        .stereo_mode(StereoMode::Stereo);

    // Create encoder
    let mut encoder = Mp3Encoder::new(config)?;

    // Encode PCM data
    let pcm_data = vec![0i16; encoder.samples_per_frame()];
    let mp3_frames = encoder.encode_interleaved(&pcm_data)?;

    // Finish encoding
    let final_data = encoder.finish()?;

    println!("Done! Generated {} bytes of MP3 data", final_data.len());
    Ok(())
}
```

> 💡 See [mp3_encoder.rs](crate/src/mp3_encoder.rs) for advanced usage.

## Project Structure

```
shine-rs/
├── crate/
│   ├── src/                # Library: Shine 4.0 encoder, pre-4.0 modules in place
│   └── tests/              # Crate test suite (bitstream, MDCT, subband, boundaries, ...)
├── src/                    # CLI tool (shine-rs-cli)
├── tests/                  # Workspace integration tests (golden validation, C comparison, ...)
├── testing/                # Legacy test fixtures
├── ref/shine40/            # Shine 4.0 C reference submodule (current oracle)
├── ref/shine/              # Pre-4.0 C reference submodule
├── docs/                   # Publishing guide
├── scripts/                # Benchmark and oracle helpers (bench/, oracle40/)
└── .github/workflows/      # CI (ci.yml, pr-checks.yml)
```

### Encoding Pipeline

```
PCM input → Subband Filter → MDCT → Quantization Loop → Huffman → Bitstream output
```

Each step strictly follows the Shine C implementation to ensure correctness and output consistency.

## Development Status

✅ Complete MP3 encoding implementation:

- [x] Project structure and infrastructure
- [x] Configuration management
- [x] Lookup tables and constants
- [x] Bitstream writer
- [x] Subband filter (32-band analysis)
- [x] MDCT (Modified Discrete Cosine Transform)
- [x] Quantization loop (bitrate control)
- [x] Huffman encoder
- [x] Main encoder integration
- [x] Psychoacoustic model (Shine 4.0): masking, short blocks, noise allocation, M/S, reservoir
- [x] Input-rate resampler and Info frame
- [x] Output verified against Shine 4.0 C (byte-identical matrix, SHA256 match)
- [x] **Performance** — on par with or faster than Shine C by compiler/ISA (see benchmark below)
- [x] **Code quality** — zero compiler warnings, all clippy checks pass
- [x] **Benchmark suite** — complete Shine-RS vs Shine performance comparison

### Quality Assurance

- **Algorithm verification**: All core algorithms are compared line-by-line against Shine C
- **Output consistency**: Generated MP3 files are identical to Shine output (SHA256 match)
- **Comprehensive testing**: Unit tests, integration tests, property tests, regression tests, benchmarks
- **Standard compliance**: ISO/IEC 11172-3
- **Code quality**: Zero clippy warnings
- **Performance validation**: Verified with real audio files to ensure optimizations don't affect correctness

## Build & Test

```bash
# Build
cargo build --release

# Run all tests
cargo test

# Run integration tests
cargo test --test integration_full_pipeline_validation

# Run validation tests
cargo test encoder_validation_cicd

# CLI tool
cargo run --release tests/audio/inputs/basic/sample-3s.wav output.mp3
```

### Debug & Development

```bash
# Enable debug logging
RUST_LOG=debug cargo run --release input.wav output.mp3

# Limit encoding frames (debugging)
cargo run --release input.wav output.mp3 --max-frames 5

# Verbose mode
cargo run --release input.wav output.mp3 --verbose
```

## Performance and Compatibility

### 🚀 Performance

30 s music (44.1 kHz / 128 kbps / stereo, quality 1), Ryzen 9 5950X VM, three interleaved task-clock sessions, medians averaged (±3% session variance). Pure encode time, no file I/O. Output is byte-identical to Shine C in every row.

Reproduce: `SHINE_REF=ref/shine40 bash scripts/bench/build_and_run.sh`

| ISA level | Rust | Shine C (gcc) | Shine C (clang) | Rust vs gcc | Rust vs clang |
|---|---|---|---|---|---|
| generic (portable build, runtime dispatch) | 0.237 s | 0.301 s | 0.246 s | 1.27x | 1.04x |
| x86-64-v3 | 0.211 s | 0.281 s | 0.249 s | 1.33x | 1.18x |
| native | 0.214 s | 0.274 s | 0.222 s | 1.28x | 1.04x |

Ratios are speed ratios at the same ISA level (>1 = Rust faster). Verified zero AVX-512 instructions in the v3 binaries of either side.

Notes:

- Local builds default to `target-cpu=native` (`.cargo/config.toml`); CI uses the portable baseline. `x86-64-v3` and `native` measure the same within noise.
- Generic-level gains come from multiversion clones of the psy/l3loop loops, bounds hints on the gather loops, and the fearless_simd MDCT/attack kernels; the filter stays on the hand-written AVX2 path where it measured faster.

#### Notes

- Output matches Shine C byte for byte (Q0/Q1/resample matrices).
- MDCT hot loop uses wrapping adds (no overflow branch); the quantizer reuses precomputed `xrabs` instead of recomputing abs.
- LTO with `codegen-units=1`. Output is ISO/IEC 11172-3; FFmpeg/VLC and other players decode it.

## Documentation

- [中文文档](README_zh_CN.md)
- [Publishing guide](docs/PUBLISHING_GUIDE.md)

## License

LGPL-2.0. See [LICENSE](LICENSE).

## Contributing

Contributions are welcome. Before submitting code, please ensure:

1. Follow the project coding standards (strictly match the Shine implementation)
2. All tests pass, including Shine reference validation
3. Code passes `cargo clippy` with no warnings
4. Add tests for new features

## Acknowledgments

Based on [Shine](https://github.com/toots/shine) MP3 encoder. Thanks to Gabriel Bouvigne (original core), Pete Everett (fixed-point port), Patrick Roberts (multi-platform library), and the Savonet team for long-term maintenance.

Shine-RS strictly follows Shine's core algorithm, continuing its fixed-point encoding advantages while ensuring MP3 quality and ISO/IEC 11172-3 compliance, leveraging Rust's language features for significant performance improvements.
