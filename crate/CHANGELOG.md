# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.2.0] - 2026-12-05

Full port of the Shine 4.0 encoder (`toots/shine` 4.0.0): the
primary implementation is now the `*40` stack, byte-identical to
the Shine 4.0 C reference across all sample rates, MPEG versions,
channel modes and quality levels. The pre-4.0 modules remain
available under their module paths for compatibility.

### Added

- Psychoacoustic model (quality 1, the new default): spectral
  analysis with tonality, masking thresholds with spreading,
  attack detection with short blocks and pre-echo control,
  noise allocation with a step-size cache, per-frame mid/side
  decision, perceptual-entropy bit budgeting with reservoir
  spend-back, and the lowpass filter.
- Input-rate resampling: `shine_initialise_at` with
  `shine_recommended_samplerate`, and the CLI `-r` flag.
- AVX2 kernel set (filterbank, MDCT, attack/energy helpers):
  detected at runtime and used by default where supported,
  selectable via the `SHINE_KERNELS` environment variable,
  `shine_initialise_at_kernels`, or `Mp3EncoderConfig::kernels`;
  the plain scalar set is always available. Output is
  bit-identical across kernel sets.
- Info frame writing/rewriting (`shine_info_frame`), CLI `-T`.
- Quality level on the high-level API (`Mp3EncoderConfig::quality`,
  builder `quality()`) and the CLI (`-Q`, default 1).

### Changed

- **Breaking:** crate-root re-exports and `Mp3Encoder` now run on
  the 4.0 stack. See *Migrating from 0.1.x* below for the concrete
  name/signature mapping. The high-level `Mp3Encoder` encoding
  calls are unchanged, but default output bytes differ (4.0
  quality-1 path; use `quality(0)` for the no-model path).
  `ShineMpeg` fields are `bitrate`/`emphasis` plus `quality`.
- CLI: `-Q`, `-r`, `-T`, `-s` flags added; default output now
  carries an Info frame; `-m` downmixes like shineenc.
- Validation reference outputs regenerated with the 4.0 encoder.

### Migrating from 0.1.x

Most users only touch the high-level API, which is unchanged:
`Mp3EncoderConfig` builders and `encode_interleaved` /
`encode_separate_channels` keep their signatures, plus new
`quality()` / `kernels()` builders. The one renamed accessor is
`Mp3Encoder::shine_config()` → `shine_encoder()`.

Low-level (C-style) changes:

| 0.1.x | 0.2.0 |
|---|---|
| root `ShineGlobalConfig` | `ShineGlobalConfig40` (`types40`), private inside `ShineEncoder40` |
| root free fns `shine_close` / `shine_flush` / `shine_encode_buffer_interleaved` | methods on `ShineEncoder40` |
| `quantization::part2_length(gr, ch, &mut ShineGlobalConfig)` | `part2_length(gr, ch, &ShineSideInfo)` |
| `quantization::quantize(ix, stepsize, &mut ShineGlobalConfig)` | `quantize(ix, stepsize, &mut L3Loop)` |
| `types::L3Loop.xr` field | removed |

The pre-4.0 modules (`encoder`, `types`, `quantization`, …)
remain public under their module paths if you need the old
encoder itself.

## [0.1.6] - 2026-11-24

### Fixed

- Match the Shine C reference output byte-for-byte across all supported configurations.
- Restore encoder robustness for boundary inputs and repair the long-broken main CI.
- Use the correct samples-per-frame value (576, not 1152) at 24 kHz in the CLI.

### Changed

- Reuse precomputed `xrabs` in the quantizer hot loop and replace saturating adds with `wrapping_add` in the MDCT hot loop for faster pure-encode speed; output remains byte-identical to the C reference.
- Remove redundant `[profile.release]` from the library manifest (the workspace root already defines it).

## [0.1.5] - 2026-09-23

### Fixed

- Clamp region addresses (address1, address2) to `big_values` region boundary, preventing Huffman bit count from exceeding `part2_3_length` and causing bitstream overrun on the last granule.
- Reset region addresses (address1, address2, address3) when `big_values == 0`, preventing stale addresses from a prior quantization pass from corrupting the bitstream.

Both bugs exist in the original C reference implementation (`toots/shine` `l3loop.c:subdivide`).

## [0.1.4] - 2026-09-14

### Changed

- CI/PR title check downgraded from blocking to warning.

## [0.1.3] - 2026-09-13

### Changed

- Reorganized project structure and consolidated testing infrastructure.

## [0.1.2] - 2026-09-09

### Changed

- Updated shine reference implementation.

## [0.1.1] - 2026-09-08

### Changed

- Minor version bump.

## [0.1.0] - 2026-09-08

### Added

- Initial release: pure Rust MP3 encoder based on the Shine library, providing complete MPEG Layer III encoding functionality.

[0.1.6]: https://github.com/wshon/shine-rs/compare/v0.1.5...v0.1.6
[0.1.5]: https://github.com/wshon/shine-rs/compare/v0.1.4...v0.1.5
[0.1.4]: https://github.com/wshon/shine-rs/compare/v0.1.3...v0.1.4
[0.1.3]: https://github.com/wshon/shine-rs/compare/v0.1.2...v0.1.3
[0.1.2]: https://github.com/wshon/shine-rs/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/wshon/shine-rs/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/wshon/shine-rs/releases/tag/v0.1.0
