//! Psychoacoustic model state (Shine 4.0 `psy.h`/`psy.c`, doc/psy/).
//!
//! The full model port lands in the psy phase of the 4.0 migration;
//! this module defines the state layout mirroring `psy_model_t` and
//! the entry points used by the rest of the encoder, with temporary
//! no-op bodies where the Q0 core does not depend on results yet
//! (marked TODO(psy)).

use crate::psy_tables::PsyBitrateRow;
use crate::types40::ShineGlobalConfig40;

/// log2 in Q16 of 0 / energies are `PSY_LOG_ZERO`.
pub const PSY_LOG_ZERO: i32 = i32::MIN;
/// Analysis channels: left (or mono), right, mid, side.
pub const PSY_CHANNELS: usize = 4;
pub const PSY_LONG_BANDS: usize = 22;
pub const PSY_SHORT_BANDS: usize = 13;
pub const PSY_PE_HISTORY: usize = 19;
/// Detector granule starts this many samples before the coded granule.
pub const PSY_DETECTOR_OFFSET: usize = 336;
/// Look-ahead in samples beyond the granule being coded.
pub const PSY_LOOKAHEAD: usize = 256;
pub const PSY_INPUT_HISTORY: usize = 608;
/// Spreading rows padded with zeros to a common width.
pub const PSY_SPREAD_ROW: usize = 20;
/// Max partitions, long / short (psy_tables.h).
pub const PSY_NPART_MAX: usize = 68;
pub const PSY_NPART_S_MAX: usize = 57;
pub const PSY_ALLOCATION_BANDS: usize = 3 * PSY_SHORT_BANDS;
pub const PSY_STEP_SLOTS: usize = 16;

pub const PSY_STEP_EMPTY: u8 = 0;
pub const PSY_STEP_QUANTISED: u8 = 1;
pub const PSY_STEP_MEASURED: u8 = 2;

/// History of an analysis channel (C `psy_channel_t`).
#[derive(Debug, Clone)]
pub struct PsyChannel {
    pub granules_seen: i32,
    pub last_energy: [u64; 576],
    pub last_shift: i32,
    pub nb_1: [i32; PSY_NPART_MAX],
    pub nb_2: [i32; PSY_NPART_MAX],
}

impl Default for PsyChannel {
    fn default() -> Self {
        Self {
            granules_seen: 0,
            last_energy: [0; 576],
            last_shift: 0,
            nb_1: [0; PSY_NPART_MAX],
            nb_2: [0; PSY_NPART_MAX],
        }
    }
}

/// Partition values of one analysis channel's long spectrum
/// (C `psy_partitions_t`).
#[derive(Debug, Clone)]
pub struct PsyPartitions {
    pub eb: [i32; PSY_NPART_MAX],
    pub max: [i32; PSY_NPART_MAX],
    pub eb_raw: [u64; PSY_NPART_MAX],
    pub shift: i32,
    pub unit: i32,
    pub idx: [i32; PSY_NPART_MAX],
    pub ecb: [i32; PSY_NPART_MAX],
    pub thr: [i32; PSY_NPART_MAX],
}

impl Default for PsyPartitions {
    fn default() -> Self {
        Self {
            eb: [0; PSY_NPART_MAX],
            max: [0; PSY_NPART_MAX],
            eb_raw: [0; PSY_NPART_MAX],
            shift: 0,
            unit: 0,
            idx: [0; PSY_NPART_MAX],
            ecb: [0; PSY_NPART_MAX],
            thr: [0; PSY_NPART_MAX],
        }
    }
}

/// A partition layout, long or short (C `psy_layout_t`); the slice
/// fields point into `psy_tables` and `psy_band_part`-style state
/// owned by the model (C pointers into tables).
#[derive(Debug, Clone, Default)]
pub struct PsyLayout {
    pub npart: i32,
    pub lines: i32,
    pub bands: i32,
    pub preecho: i32,
    pub log2_k: i32,
    pub start: &'static [i16],
    pub mld: &'static [i32],
    pub masking_lower: &'static [i32],
    pub spread_lo: &'static [u8],
    pub spread_hi: &'static [u8],
    pub spread: &'static [u32],
    pub spread_inverse: &'static [u32],
    pub band_part: &'static [i32],
    pub tonal_lines: &'static [i16],
    pub minval: &'static [i32],
    pub ath_part: &'static [i32],
}

/// Bands the noise allocation works on (C `psy_bands_t`).
#[derive(Debug, Clone)]
pub struct PsyBands {
    pub is_short: i32,
    pub count: i32,
    pub shaped: i32,
    pub lsf: i32,
    pub preflag: i32,
    pub log2_k: i32,
    pub edge: [i32; PSY_ALLOCATION_BANDS + 1],
    pub xmin: [i32; PSY_ALLOCATION_BANDS],
    pub en: [i32; PSY_ALLOCATION_BANDS],
    pub peak: [i32; PSY_ALLOCATION_BANDS],
}

impl Default for PsyBands {
    fn default() -> Self {
        Self {
            is_short: 0,
            count: 0,
            shaped: 0,
            lsf: 0,
            preflag: 0,
            log2_k: 0,
            edge: [0; PSY_ALLOCATION_BANDS + 1],
            xmin: [0; PSY_ALLOCATION_BANDS],
            en: [0; PSY_ALLOCATION_BANDS],
            peak: [0; PSY_ALLOCATION_BANDS],
        }
    }
}

/// Band quantisation step cache (C `psy_step_cache_t`).
#[derive(Debug, Clone)]
pub struct PsyStepCache {
    pub step: [[i32; PSY_STEP_SLOTS]; PSY_ALLOCATION_BANDS],
    pub max: [[i32; PSY_STEP_SLOTS]; PSY_ALLOCATION_BANDS],
    pub noise: [[i32; PSY_STEP_SLOTS]; PSY_ALLOCATION_BANDS],
    pub state: [[u8; PSY_STEP_SLOTS]; PSY_ALLOCATION_BANDS],
    pub ix: [[u16; 576]; PSY_STEP_SLOTS],
}

impl Default for PsyStepCache {
    fn default() -> Self {
        Self {
            step: [[0; PSY_STEP_SLOTS]; PSY_ALLOCATION_BANDS],
            max: [[0; PSY_STEP_SLOTS]; PSY_ALLOCATION_BANDS],
            noise: [[0; PSY_STEP_SLOTS]; PSY_ALLOCATION_BANDS],
            state: [[0; PSY_STEP_SLOTS]; PSY_ALLOCATION_BANDS],
            ix: [[0; 576]; PSY_STEP_SLOTS],
        }
    }
}

/// The psychoacoustic model state (C `psy_model_t`).
#[derive(Debug, Clone)]
pub struct PsyModel {
    pub rate: i32,
    pub npart: i32,
    pub channels: i32,
    pub adapt_ath: i32,
    pub row: Option<&'static PsyBitrateRow>,
    pub low_mono: i32,
    pub low_mono_adjust: [i32; 2],
    pub layout: [PsyLayout; 2],
    pub lowpass: i32,
    pub lowpass_long: [i32; 576],
    pub lowpass_short: [i32; 192],
    pub band_part: [i32; PSY_LONG_BANDS + 1],
    pub tonal_lines: [i16; PSY_NPART_MAX],
    pub tonal_lines_s: [i16; PSY_NPART_S_MAX],
    pub minval: [i32; PSY_NPART_MAX],
    pub ath_part: [i32; PSY_NPART_MAX],
    pub ath_band: [i32; PSY_LONG_BANDS],
    pub spread: [[u32; PSY_SPREAD_ROW]; PSY_NPART_MAX],
    pub spread_inverse: [u32; PSY_NPART_MAX],
    pub xmin_bands: i32,
    pub loudness_weight: [u32; 576],
    pub adjust_factor: i64,
    pub adjust_limit: i64,
    pub channel: [PsyChannel; PSY_CHANNELS],
    pub mid_side: [[[i32; 576]; 2]; 2],
    pub parts: [PsyPartitions; PSY_CHANNELS],
    pub en: [[[i32; PSY_LONG_BANDS]; PSY_CHANNELS]; 2],
    pub thm: [[[i32; PSY_LONG_BANDS]; PSY_CHANNELS]; 2],
    pub pe: [[i32; PSY_CHANNELS]; 2],
    pub energy: [[i32; PSY_CHANNELS]; 2],
    pub loudness: [[i32; 2]; 2],
    pub ms: i32,
    pub forced_short_period: i32,
    pub granule_index: i64,
    pub input: [[i16; PSY_INPUT_HISTORY + 2 * 576]; 2],
    pub last_peaks: [[i64; 2]; PSY_CHANNELS],
    pub last_window_sum: [i64; PSY_CHANNELS],
    pub next_slot0: [i32; PSY_CHANNELS],
    pub last_attacks: [i32; PSY_CHANNELS],
    pub is_short: [i32; 3],
    pub analysis_long: [[[i32; 576]; 2]; 2],
    pub previous_type: u32,
    pub short_lines: [[[[i32; 192]; 3]; 2]; 2],
    pub channel_s: [PsyChannel; PSY_CHANNELS],
    pub band_part_s: [i32; PSY_SHORT_BANDS + 1],
    pub minval_s: [i32; PSY_NPART_S_MAX],
    pub ath_part_s: [i32; PSY_NPART_S_MAX],
    pub spread_s: [[u32; PSY_SPREAD_ROW]; PSY_NPART_S_MAX],
    pub spread_inverse_s: [u32; PSY_NPART_S_MAX],
    pub ath_band_s: [i32; PSY_SHORT_BANDS],
    pub xmin_bands_s: i32,
    pub bands: PsyBands,
    pub steps: PsyStepCache,
    pub region_sums: [[crate::types40::ShineRegionBits; 23]; 17],
    pub en_s: [[[[i32; PSY_SHORT_BANDS]; 3]; PSY_CHANNELS]; 2],
    pub thm_s: [[[[i32; PSY_SHORT_BANDS]; 3]; PSY_CHANNELS]; 2],
    pub last_thm_s: [[[i32; 3]; PSY_SHORT_BANDS]; PSY_CHANNELS],
    pub have_last_thm_s: i32,
    pub pulse: [[[i32; 3]; PSY_CHANNELS]; 3],
    pub next_pulse0: [i32; PSY_CHANNELS],
    pub previous_slot2: [i32; PSY_CHANNELS],
    pub short_used: [i32; 2],
    pub xmin_s: [[[[i32; PSY_SHORT_BANDS]; 3]; 2]; 2],
    pub was_short: i32,
    pub attacks: [[[i32; 4]; PSY_CHANNELS]; 3],
    pub pe_history: [i64; PSY_PE_HISTORY],
    pub pe_filter: i64,
    pub granule_bits: [i32; 2],
    pub reservoir: [i32; 2],
    pub xmin: [[[i32; PSY_LONG_BANDS]; 2]; 2],
    pub last_step: [i32; 2],
}

impl Default for PsyModel {
    fn default() -> Self {
        Self {
            rate: 0,
            npart: 0,
            channels: 0,
            adapt_ath: 0,
            row: None,
            low_mono: 0,
            low_mono_adjust: [0; 2],
            layout: [PsyLayout::default(), PsyLayout::default()],
            lowpass: 0,
            lowpass_long: [0; 576],
            lowpass_short: [0; 192],
            band_part: [0; PSY_LONG_BANDS + 1],
            tonal_lines: [0; PSY_NPART_MAX],
            tonal_lines_s: [0; PSY_NPART_S_MAX],
            minval: [0; PSY_NPART_MAX],
            ath_part: [0; PSY_NPART_MAX],
            ath_band: [0; PSY_LONG_BANDS],
            spread: [[0; PSY_SPREAD_ROW]; PSY_NPART_MAX],
            spread_inverse: [0; PSY_NPART_MAX],
            xmin_bands: 0,
            loudness_weight: [0; 576],
            adjust_factor: 0,
            adjust_limit: 0,
            channel: std::array::from_fn(|_| PsyChannel::default()),
            mid_side: [[[0; 576]; 2]; 2],
            parts: std::array::from_fn(|_| PsyPartitions::default()),
            en: Default::default(),
            thm: Default::default(),
            pe: Default::default(),
            energy: Default::default(),
            loudness: Default::default(),
            ms: 0,
            forced_short_period: 0,
            granule_index: 0,
            input: [[0; PSY_INPUT_HISTORY + 2 * 576]; 2],
            last_peaks: Default::default(),
            last_window_sum: Default::default(),
            next_slot0: Default::default(),
            last_attacks: Default::default(),
            is_short: [0; 3],
            analysis_long: [[[0; 576]; 2]; 2],
            previous_type: 0,
            short_lines: [[[[0; 192]; 3]; 2]; 2],
            channel_s: std::array::from_fn(|_| PsyChannel::default()),
            band_part_s: [0; PSY_SHORT_BANDS + 1],
            minval_s: [0; PSY_NPART_S_MAX],
            ath_part_s: [0; PSY_NPART_S_MAX],
            spread_s: [[0; PSY_SPREAD_ROW]; PSY_NPART_S_MAX],
            spread_inverse_s: [0; PSY_NPART_S_MAX],
            ath_band_s: [0; PSY_SHORT_BANDS],
            xmin_bands_s: 0,
            bands: Default::default(),
            steps: Default::default(),
            region_sums: Default::default(),
            en_s: Default::default(),
            thm_s: Default::default(),
            last_thm_s: Default::default(),
            have_last_thm_s: 0,
            pulse: Default::default(),
            next_pulse0: Default::default(),
            previous_slot2: Default::default(),
            short_used: Default::default(),
            xmin_s: Default::default(),
            was_short: 0,
            attacks: Default::default(),
            pe_history: Default::default(),
            pe_filter: 0,
            granule_bits: Default::default(),
            reservoir: Default::default(),
            xmin: Default::default(),
            last_step: Default::default(),
        }
    }
}

/// Allocate the model of an encoder, or leave `config.psy` None at
/// quality 0. Returns -1 on failure (C `shine_psy_initialise`).
/// TODO(psy): layout/table setup per stream in the psy phase.
pub fn shine_psy_initialise(config: &mut ShineGlobalConfig40) -> i32 {
    if config.quality == 0 {
        config.psy = None;
        return 0;
    }
    let model = PsyModel {
        rate: config.mpeg.samplerate_index,
        ..Default::default()
    };
    config.psy = Some(Box::new(model));
    0
}

/// Set block types from the frame's input (C `shine_psy_block_types`).
/// TODO(psy): attack detection in the psy phase; passthrough for now.
pub fn shine_psy_block_types(_config: &mut ShineGlobalConfig40, stride: i32) -> i32 {
    stride
}

/// Lowpass cutoff in Hz for a bitrate, 0 for none (C
/// `shine_psy_cutoff`). TODO(psy): bandwidth tables in the psy phase.
pub fn shine_psy_cutoff(_bitrate: i32, _channels: i32, _joint: bool) -> i32 {
    0
}

/// Apply the lowpass gains to a granule's long lines and short
/// windows (C `shine_psy_lowpass`, gains passed explicitly so the
/// caller can split borrows). TODO(psy): real gains in the psy phase.
pub fn shine_psy_lowpass_lines(
    _lowpass_long: &[i32; 576],
    _lowpass_short: &[i32; 192],
    _has_lowpass: bool,
    _long_lines: &mut [i32],
    _short_lines: Option<&mut [[i32; 192]; 3]>,
) {
}

/// Per-granule bit budget from perceptual entropy (C
/// `shine_psy_granule_bits`). TODO(psy).
pub fn shine_psy_granule_bits(_config: &mut ShineGlobalConfig40, _gr: i32) {}

/// One channel's share of the granule bits (C
/// `shine_psy_channel_bits`). TODO(psy).
pub fn shine_psy_channel_bits(_config: &ShineGlobalConfig40, _gr: i32, _ch: i32) -> i32 {
    0
}

/// The noise allocation of the model (C `shine_psy_allocate`).
/// TODO(psy).
pub fn shine_psy_allocate(
    _config: &mut ShineGlobalConfig40,
    _ix: *mut i32,
    _gr: i32,
    _ch: i32,
    _max_bits: i32,
) -> i32 {
    0
}

/// Runs the model on the frame's MDCT (C `shine_psy_frame`).
/// TODO(psy).
pub fn shine_psy_frame(_config: &mut ShineGlobalConfig40) {}
