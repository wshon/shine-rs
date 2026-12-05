//! Layer 3 bit reservoir (Shine 4.0 `reservoir.c`).

use crate::types40::ShineGlobalConfig40;

/// Max bit allowance for the current granule (C
/// `shine_max_reservoir_bits`). With no psy model the reservoir is
/// disabled (ResvMax 0), so every granule gets the mean.
pub fn shine_max_reservoir_bits(config: &ShineGlobalConfig40) -> i32 {
    let max_bits = config.mean_bits / config.wave.channels;
    if max_bits > 4095 {
        4095
    } else {
        max_bits
    }
}

/// Readjust the reservoir size after a granule's allocation (C
/// `shine_ResvAdjust`).
pub fn shine_resv_adjust(part2_3_length: u32, config: &mut ShineGlobalConfig40) {
    config.resv_size += config.mean_bits / config.wave.channels - part2_3_length as i32;
}

/// After all granules of a frame are allocated: keep the reservoir
/// within its limit and in whole bytes, leaving the excess as
/// stuffing in resvDrain (C `shine_ResvFrameEnd`).
pub fn shine_resv_frame_end(config: &mut ShineGlobalConfig40) {
    // just in case mean_bits is odd, this is necessary...
    if config.wave.channels == 2 && config.mean_bits & 1 != 0 {
        config.resv_size += 1;
    }
    let mut over_bits = config.resv_size - config.resv_max;
    if over_bits < 0 {
        over_bits = 0;
    }
    config.resv_size -= over_bits;
    // The reservoir is whole bytes.
    over_bits += config.resv_size % 8;
    config.resv_size -= config.resv_size % 8;
    // Stuffing is ancillary data after the last granule.
    config.side_info.resv_drain = over_bits;
}
