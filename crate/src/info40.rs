//! The Info frame in the LAME format (Shine 4.0 `info.c`): a Xing
//! header with LAME's extension in a silent frame before the audio.
//! Decoders take the encoder delay and end padding from it.

use crate::resample::RESAMPLE_ZEROS;
use crate::tables40::SHINE_BITRATES;
use crate::types40::{ShineGlobalConfig40, GRANULE_SIZE, LAYER_III};

const XING_FRAMES: u32 = 0x1;
const XING_BYTES: u32 = 0x2;
const XING_TOC: u32 = 0x4;
const TOC_ENTRIES: i64 = 100;
/// "Info", flags, frame count, byte count, seek table.
const XING_BYTES_WITH_FIELDS: i32 = 4 + 4 + 4 + 4 + TOC_ENTRIES as i32;
const LAME_EXTENSION_BYTES: i32 = 36;
const FORMAT_NAME_BYTES: usize = 9;
const LAME_FIELD_MAX: i64 = 4095;

/// Updates a CRC-16 (polynomial 0x8005, reflected) with `data`
/// (C `shine_info_crc`).
pub fn shine_info_crc(mut crc: u16, data: &[u8]) -> u16 {
    for &b in data {
        crc ^= b as u16;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xa001
            } else {
                crc >> 1
            };
        }
    }
    crc
}

fn put_be(out: &mut [u8], mut pos: usize, value: u64, bytes: i32) -> usize {
    for i in (0..bytes).rev() {
        out[pos] = (value >> (8 * i)) as u8;
        pos += 1;
    }
    pos
}

fn frame_bytes(config: &ShineGlobalConfig40, bitrate_index: i32) -> i32 {
    config.mpeg.granules_per_frame
        * 72000
        * SHINE_BITRATES[bitrate_index as usize][config.mpeg.version as usize]
        / config.wave.samplerate
}

/// The stream's bitrate, or the lowest above it whose frame holds
/// the tag: low bitrates have frames shorter than it.
fn info_bitrate_index(config: &ShineGlobalConfig40) -> i32 {
    let needed = config.sideinfo_len / 8 + XING_BYTES_WITH_FIELDS + LAME_EXTENSION_BYTES;
    let mut index = config.mpeg.bitrate_index;
    while index < 14
        && frame_bytes(config, index) < needed
        && SHINE_BITRATES[(index + 1) as usize][config.mpeg.version as usize] > 0
    {
        index += 1;
    }
    index
}

fn clamp_field(value: i64) -> i64 {
    value.clamp(0, LAME_FIELD_MAX)
}

/// Samples per channel at the encoding rate that `samples` input
/// samples convert to.
fn encoded_samples(config: &ShineGlobalConfig40, samples: i64) -> i64 {
    if config.input_rate == config.wave.samplerate {
        return samples;
    }
    (samples * config.wave.samplerate as i64 + config.input_rate as i64 / 2)
        / config.input_rate as i64
}

/// Encoder delay, mirroring `shine_encoder_delay` (kept here to
/// avoid a module cycle; the formula is 528 + psy lookahead +
/// resampler zeros).
fn encoder_delay(config: &ShineGlobalConfig40) -> i64 {
    528 + if config.psy.is_some() {
        crate::psy::PSY_LOOKAHEAD as i64
    } else {
        0
    } + if config.resampler.is_some() {
        RESAMPLE_ZEROS as i64
    } else {
        0
    }
}

/// Write the Info frame into `config.info_frame` and return its
/// size in bytes (C `shine_info_frame`, minus the returned pointer).
pub fn shine_info_frame(
    config: &mut ShineGlobalConfig40,
    format: Option<&str>,
    samples_in: i64,
) -> i32 {
    let index = info_bitrate_index(config);
    let size = frame_bytes(config, index);
    let frame_samples = config.mpeg.granules_per_frame as i64 * GRANULE_SIZE as i64;
    let delay = encoder_delay(config);
    let complete = config.flushed != 0;
    let mut samples = samples_in;
    let mut padding: i64 = 0;
    if samples <= 0 {
        samples = config.passes * crate::encoder40::shine_samples_per_pass_config(config) as i64;
    }
    if complete {
        padding = config.frames * frame_samples - delay - encoded_samples(config, samples);
    }

    let frame = &mut config.info_frame;
    frame[..size as usize].fill(0);
    frame[0] = 0xff;
    frame[1] = 0xe0 | ((config.mpeg.version as u8) << 3) | ((LAYER_III as u8) << 1) | 1;
    frame[2] = ((index as u8) << 4) | (((config.mpeg.samplerate_index % 3) as u8) << 2);
    frame[3] = ((config.mpeg.mode as u8) << 6)
        | ((config.mpeg.copyright as u8) << 3)
        | ((config.mpeg.original as u8) << 2)
        | (config.mpeg.emphasis as u8);

    // Zero side information: the frame decodes as silence.
    let mut out = (config.sideinfo_len / 8) as usize;
    frame[out..out + 4].copy_from_slice(b"Info");
    out += 4;
    let flags = if complete {
        XING_FRAMES | XING_BYTES | XING_TOC
    } else {
        0
    };
    out = put_be(frame, out, flags as u64, 4);
    if complete {
        out = put_be(frame, out, config.frames as u64, 4);
        out = put_be(frame, out, (config.bytes + size as i64) as u64, 4);
        // A constant bitrate: byte offsets are proportional to time.
        for i in 0..TOC_ENTRIES {
            frame[out] = (i * 256 / TOC_ENTRIES) as u8;
            out += 1;
        }
    }

    let format = format.unwrap_or("LAME");
    let name = format.as_bytes();
    let n = name.len().min(FORMAT_NAME_BYTES);
    frame[out..out + n].copy_from_slice(&name[..n]);
    out += FORMAT_NAME_BYTES;
    frame[out] = 0x01; // tag revision 0, constant bitrate
    out += 1;
    out += 1 + 4 + 2 + 2 + 1; // lowpass, peak, two gains, flags: unknown
    frame[out] = if config.mpeg.bitrate > 255 {
        255
    } else {
        config.mpeg.bitrate as u8
    };
    out += 1;
    out = put_be(
        frame,
        out,
        ((clamp_field(delay) << 12) | clamp_field(padding)) as u64,
        3,
    );
    out += 1 + 1 + 2; // misc, MP3 gain, preset: none
    let bytes_field = if complete {
        (config.bytes + size as i64) as u64
    } else {
        0
    };
    out = put_be(frame, out, bytes_field, 4);
    out = put_be(
        frame,
        out,
        if complete { config.music_crc as u64 } else { 0 },
        2,
    );
    let crc = shine_info_crc(0, &frame[..out]);
    put_be(frame, out, crc as u64, 2);
    size
}
