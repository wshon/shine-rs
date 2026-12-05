[中文文档](README_zh_CN.md)

# Shine-RS

A pure Rust MP3 encoder implementation based on the Shine library. This project strictly follows the Shine C reference implementation, providing complete MP3 Layer III encoding with support for various sample rates, bitrates, and channel configurations.

Since 0.2.0 the primary implementation is a full port of **Shine 4.0** (`toots/shine` 4.0.0), byte-identical to the C reference: the default quality 1 enables the psychoacoustic model (masking thresholds, noise allocation, bit reservoir, transient short blocks, per-frame mid/side, lowpass), quality 0 is the fast no-model path. Input-rate resampling (`shine_initialise_at`) and the Info frame are included. The pre-4.0 modules remain available under their module paths.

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
- ⚡ **Great performance** — matches or beats gcc-built Shine C (1.10x) and edges ahead of clang at the same ISA level (1.03x at x86-64-v3); see [Performance](#performance-and-compatibility)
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

> 💡 See [High-Level API Guide](docs/HIGH_LEVEL_API.md) for advanced usage.

## Project Structure

```
shine-rs/
├── 📁 crate/                    # Published library (shine-rs)
│   ├── src/                     # Core MP3 encoder
│   │   ├── bitstream.rs         # Bitstream handling
│   │   ├── encoder.rs           # Low-level API
│   │   ├── mp3_encoder.rs       # High-level API
│   │   ├── huffman.rs           # Huffman coding
│   │   ├── mdct.rs              # MDCT transform
│   │   ├── quantization.rs      # Quantization loop
│   │   ├── subband.rs           # Subband analysis
│   │   ├── tables.rs            # Lookup tables
│   │   ├── reservoir.rs         # Bit reservoir
│   │   ├── error.rs             # Error handling
│   │   ├── types.rs             # Type definitions
│   │   └── lib.rs               # Library entry
│   ├── tests/                   # Library unit tests
│   └── Cargo.toml               # Library config
├── 📁 src/                      # CLI tool
│   ├── main.rs                  # WAV to MP3 CLI
│   ├── util.rs                  # Utilities (WAV reading, PCM processing)
│   └── lib.rs                   # CLI library entry
├── 📁 tests/                    # Integration tests & benchmarks
│   ├── encoder_benchmark.rs     # Performance benchmark
│   ├── encoder_validation_*.rs  # Encoder validation tests
│   └── audio/                   # Test audio files
├── 📁 ref/shine/                # Shine C reference
├── 📁 docs/                     # Documentation
└── 📁 scripts/                  # Helper scripts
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

# Run performance benchmark (pure-encode, needs shine-ref source)
SHINE_REF=ref/shine bash scripts/bench/build_and_run.sh

# Run integration tests
cargo test --test integration_full_pipeline_validation

# Run validation tests
cargo test encoder_validation_cicd

# CLI tool
cargo run --release tests/audio/inputs/basic/sample-3s.wav output.mp3
```

### Performance Benchmark

```bash
SHINE_REF=ref/shine bash scripts/bench/build_and_run.sh
```

Results are shown under [Performance and Compatibility](#performance-and-compatibility).

### Debug & Development

```bash
# Enable debug logging
RUST_LOG=debug cargo run --release input.wav output.mp3

# Limit encoding frames (debugging)
cargo run --release input.wav output.mp3 --max-frames 5

# Run performance benchmark (pure-encode, needs shine-ref source)
SHINE_REF=ref/shine bash scripts/bench/build_and_run.sh

# Verbose mode
cargo run --release input.wav output.mp3 --verbose
```

## Performance and Compatibility

### 🚀 Performance

This project achieves excellent encoding performance while keeping the algorithm exactly identical to Shine C.

#### Benchmark

Compares the **pure encoding speed** of Shine-RS and Shine C: both decode audio into memory first, then time only the encoding core (`shine_initialise` + encode loop + `flush`), excluding file reads and writes.

Reproduce (needs shine-ref source):

```bash
SHINE_REF=ref/shine bash scripts/bench/build_and_run.sh
```

Shine 4.0 port measurements (2026-12, KVM guest on Ryzen 9 5950X; 30 s music, 44.1 kHz / 128 kbps / stereo, quality 1; interleaved repetitions, medians; output byte-identical to Shine C in every configuration):

| Build | ISA level | Encode time | vs clang generic |
|---|---|---|---|
| Rust | portable baseline (`generic`, SSE2) | ~0.22 s | 0.95–0.96x |
| Rust | `x86-64-v3` (AVX2 level) | ~0.18–0.20 s | 1.01–1.07x |
| Rust | `native` (repo default, see below) | ~0.20 s | 1.06–1.07x |
| Shine C (gcc) | `generic` | ~0.22 s | 0.85x |
| Shine C (clang) | `generic` | ~0.19 s | 1.00x |
| Shine C (clang) | `x86-64-v3` | ~0.20 s | 1.03x |
| Shine C (clang) | `native` | ~0.17–0.19 s | 1.08–1.16x |

Same-ISA pairing (both `x86-64-v3`; verified zero AVX-512 instructions in either binary): Rust runs at **1.03x** of clang-built Shine C. Against gcc-built Shine C at the portable baseline, Rust is **1.10x**.

Notes:

- In-repo builds default to `target-cpu=native` via `.cargo/config.toml`; CI overrides it with the portable baseline because runners share a cached `target/` across CPUs. Raising the floor to `x86-64-v3` (2013+ CPUs) measured within noise of `native`.
- The remaining same-ISA gap to clang sits in branch/gather-heavy loops (`count1_region`, `new_choose_table`). The port's wins came from removing redundant copies (spectrum rows, step-cache slots), slice-form loops, and forced inlining of the small quantize helpers — all output-preserving, verified byte-identical by the oracle matrices.
- The earlier 1.14–1.35x figures (2026-11-19, pre-4.0-port, different harness) no longer apply to the 4.0 port and have been replaced by the measurements above.

#### Technical Advantages

- **Algorithm fidelity**: byte-identical output to Shine C across all reference configurations
- **No overflow branch in the MDCT hot loop**: wrapping add matches C's `+=`, verified under debug overflow checks
- **No per-call abs in the quantizer hot loop**: reuses the `xrabs` values precomputed once per granule (identical values, including the saturating `i32::MIN` case)
- **LLVM LTO**: full link-time optimization, `codegen-units=1`, `target-cpu=native` for local builds via `.cargo/config.toml` (CI uses the portable baseline)

### Algorithm Characteristics

- **Optimized algorithms**: ported from Shine's fixed-point C implementation
- **Encoding speed**: on par with or faster than Shine C depending on compiler/ISA (see benchmark above)
- **Output**: byte-identical to Shine C, verified by SHA256 against reference files

### Compatibility

Generated MP3 files are compatible with:
- FFmpeg/libmp3lame
- Windows Media Player
- VLC Media Player
- All standard MP3 players

### Quality Guarantees

- **Bit-exact**: Produces identical MP3 bitstreams to Shine
- **Standard compliance**: ISO/IEC 11172-3
- **Regression testing**: Prevents algorithm changes from introducing issues
- **Continuous verification**: Every change validated against Shine output

## Documentation

- [Project Structure](docs/PROJECT_STRUCTURE.md) — detailed project organization
- [Test Data Framework](docs/TEST_DATA_FRAMEWORK.md) — test data collection and validation
- [Frame Limit Feature](docs/FRAME_LIMIT_FEATURE.md) — frame limit for debugging and testing
- [Frame Limit Quick Reference](docs/FRAME_LIMIT_QUICK_REFERENCE.md) — quick usage of frame limit
- [High-Level API Guide](docs/HIGH_LEVEL_API.md) — advanced API usage
- [Logging System](docs/LOGGING_SYSTEM.md) — debug logging configuration
- [Audio File Standardization](docs/AUDIO_FILES_STANDARDIZATION.md) — test audio organization
- [Verification Record](docs/VERIFICATION_RECORD.md) — verification against Shine
- [Performance Benchmark](tests/encoder_benchmark.rs) — Shine-RS vs Shine comparison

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
