//! # Rust MP3 Encoder
//!
//! A pure Rust implementation of an MP3 encoder based on the Shine
//! library. The primary implementation is the Shine 4.0 stack
//! (`encoder40` and the `*40` modules): a full psychoacoustic model
//! at quality 1 (the default), the fast no-model path at quality 0,
//! input-rate resampling via `shine_initialise_at`, and the Info
//! frame. The pre-4.0 modules (`encoder`, `types`, `quantization`,
//! ...) remain available under their module paths for compatibility.
//!

pub mod bitstream;
pub mod bitstream40;
pub mod encoder;
pub mod encoder40;
pub mod error;
pub mod huffman;
pub mod info40;
pub mod kernels;
#[cfg(target_arch = "x86_64")]
pub mod kernels_avx2;
#[cfg(target_arch = "x86_64")]
pub mod kernels_fearless;
pub mod l3bitstream40;
pub mod l3loop40;
pub mod mdct;
pub mod mdct40;
pub mod mp3_encoder;
pub mod psy;
pub mod psy_tables;
pub mod quantization;
pub mod resample;
pub mod reservoir;
pub mod reservoir40;
pub mod subband;
pub mod subband40;
pub mod tables;
pub mod tables40;
pub mod types;
pub mod types40;

#[cfg(feature = "diagnostics")]
pub mod diagnostics;

// Re-export diagnostics functions for backward compatibility
#[cfg(feature = "diagnostics")]
pub use diagnostics::{get_current_frame_number, get_next_frame_number, reset_frame_counter};

// Stub functions when diagnostics feature is not enabled
#[cfg(not(feature = "diagnostics"))]
pub fn reset_frame_counter() {}

#[cfg(not(feature = "diagnostics"))]
pub fn get_next_frame_number() -> i32 {
    1
}

#[cfg(not(feature = "diagnostics"))]
pub fn get_current_frame_number() -> i32 {
    1
}

// Re-export high-level interface (recommended for most users)
pub use mp3_encoder::{
    encode_pcm_to_mp3, Mp3Encoder, Mp3EncoderConfig, StereoMode, SUPPORTED_BITRATES,
    SUPPORTED_SAMPLE_RATES,
};

// Re-export low-level interface (Shine 4.0 handle API; encoding is
// via methods on `ShineEncoder40`)
pub use encoder40::{
    shine_check_config, shine_initialise, shine_initialise_at, shine_initialise_at_kernels,
    shine_recommended_samplerate, shine_set_config_mpeg_defaults, ShineConfig, ShineEncoder40,
    ShineMpeg, ShineWave,
};
pub use error::{ConfigError, EncoderError, EncodingError, EncodingResult, InputDataError};
pub use types40::ShineGlobalConfig40;
