//! Internal encoder state (Shine 4.0 `types.h`): the `shine_global_flags`
//! configuration and its per-frame buffers, mirrored field by field so
//! the module ports stay transliterations of the C.
//!
//! C `long` fields (slot accounting, stream counters) are `i64` here:
//! values stay far inside i32 range, and i64 matches the LP64 C build
//! the oracle uses.

use crate::bitstream40::{Bitstream, FrameStream};
use crate::psy::PsyModel;
use crate::resample::Resampler;

pub const GRANULE_SIZE: usize = 576;
pub const HAN_SIZE: usize = 512;
pub const SBLIMIT: usize = 32;
pub const MAX_CHANNELS: usize = 2;
pub const MAX_GRANULES: usize = 2;
/// The MDCT scales its output by 1/4 for headroom, compensated
/// exactly by global_gain: 8 steps of 2**(1/4).
pub const MDCT_HEADROOM_STEPS: i32 = 8;
/// Largest quantizer step size (45 - MDCT_HEADROOM_STEPS).
pub const MAX_STEPSIZE: i32 = 45 - MDCT_HEADROOM_STEPS;
/// Short blocks carry a further headroom of 8 steps.
pub const SHORT_HEADROOM_STEPS: i32 = 8;
/// Samples before a granule that the analysis window of its first
/// filter step covers.
pub const SUBBAND_HISTORY: usize = HAN_SIZE - 32;
/// Total filter input: current granule then history, newest first.
pub const FILTER_INPUT: usize = GRANULE_SIZE + SUBBAND_HISTORY;

pub const BLOCK_NORM: u32 = 0;
pub const BLOCK_START: u32 = 1;
pub const BLOCK_SHORT: u32 = 2;
pub const BLOCK_STOP: u32 = 3;

/// Classes of big-value regions, numbered from 1.
pub const SHINE_REGION_CLASSES: usize = 16;
/// Largest quantised value of a band quantised by thresholds.
pub const QUANT_DIRECT_LEVELS: usize = 3;
/// Lines quantised together by quantize, according to their largest.
pub const QUANT_RUN_LINES: usize = 32;
/// Only Layer III is implemented.
pub const LAYER_III: u32 = 1;
/// ln below this, the scaled coefficient rounded to an integer,
/// covers the values up to QUANT_EXACT_MAX (tables.h).
pub const QUANT_SPLIT_LINES: usize = 260;
/// Values of ix up to this are decided exactly from the coefficient
/// in Q8 (tables.h).
pub const QUANT_EXACT_MAX: usize = 64;

/// Bits of pairs in the tables of one class of big-value regions
/// (C `shine_region_bits_t`).
#[derive(Debug, Clone, Copy, Default)]
pub struct ShineRegionBits {
    pub codes: [u64; 2],
    pub escapes: u32,
}

/// Input PCM description (C `priv_shine_wave_t`).
#[derive(Debug, Clone, Copy, Default)]
pub struct PrivWave {
    pub channels: i32,
    pub samplerate: i32,
}

/// Stream parameters (C `priv_shine_mpeg_t`).
#[derive(Debug, Clone, Copy, Default)]
pub struct PrivMpeg {
    pub version: i32,
    pub layer: i32,
    pub granules_per_frame: i32,
    pub mode: i32,
    pub bitrate: i32,
    pub emphasis: i32,
    pub padding: i32,
    pub bits_per_frame: i32,
    pub bits_per_slot: i32,
    pub frac_slots_per_frame: i64,
    pub slot_lag: i64,
    pub whole_slots_per_frame: i32,
    pub bitrate_index: i32,
    pub samplerate_index: i32,
    pub crc: i32,
    pub ext: i32,
    pub mode_ext: i32,
    pub copyright: i32,
    pub original: i32,
}

/// Quantizer loop state (C `l3loop_t`). `xr` points into
/// `mdct_freq` of the granule being coded.
#[derive(Debug, Clone)]
pub struct L3loopState {
    pub xr: *const i32,
    pub xrabs: [i32; GRANULE_SIZE],
    pub xrmax: i32,
    pub run_peak: [i32; GRANULE_SIZE / QUANT_RUN_LINES],
    pub quant_threshold: [[u32; QUANT_DIRECT_LEVELS + 1]; 128],
}

impl Default for L3loopState {
    fn default() -> Self {
        Self {
            xr: std::ptr::null(),
            xrabs: [0; GRANULE_SIZE],
            xrmax: 0,
            run_peak: Default::default(),
            quant_threshold: [[0; QUANT_DIRECT_LEVELS + 1]; 128],
        }
    }
}

// The raw pointer is never shared across threads by the encoder.
unsafe impl Send for L3loopState {}

impl L3loopState {
    /// Read xr[i].
    ///
    /// # Safety
    /// The caller must have set `xr` to a live granule of
    /// `mdct_freq` (shine_iteration_loop does) with at least
    /// GRANULE_SIZE elements.
    pub unsafe fn xr_at(&self, i: usize) -> i32 {
        unsafe { *self.xr.add(i) }
    }
}

/// Polyphase filter history (C `subband_t`): current granule then
/// history before it, newest sample first, in Q31.
#[derive(Debug, Clone)]
pub struct SubbandState {
    pub x: [[i32; FILTER_INPUT]; MAX_CHANNELS],
}

impl Default for SubbandState {
    fn default() -> Self {
        Self {
            x: [[0; FILTER_INPUT]; MAX_CHANNELS],
        }
    }
}

/// Side information of one granule of one channel (C `gr_info`).
#[derive(Debug, Clone, Copy, Default)]
pub struct GrInfo {
    pub part2_3_length: u32,
    pub block_type: u32,
    pub subblock_gain: [u32; 3],
    pub big_values: u32,
    pub count1: u32,
    pub global_gain: u32,
    pub scalefac_compress: u32,
    pub table_select: [u32; 3],
    pub region0_count: u32,
    pub region1_count: u32,
    pub preflag: u32,
    pub scalefac_scale: u32,
    pub count1table_select: u32,
    pub part2_length: u32,
    pub sfb_lmax: u32,
    pub address1: u32,
    pub address2: u32,
    pub address3: u32,
    pub quantizer_step_size: i32,
    pub slen: [u32; 4],
}

/// Frame side information (C `shine_side_info_t`).
#[derive(Debug, Clone, Default)]
pub struct SideInfo {
    pub private_bits: u32,
    pub main_data_begin: u32,
    pub resv_drain: i32,
    pub scfsi: [[u32; 4]; MAX_CHANNELS],
    pub gr: [[GrInfo; MAX_CHANNELS]; MAX_GRANULES],
}

/// Scalefactors, long and short (C `shine_scalefac_t`).
#[derive(Debug, Clone, Default)]
pub struct Scalefac {
    pub l: [[[i32; 22]; MAX_CHANNELS]; MAX_GRANULES],
    pub s: [[[[i32; 3]; 13]; MAX_CHANNELS]; MAX_GRANULES],
}

/// The encoder state (C `shine_global_flags`).
#[derive(Debug)]
pub struct ShineGlobalConfig40 {
    pub wave: PrivWave,
    pub mpeg: PrivMpeg,
    pub quality: i32,
    pub bs: Bitstream,
    pub stream: FrameStream,
    pub side_info: SideInfo,
    pub sideinfo_len: i32,
    pub mean_bits: i32,
    pub scalefactor: Scalefac,
    /// PCM being coded, advanced by the filterbank; `stride`
    /// samples apart per channel (see `shine_encode_buffer*`).
    pub buffer: [*const i16; MAX_CHANNELS],
    pub l3_enc: [[[i32; GRANULE_SIZE]; MAX_GRANULES]; MAX_CHANNELS],
    pub l3_sb_sample: [[[[i32; SBLIMIT]; 18]; MAX_GRANULES + 1]; MAX_CHANNELS],
    pub mdct_freq: [[[i32; GRANULE_SIZE]; MAX_GRANULES]; MAX_CHANNELS],
    pub resv_size: i32,
    pub resv_max: i32,
    pub l3loop: L3loopState,
    pub subband: SubbandState,
    /// Kernel set in use (crate::kernels::KERNELS_*), selected at
    /// initialisation (C `shine_kernels_t`).
    pub kernels: i32,
    pub psy: Option<Box<PsyModel>>,
    pub resampler: Option<Box<Resampler>>,
    pub input_samples: i32,
    pub resampled: [*mut i16; MAX_CHANNELS],
    pub resampled_count: i32,
    pub resampled_capacity: i32,
    pub input_rate: i32,
    pub passes: i64,
    pub frames: i64,
    pub bytes: i64,
    pub music_crc: u16,
    pub flushed: i32,
    pub info_frame: [u8; 1441],
}

impl Default for ShineGlobalConfig40 {
    fn default() -> Self {
        Self {
            wave: Default::default(),
            mpeg: Default::default(),
            quality: 0,
            bs: Default::default(),
            stream: Default::default(),
            side_info: Default::default(),
            sideinfo_len: 0,
            mean_bits: 0,
            scalefactor: Default::default(),
            buffer: Default::default(),
            l3_enc: [[[0; GRANULE_SIZE]; MAX_GRANULES]; MAX_CHANNELS],
            l3_sb_sample: Default::default(),
            mdct_freq: [[[0; GRANULE_SIZE]; MAX_GRANULES]; MAX_CHANNELS],
            resv_size: 0,
            resv_max: 0,
            l3loop: Default::default(),
            subband: Default::default(),
            kernels: 0,
            psy: None,
            resampler: None,
            input_samples: 0,
            resampled: Default::default(),
            resampled_count: 0,
            resampled_capacity: 0,
            input_rate: 0,
            passes: 0,
            frames: 0,
            bytes: 0,
            music_crc: 0,
            flushed: 0,
            info_frame: [0; 1441],
        }
    }
}
