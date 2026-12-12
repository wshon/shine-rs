//! Encoder handle and frame orchestration (Shine 4.0 `layer3.c`).
//!
//! The public config mirrors C `shine_config_t`; the handle owns
//! the `shine_global_flags` state (C `shine_t`).

use crate::bitstream40::{Bitstream, BUFFER_SIZE, SLOT_QUEUE};
use crate::info40::shine_info_crc;
use crate::l3bitstream40::shine_format_bitstream;
use crate::l3loop40::{shine_iteration_loop, shine_quantize_initialise};
use crate::mdct40::shine_mdct_sub;
use crate::psy::{shine_psy_block_types, shine_psy_frame, shine_psy_initialise, PSY_LOOKAHEAD};
use crate::resample::{shine_resample, shine_resample_bound, shine_resampler_open, RESAMPLE_ZEROS};
use crate::tables40::{SHINE_BITRATES, SHINE_SAMPLERATES};
use crate::types40::{PrivWave, ShineGlobalConfig40, GRANULE_SIZE, LAYER_III, MAX_CHANNELS};

/// MPEG version enum values (C `enum shine_mpeg_version`).
pub const SHINE_MPEG_I: i32 = 3;
pub const SHINE_MPEG_II: i32 = 2;
pub const SHINE_MPEG_25: i32 = 0;
/// Channel mode enum values (C `enum shine_mode`).
pub const SHINE_STEREO: i32 = 0;
pub const SHINE_JOINT_STEREO: i32 = 1;
pub const SHINE_DUAL_CHANNEL: i32 = 2;
pub const SHINE_MONO: i32 = 3;
/// Emphasis enum values (C `enum shine_emphasis`).
pub const SHINE_EMPHASIS_NONE: i32 = 0;
pub const SHINE_EMPHASIS_50_15: i32 = 1;
pub const SHINE_EMPHASIS_CCITT: i32 = 3;
/// Highest quality level.
pub const SHINE_QUALITY_MAX: i32 = 1;
/// Analysis filterbank delay: polyphase 240 + MDCT 288.
pub const SHINE_ENCODER_DELAY: i32 = 528;
const MP3_DECODER_DELAY: i32 = 529;

/// Input PCM description (C `shine_wave_t`).
#[derive(Debug, Clone, Copy, Default)]
pub struct ShineWave {
    pub channels: i32,
    pub samplerate: i32,
}

/// Output description (C `shine_mpeg_t`).
#[derive(Debug, Clone, Copy)]
pub struct ShineMpeg {
    pub mode: i32,
    pub bitrate: i32,
    pub emphasis: i32,
    pub copyright: i32,
    pub original: i32,
    pub quality: i32,
}

impl Default for ShineMpeg {
    fn default() -> Self {
        Self {
            mode: SHINE_STEREO,
            bitrate: 128,
            emphasis: SHINE_EMPHASIS_NONE,
            copyright: 0,
            original: 1,
            quality: 1,
        }
    }
}

/// Encoder configuration (C `shine_config_t`).
#[derive(Debug, Clone, Copy, Default)]
pub struct ShineConfig {
    pub wave: ShineWave,
    pub mpeg: ShineMpeg,
}

/// The encoder handle (C `shine_t`).
#[derive(Debug)]
pub struct ShineEncoder40 {
    config: Box<ShineGlobalConfig40>,
}

const GRANULES_PER_FRAME: [i32; 4] = [1, -1, 1, 2];

/// Fill in default mpeg values (C `shine_set_config_mpeg_defaults`).
pub fn shine_set_config_mpeg_defaults(mpeg: &mut ShineMpeg) {
    *mpeg = ShineMpeg::default();
}

/// MPEG version for a samplerate index (C `shine_mpeg_version`).
pub fn shine_mpeg_version(samplerate_index: i32) -> i32 {
    if samplerate_index < 3 {
        SHINE_MPEG_I
    } else if samplerate_index < 6 {
        SHINE_MPEG_II
    } else {
        SHINE_MPEG_25
    }
}

/// Index of a samplerate, or -1 (C `shine_find_samplerate_index`).
pub fn shine_find_samplerate_index(samplerate: i32) -> i32 {
    for (i, &r) in SHINE_SAMPLERATES.iter().enumerate() {
        if samplerate == r {
            return i as i32;
        }
    }
    -1
}

/// Index of a bitrate at an MPEG version, or -1 (C
/// `shine_find_bitrate_index`).
pub fn shine_find_bitrate_index(bitrate: i32, mpeg_version: i32) -> i32 {
    for (i, row) in SHINE_BITRATES.iter().enumerate() {
        if bitrate == row[mpeg_version as usize] {
            return i as i32;
        }
    }
    -1
}

/// Check a rate/bitrate pair; returns the MPEG version or -1 (C
/// `shine_check_config`).
pub fn shine_check_config(samplerate: i32, bitrate: i32) -> i32 {
    let samplerate_index = shine_find_samplerate_index(samplerate);
    if samplerate_index < 0 {
        return -1;
    }
    let mpeg_version = shine_mpeg_version(samplerate_index);
    if shine_find_bitrate_index(bitrate, mpeg_version) < 0 {
        return -1;
    }
    mpeg_version
}

fn frame_samples(config: &ShineGlobalConfig40) -> i32 {
    config.mpeg.granules_per_frame * GRANULE_SIZE as i32
}

/// Samples per pass for a config (C `shine_samples_per_pass`).
pub fn shine_samples_per_pass_config(config: &ShineGlobalConfig40) -> i32 {
    if config.resampler.is_some() {
        config.input_samples
    } else {
        frame_samples(config)
    }
}

/// The samplerate a stream of this configuration is best encoded
/// at (C `shine_recommended_samplerate`).
pub fn shine_recommended_samplerate(config: &ShineConfig) -> i32 {
    if config.mpeg.quality < 1 {
        return config.wave.samplerate;
    }
    crate::resample::shine_resample_rate(
        config.wave.samplerate,
        config.mpeg.bitrate,
        crate::psy::shine_psy_cutoff(
            config.mpeg.bitrate,
            config.wave.channels,
            config.mpeg.mode == SHINE_JOINT_STEREO,
        ),
    )
}

/// Set up the conversion from `input_rate` when it is not the
/// encoding rate. Returns -1 on failure (C `resampling_initialise`).
fn resampling_initialise(config: &mut ShineGlobalConfig40, input_rate: i32) -> i32 {
    if input_rate == config.wave.samplerate {
        return 0;
    }
    // A pass is a frame at the input rate, as without conversion.
    let idx = shine_find_samplerate_index(input_rate);
    config.input_samples =
        GRANULES_PER_FRAME[shine_mpeg_version(idx) as usize] * GRANULE_SIZE as i32;
    match shine_resampler_open(input_rate, config.wave.samplerate, config.wave.channels) {
        Some(r) => config.resampler = Some(r),
        None => return -1,
    }
    let bound = {
        let r = config.resampler.as_ref().unwrap();
        shine_resample_bound(r, config.input_samples)
    };
    config.resampled_capacity = frame_samples(config) + bound;
    for ch in 0..config.wave.channels as usize {
        config.resampled[ch] = vec![0; config.resampled_capacity.max(0) as usize];
    }
    0
}

fn resampling_close(config: &mut ShineGlobalConfig40) {
    if config.resampler.is_some() {
        for ch in 0..config.wave.channels as usize {
            config.resampled[ch].clear();
            config.resampled[ch].shrink_to_fit();
        }
    }
    config.resampler = None;
}

/// Open an encoder at the input's samplerate (C `shine_initialise`).
pub fn shine_initialise(pub_config: &ShineConfig) -> Option<ShineEncoder40> {
    shine_initialise_at(pub_config, pub_config.wave.samplerate)
}

/// Open an encoder, optionally converting down to `samplerate`
/// (C `shine_initialise_at`). None on an invalid configuration.
pub fn shine_initialise_at(pub_config: &ShineConfig, samplerate: i32) -> Option<ShineEncoder40> {
    shine_initialise_at_kernels(pub_config, samplerate, None)
}

/// Open an encoder at `samplerate` with an explicit kernel set
/// (`"avx2"` / `"plain"` / `"fearless"`; None selects by the
/// `SHINE_KERNELS` environment variable, else the best set the
/// processor supports). None on an invalid configuration or set.
pub fn shine_initialise_at_kernels(
    pub_config: &ShineConfig,
    samplerate: i32,
    kernels: Option<&str>,
) -> Option<ShineEncoder40> {
    let kernel_set = crate::kernels::shine_kernels_select(kernels)?;
    if shine_check_config(pub_config.wave.samplerate, pub_config.mpeg.bitrate) < 0
        || shine_check_config(samplerate, pub_config.mpeg.bitrate) < 0
        || samplerate > pub_config.wave.samplerate
    {
        return None;
    }
    // The mode in the header must describe the same channel count.
    if pub_config.wave.channels < 1
        || pub_config.wave.channels > 2
        || !(0..=3).contains(&pub_config.mpeg.mode)
        || (pub_config.wave.channels == 1) != (pub_config.mpeg.mode == SHINE_MONO)
    {
        return None;
    }

    let mut config = Box::new(ShineGlobalConfig40::default());
    config.wave = PrivWave {
        channels: pub_config.wave.channels,
        samplerate,
    };
    config.input_rate = pub_config.wave.samplerate;
    config.mpeg.mode = pub_config.mpeg.mode;
    config.mpeg.bitrate = pub_config.mpeg.bitrate;
    config.mpeg.emphasis = pub_config.mpeg.emphasis;
    config.mpeg.copyright = pub_config.mpeg.copyright;
    config.mpeg.original = pub_config.mpeg.original;
    config.quality = pub_config.mpeg.quality.clamp(0, SHINE_QUALITY_MAX);
    config.kernels = kernel_set;

    config.resv_max = 0;
    config.resv_size = 0;
    config.mpeg.layer = LAYER_III as i32;
    config.mpeg.crc = 0;
    config.mpeg.ext = 0;
    config.mpeg.mode_ext = 0;
    config.mpeg.bits_per_slot = 8;

    config.mpeg.samplerate_index = shine_find_samplerate_index(config.wave.samplerate);
    config.mpeg.version = shine_mpeg_version(config.mpeg.samplerate_index);
    config.mpeg.bitrate_index = shine_find_bitrate_index(config.mpeg.bitrate, config.mpeg.version);
    config.mpeg.granules_per_frame = GRANULES_PER_FRAME[config.mpeg.version as usize];

    // Integer arithmetic: floating point yields 215.999... instead
    // of 216 slots for e.g. 8 kHz at 24 kbps.
    let slots_numerator = config.mpeg.granules_per_frame as i64
        * GRANULE_SIZE as i64
        * 1000
        * config.mpeg.bitrate as i64
        / config.mpeg.bits_per_slot as i64;
    config.mpeg.whole_slots_per_frame = (slots_numerator / config.wave.samplerate as i64) as i32;
    config.mpeg.frac_slots_per_frame = slots_numerator % config.wave.samplerate as i64;
    config.mpeg.slot_lag = -config.mpeg.frac_slots_per_frame;

    shine_quantize_initialise(&mut config);

    if shine_psy_initialise(&mut config) < 0 {
        return None;
    }
    if resampling_initialise(&mut config, pub_config.wave.samplerate) < 0 {
        return None;
    }
    config.bs = Bitstream::new(BUFFER_SIZE as i32);
    config.side_info = Default::default();

    if config.mpeg.granules_per_frame == 2 {
        // MPEG 1
        config.sideinfo_len = 8 * if config.wave.channels == 1 {
            4 + 17
        } else {
            4 + 32
        };
    } else {
        config.sideinfo_len = 8 * if config.wave.channels == 1 {
            4 + 9
        } else {
            4 + 17
        };
    }
    Some(ShineEncoder40 { config })
}

fn take_frames(config: &mut ShineGlobalConfig40, end: bool) -> (&[u8], i32) {
    let (data, written) = config.stream.take(end);
    if written > 0 {
        // `data` borrows config.stream; music_crc is a disjoint field.
        config.music_crc = shine_info_crc(config.music_crc, data);
    }
    config.flushed |= end as i32;
    // Re-borrow the returned range after the CRC update.
    let stream = &config.stream;
    let start = (stream.returned - written.max(0)) as usize;
    let stop = stream.returned as usize;
    (&stream.data[start..stop], written)
}

fn take_data(config: &mut ShineGlobalConfig40) -> (&[u8], i32) {
    config.passes += 1;
    take_frames(config, false)
}

fn encode_frame(
    config: &mut ShineGlobalConfig40,
    stride_in: i32,
    bufs: &mut [&[i16]; MAX_CHANNELS],
) {
    let mut stride = stride_in;
    if config.mpeg.frac_slots_per_frame != 0 {
        config.mpeg.padding = (config.mpeg.slot_lag
            <= config.mpeg.frac_slots_per_frame - config.wave.samplerate as i64)
            as i32;
        config.mpeg.slot_lag += config.mpeg.padding as i64 * config.wave.samplerate as i64
            - config.mpeg.frac_slots_per_frame;
    }
    config.mpeg.bits_per_frame = 8 * (config.mpeg.whole_slots_per_frame + config.mpeg.padding);
    config.mean_bits =
        (config.mpeg.bits_per_frame - config.sideinfo_len) / config.mpeg.granules_per_frame;

    // Quality 0 has no reservoir.
    if config.psy.is_some() {
        let field = if config.mpeg.granules_per_frame == 2 {
            511
        } else {
            255
        };
        let capacity = config.mpeg.bits_per_frame - config.sideinfo_len;
        // The next frame draws from the reservoir, and may be padded.
        let longest = 8
            * (config.mpeg.whole_slots_per_frame + (config.mpeg.frac_slots_per_frame != 0) as i32);
        let mut limit = (8 * field).min(7680 - longest);
        limit = limit.min((SLOT_QUEUE as i32 - 2) * capacity);
        config.resv_max = if limit > 0 { limit & !7 } else { 0 };
    }

    if config.psy.is_some() {
        stride = shine_psy_block_types(config, stride, bufs);
    }
    // The subband reads the deinterleaved history the psy model
    // just filled, lent in place: MdctParts borrows the config
    // fields disjointly, so no copy is needed.
    let mut parts = crate::mdct40::MdctParts {
        channels: config.wave.channels,
        granules: config.mpeg.granules_per_frame,
        kernels: config.kernels,
        samplerate_index: config.mpeg.samplerate_index,
        side_info: &config.side_info,
        subband_x: &mut config.subband.x,
        l3_sb_sample: &mut config.l3_sb_sample,
        mdct_freq: &mut config.mdct_freq,
        psy: None,
    };
    if config.psy.is_some() {
        let off = crate::psy::PSY_INPUT_HISTORY - PSY_LOOKAHEAD;
        let psy = config.psy.as_deref_mut().expect("psy model present");
        let mut psy_bufs: [&[i16]; MAX_CHANNELS] = [&psy.input[0][off..], &psy.input[1][off..]];
        parts.psy = Some(crate::mdct40::PsySpectra {
            analysis_long: &mut psy.analysis_long,
            short_lines: &mut psy.short_lines,
            lowpass_long: &psy.lowpass_long,
            lowpass_short: &psy.lowpass_short,
            lowpass: psy.lowpass,
        });
        shine_mdct_sub(&mut parts, stride, &mut psy_bufs);
    } else {
        shine_mdct_sub(&mut parts, stride, bufs);
    }

    if config.psy.is_some() {
        shine_psy_frame(config);
    }

    config.side_info.main_data_begin = (config.resv_size / 8) as u32;
    shine_iteration_loop(config);

    // Write the frame, then lay it out in the stream.
    shine_format_bitstream(config);
    config.bs.flush();
    let header_bytes = config.sideinfo_len / 8;
    let main_bytes = config.bs.data_position - header_bytes;
    let slot_bytes = config.mpeg.bits_per_frame / 8;
    let laid_out = {
        let frame = &config.bs.data[..config.bs.data_position.max(0) as usize];
        config
            .stream
            .stream_frame(frame, header_bytes, main_bytes, slot_bytes)
    };
    if laid_out >= 0 {
        config.frames += 1;
        config.bytes += slot_bytes as i64;
    }
    config.bs.data_position = 0;
}

/// Converts `count` samples per channel and encodes the frames
/// they complete (C `encode_resampled`).
///
/// `data[ch]` holds `count` stride-spaced samples per channel.
fn encode_resampled(config: &mut ShineGlobalConfig40, data: &[&[i16]], stride: i32, count: i32) {
    let samples = frame_samples(config);
    let channels = config.wave.channels as usize;
    let mut resampled = std::mem::take(&mut config.resampled);
    {
        let bound = shine_resample_bound(config.resampler.as_deref().unwrap(), count);
        let need = (config.resampled_count + bound).max(0) as usize;
        for buf in &mut resampled[..channels] {
            if buf.len() < need {
                buf.resize(need, 0);
            }
        }
    }
    let produced = {
        let r = config.resampler.as_deref_mut().unwrap();
        let mut outputs: [&mut [i16]; MAX_CHANNELS] = [&mut [], &mut []];
        let mut it = resampled.iter_mut();
        outputs[0] = &mut it.next().unwrap()[config.resampled_count as usize..];
        if channels == 2 {
            outputs[1] = &mut it.next().unwrap()[config.resampled_count as usize..];
        }
        shine_resample(r, data, stride, count, &mut outputs[..channels])
    };
    config.resampled_count += produced;
    let mut start = 0i32;
    while config.resampled_count - start >= samples {
        let mut bufs: [&[i16]; MAX_CHANNELS] = [&[], &[]];
        for ch in 0..channels {
            bufs[ch] = &resampled[ch][start as usize..];
        }
        encode_frame(config, 1, &mut bufs);
        start += samples;
    }
    config.resampled_count -= start;
    if start > 0 {
        for buf in &mut resampled[..channels] {
            buf.copy_within(
                start as usize..start as usize + config.resampled_count.max(0) as usize,
                0,
            );
        }
    }
    config.resampled = resampled;
}

impl ShineEncoder40 {
    /// Samples expected per encode call, per channel.
    pub fn shine_samples_per_pass(&self) -> i32 {
        shine_samples_per_pass_config(&self.config)
    }

    /// Samplerate of the encoded stream.
    pub fn shine_samplerate(&self) -> i32 {
        self.config.wave.samplerate
    }

    /// Name of the kernel set in use ("avx2" or "plain").
    pub fn shine_kernels(&self) -> &'static str {
        crate::kernels::shine_kernels_name(self.config.kernels)
    }

    /// Encoder delay in samples at the stream's samplerate.
    pub fn shine_encoder_delay(&self) -> i32 {
        encoder_delay(self.config.as_ref())
    }

    /// Encode per-channel sample buffers (C `shine_encode_buffer`).
    /// Each slice must hold at least `input_samples` samples (the
    /// call panics otherwise).
    /// Returns the completed frames and their byte count (-1 once
    /// the encoder has failed). The slice is valid until the next
    /// call on this encoder.
    pub fn shine_encode_buffer<'a>(&'a mut self, data: &[&[i16]]) -> (&'a [u8], i32) {
        let config = &mut self.config;
        let n = config.input_samples.max(0) as usize;
        let mut bufs: [&[i16]; MAX_CHANNELS] = [
            &data[0][..n],
            if config.wave.channels == 2 {
                &data[1][..n]
            } else {
                &[]
            },
        ];
        if config.resampler.is_some() {
            encode_resampled(
                config,
                &bufs[..config.wave.channels as usize],
                1,
                config.input_samples,
            );
            return take_data(config);
        }
        encode_frame(config, 1, &mut bufs);
        take_data(config)
    }

    /// Encode interleaved samples (C
    /// `shine_encode_buffer_interleaved`). `data` must hold at
    /// least one pass (`shine_samples_per_pass` per channel);
    /// exactly one pass is consumed per call, shorter input
    /// panics, as in the C.
    pub fn shine_encode_buffer_interleaved<'a>(&'a mut self, data: &[i16]) -> (&'a [u8], i32) {
        let config = &mut self.config;
        let mut bufs: [&[i16]; MAX_CHANNELS] = [data, &[]];
        if config.wave.channels == 2 {
            bufs[1] = &data[1..];
        }
        if config.resampler.is_some() {
            encode_resampled(
                config,
                &bufs[..config.wave.channels as usize],
                config.wave.channels,
                config.input_samples,
            );
            return take_data(config);
        }
        let stride = config.wave.channels;
        encode_frame(config, stride, &mut bufs);
        take_data(config)
    }

    /// Drain the encoder (C `shine_flush`): encodes silence until
    /// the last input sample has passed through.
    pub fn shine_flush(&mut self) -> (&[u8], i32) {
        static SILENCE: [i16; 2 * 2 * GRANULE_SIZE] = [0; 2 * 2 * GRANULE_SIZE];
        let config = &mut self.config;
        if config.flushed != 0 {
            return take_frames(config, true);
        }
        let spp = shine_samples_per_pass_config(config);
        if config.resampler.is_some() {
            flush_resampled(config, encoder_delay(config) + MP3_DECODER_DELAY);
            return take_frames(config, true);
        }
        let frames = (encoder_delay(config) + MP3_DECODER_DELAY + spp - 1) / spp;
        for _ in 0..frames {
            let mut bufs: [&[i16]; MAX_CHANNELS] = [&SILENCE[..], &[]];
            if config.wave.channels == 2 {
                bufs[1] = &SILENCE[1..];
            }
            let stride = config.wave.channels;
            encode_frame(config, stride, &mut bufs);
        }
        take_frames(config, true)
    }

    /// Write the Info frame and return it (C `shine_info_frame`).
    /// The slice is valid until the next call on this encoder.
    pub fn shine_info_frame(&mut self, format: Option<&str>, samples: i64) -> &[u8] {
        let n = crate::info40::shine_info_frame(&mut self.config, format, samples);
        &self.config.info_frame[..n.max(0) as usize]
    }

    /// Free the encoder (C `shine_close`); dropping also works.
    pub fn shine_close(mut self) {
        resampling_close(&mut self.config);
    }
}

/// Encoder delay from a config (C `shine_encoder_delay`).
pub fn encoder_delay(config: &ShineGlobalConfig40) -> i32 {
    SHINE_ENCODER_DELAY
        + if config.psy.is_some() {
            PSY_LOOKAHEAD as i32
        } else {
            0
        }
        + if config.resampler.is_some() {
            RESAMPLE_ZEROS
        } else {
            0
        }
}

/// Converts silence until `pending` more samples at the encoding
/// rate are in frames (C `flush_resampled`).
fn flush_resampled(config: &mut ShineGlobalConfig40, pending_in: i32) {
    static SILENCE: [i16; 2 * GRANULE_SIZE] = [0; 2 * GRANULE_SIZE];
    let samples = frame_samples(config);
    let channels = config.wave.channels as usize;
    let pending = pending_in + config.resampled_count;
    let mut frames = (pending + samples - 1) / samples;
    let mut resampled = std::mem::take(&mut config.resampled);
    while frames > 0 {
        let before = config.resampled_count as usize;
        let bound =
            shine_resample_bound(config.resampler.as_deref().unwrap(), config.input_samples);
        let need = (config.resampled_count + bound).max(0) as usize;
        for buf in &mut resampled[..channels] {
            if buf.len() < need {
                buf.resize(need, 0);
            }
        }
        let inputs: [&[i16]; MAX_CHANNELS] = [&SILENCE[..], &SILENCE[..]];
        let produced = {
            let r = config.resampler.as_deref_mut().unwrap();
            let mut outputs: [&mut [i16]; MAX_CHANNELS] = [&mut [], &mut []];
            let mut it = resampled.iter_mut();
            outputs[0] = &mut it.next().unwrap()[before..];
            if channels == 2 {
                outputs[1] = &mut it.next().unwrap()[before..];
            }
            shine_resample(
                r,
                &inputs[..channels],
                1,
                config.input_samples,
                &mut outputs[..channels],
            )
        };
        config.resampled_count += produced;
        while frames > 0 && config.resampled_count >= samples {
            let mut bufs: [&[i16]; MAX_CHANNELS] = [&[], &[]];
            for ch in 0..channels {
                bufs[ch] = &resampled[ch][..];
            }
            encode_frame(config, 1, &mut bufs);
            config.resampled_count -= samples;
            if samples > 0 {
                for buf in &mut resampled[..channels] {
                    buf.copy_within(
                        samples as usize..samples as usize + config.resampled_count.max(0) as usize,
                        0,
                    );
                }
            }
            frames -= 1;
        }
    }
    config.resampled = resampled;
}
