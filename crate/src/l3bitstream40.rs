//! Frame formatting: side information and main data (Shine 4.0
//! `l3bitstream.c`).

use crate::bitstream40::Bitstream;
use crate::tables40::{
    HuffCodeTab, SHINE_HUFFMAN_TABLE, SHINE_SCALE_FACT_BAND_INDEX,
    SHINE_SCALE_FACT_BAND_INDEX_SHORT, SHINE_SLEN1_TAB, SHINE_SLEN2_TAB,
};
use crate::types40::{GrInfo, ShineGlobalConfig40, BLOCK_SHORT};

/// Called after a frame has been quantized and coded (C
/// `shine_format_bitstream`).
pub fn shine_format_bitstream(config: &mut ShineGlobalConfig40) {
    encode_side_info(config);
    encode_main_data(config);
}

/// MPEG-2/2.5 long block scalefactors without intensity stereo:
/// four groups of 6, 5, 5, 5 bands for scalefac_compress < 400
/// (with preflag from 500), two of 11 and 10 from 500 up. The
/// 400..499 form is not coded here: the model never chooses it
/// (C `encodeScalefactorsLSF`).
fn encode_scalefactors_lsf(bs: &mut Bitstream, gi: &GrInfo, scalefactors: &[i32; 22]) {
    const GROUP_BANDS: [[i32; 4]; 2] = [[6, 5, 5, 5], [11, 10, 0, 0]];
    let compress = gi.scalefac_compress;
    let with_preflag = compress >= 500;
    let slen: [[u32; 4]; 2] = [
        [
            (compress >> 4) / 5,
            (compress >> 4) % 5,
            (compress & 15) >> 2,
            compress & 3,
        ],
        // C computes this row unconditionally; the unsigned wrap
        // for compress < 500 is never used (with_preflag false).
        if with_preflag {
            [(compress - 500) / 3, (compress - 500) % 3, 0, 0]
        } else {
            [0, 0, 0, 0]
        },
    ];
    let g = with_preflag as usize;
    let mut sfb = 0usize;
    for group in 0..4 {
        for _ in 0..GROUP_BANDS[g][group] {
            bs.putbits(scalefactors[sfb] as u64, slen[g][group]);
            sfb += 1;
        }
    }
}

/// Short block scalefactors, by band then window (C
/// `encodeScalefactorsShort`).
fn encode_scalefactors_short(
    config: &mut ShineGlobalConfig40,
    gi: &GrInfo,
    scalefactors: &[[i32; 3]; 13],
) {
    let compress = gi.scalefac_compress;
    let mut slen: [u32; 4] = [
        (compress >> 4) / 5,
        (compress >> 4) % 5,
        (compress & 15) >> 2,
        compress & 3,
    ];
    if config.mpeg.version == 3 {
        // SHINE_MPEG_I
        let s1 = SHINE_SLEN1_TAB[compress as usize] as u32;
        let s2 = SHINE_SLEN2_TAB[compress as usize] as u32;
        slen[0] = s1;
        slen[1] = s1;
        slen[2] = s2;
        slen[3] = s2;
    }
    for sfb in 0..12usize {
        for &v in scalefactors[sfb].iter() {
            config.bs.putbits(v as u64, slen[sfb / 3]);
        }
    }
}

fn encode_main_data(config: &mut ShineGlobalConfig40) {
    let granules = config.mpeg.granules_per_frame;
    let channels = config.wave.channels;
    for gr in 0..granules {
        for ch in 0..channels {
            let (gr, ch) = (gr as usize, ch as usize);
            let gi = config.side_info.gr[gr][ch];
            let ix = config.l3_enc[ch][gr];
            let xr = config.mdct_freq[ch][gr];
            if gi.block_type == BLOCK_SHORT {
                let sf = config.scalefactor.s[gr][ch];
                encode_scalefactors_short(config, &gi, &sf);
                huffman_code_bits(config, &ix, &xr, &gi);
                continue;
            }
            if config.mpeg.version != 3 {
                // SHINE_MPEG_I
                let sf = config.scalefactor.l[gr][ch];
                encode_scalefactors_lsf(&mut config.bs, &gi, &sf);
                huffman_code_bits(config, &ix, &xr, &gi);
                continue;
            }
            let slen1 = SHINE_SLEN1_TAB[gi.scalefac_compress as usize] as u64;
            let slen2 = SHINE_SLEN2_TAB[gi.scalefac_compress as usize] as u64;
            let scfsi = config.side_info.scfsi[ch];
            let sf = config.scalefactor.l[gr][ch];
            if gr == 0 || scfsi[0] == 0 {
                for &v in &sf[0..6] {
                    config.bs.putbits(v as u64, slen1 as u32);
                }
            }
            if gr == 0 || scfsi[1] == 0 {
                for &v in &sf[6..11] {
                    config.bs.putbits(v as u64, slen1 as u32);
                }
            }
            if gr == 0 || scfsi[2] == 0 {
                for &v in &sf[11..16] {
                    config.bs.putbits(v as u64, slen2 as u32);
                }
            }
            if gr == 0 || scfsi[3] == 0 {
                for &v in &sf[16..21] {
                    config.bs.putbits(v as u64, slen2 as u32);
                }
            }
            huffman_code_bits(config, &ix, &xr, &gi);
        }
    }
    // Stuffing, as ancillary data after the last granule.
    let mut bits = config.side_info.resv_drain;
    while bits > 0 {
        let n = if bits < 32 { bits } else { 32 };
        config.bs.putbits(0, n as u32);
        bits -= 32;
    }
}

fn encode_side_info(config: &mut ShineGlobalConfig40) {
    let bs = &mut config.bs;
    bs.putbits(0x7ff, 11);
    bs.putbits(config.mpeg.version as u64, 2);
    bs.putbits(config.mpeg.layer as u64, 2);
    bs.putbits((config.mpeg.crc == 0) as u64, 1);
    bs.putbits(config.mpeg.bitrate_index as u64, 4);
    bs.putbits((config.mpeg.samplerate_index % 3) as u64, 2);
    bs.putbits(config.mpeg.padding as u64, 1);
    bs.putbits(config.mpeg.ext as u64, 1);
    bs.putbits(config.mpeg.mode as u64, 2);
    bs.putbits(config.mpeg.mode_ext as u64, 2);
    bs.putbits(config.mpeg.copyright as u64, 1);
    bs.putbits(config.mpeg.original as u64, 1);
    bs.putbits(config.mpeg.emphasis as u64, 2);

    let version = config.mpeg.version;
    let channels = config.wave.channels;
    let main_data_begin = config.side_info.main_data_begin as u64;
    let private_bits = config.side_info.private_bits as u64;
    if version == 3 {
        bs.putbits(main_data_begin, 9);
        if channels == 2 {
            bs.putbits(private_bits, 3);
        } else {
            bs.putbits(private_bits, 5);
        }
    } else {
        bs.putbits(main_data_begin, 8);
        if channels == 2 {
            bs.putbits(private_bits, 2);
        } else {
            bs.putbits(private_bits, 1);
        }
    }

    if version == 3 {
        for ch in 0..channels as usize {
            for band in 0..4 {
                let v = config.side_info.scfsi[ch][band] as u64;
                bs.putbits(v, 1);
            }
        }
    }

    let granules = config.mpeg.granules_per_frame;
    for gr in 0..granules as usize {
        for ch in 0..channels as usize {
            let gi = config.side_info.gr[gr][ch];
            bs.putbits(gi.part2_3_length as u64, 12);
            bs.putbits(gi.big_values as u64, 9);
            bs.putbits(gi.global_gain as u64, 8);
            if version == 3 {
                bs.putbits(gi.scalefac_compress as u64, 4);
            } else {
                bs.putbits(gi.scalefac_compress as u64, 9);
            }
            if gi.block_type != 0 {
                // window_switching_flag, block_type, no mixed block.
                bs.putbits(1, 1);
                bs.putbits(gi.block_type as u64, 2);
                bs.putbits(0, 1);
                for region in 0..2 {
                    bs.putbits(gi.table_select[region] as u64, 5);
                }
                for window in 0..3 {
                    bs.putbits(gi.subblock_gain[window] as u64, 3);
                }
            } else {
                bs.putbits(0, 1);
                for region in 0..3 {
                    bs.putbits(gi.table_select[region] as u64, 5);
                }
                bs.putbits(gi.region0_count as u64, 4);
                bs.putbits(gi.region1_count as u64, 3);
            }
            if version == 3 {
                bs.putbits(gi.preflag as u64, 1);
            }
            bs.putbits(gi.scalefac_scale as u64, 1);
            bs.putbits(gi.count1table_select as u64, 1);
        }
    }
}

/// Write the bigvalues and count1 area of one granule, then stuff
/// with ones up to part2_3_length (C `Huffmancodebits`).
fn huffman_code_bits(
    config: &mut ShineGlobalConfig40,
    ix: &[i32; 576],
    xr: &[i32; 576],
    gi: &GrInfo,
) {
    let rate = config.mpeg.samplerate_index as usize;
    let scalefac = &SHINE_SCALE_FACT_BAND_INDEX[rate];
    let bits_at_start = config.bs.get_bits_count();
    let bigvalues = (gi.big_values << 1) as i32;

    let (region1_start, region2_start) = if gi.block_type != 0 {
        let r1 = if gi.block_type == BLOCK_SHORT {
            3 * SHINE_SCALE_FACT_BAND_INDEX_SHORT[rate][3]
        } else {
            scalefac[8]
        };
        (r1, 576)
    } else {
        let mut idx = (gi.region0_count + 1) as usize;
        let r1 = scalefac[idx];
        idx += gi.region1_count as usize + 1;
        (r1, scalefac[idx])
    };

    let region_end = [
        region1_start.min(bigvalues),
        region2_start.min(bigvalues),
        bigvalues,
    ];
    let mut i = 0i32;
    for (&tableindex, &rend) in gi.table_select.iter().zip(region_end.iter()) {
        if i >= rend {
            continue;
        }
        if tableindex != 0 {
            encode_big_values(&mut config.bs, tableindex, ix, xr, i, rend);
        }
        i = rend;
    }

    let h = &SHINE_HUFFMAN_TABLE[(gi.count1table_select + 32) as usize];
    let count1_end = bigvalues + (gi.count1 as i32) * 4;
    encode_quadruples(&mut config.bs, h, ix, xr, bigvalues, count1_end);

    let written = config.bs.get_bits_count() - bits_at_start;
    let bits = gi.part2_3_length as i32 - gi.part2_length as i32 - written;
    if bits > 0 {
        let stuffing_words = bits / 32;
        let remaining = bits % 32;
        // Due to the nature of the Huffman code tables, pad with ones.
        for _ in 0..stuffing_words {
            config.bs.putbits(0xffff_ffff, 32);
        }
        if remaining > 0 {
            config.bs.putbits((1u64 << remaining) - 1, remaining as u32);
        }
    }
}

fn is_nonzero(value: i32) -> u32 {
    (value != 0) as u32
}

fn append_sign(code: u64, value: i32, line: i32) -> u64 {
    if value != 0 {
        (code << 1) | (line < 0) as u64
    } else {
        code
    }
}

fn encode_quadruples(
    bs: &mut Bitstream,
    h: &HuffCodeTab,
    ix: &[i32; 576],
    xr: &[i32; 576],
    start: i32,
    end: i32,
) {
    let mut i = start;
    while i < end {
        let (i0, i1, i2, i3) = (
            ix[i as usize],
            ix[(i + 1) as usize],
            ix[(i + 2) as usize],
            ix[(i + 3) as usize],
        );
        let p = (i0 + (i1 << 1) + (i2 << 2) + (i3 << 3)) as usize;
        let length =
            h.hlen[p] as u32 + is_nonzero(i0) + is_nonzero(i1) + is_nonzero(i2) + is_nonzero(i3);
        let mut code = h.table[p] as u64;
        code = append_sign(code, i0, xr[i as usize]);
        code = append_sign(code, i1, xr[(i + 1) as usize]);
        code = append_sign(code, i2, xr[(i + 2) as usize]);
        code = append_sign(code, i3, xr[(i + 3) as usize]);
        bs.putbits(code, length);
        i += 4;
    }
}

fn encode_pairs(
    bs: &mut Bitstream,
    h: &HuffCodeTab,
    ix: &[i32; 576],
    xr: &[i32; 576],
    start: i32,
    end: i32,
) {
    let ylen = h.ylen;
    let mut i = start;
    while i < end {
        let idx = (ix[i as usize] as u32 * ylen + ix[(i + 1) as usize] as u32) as usize;
        let length =
            h.hlen[idx] as u32 + is_nonzero(ix[i as usize]) + is_nonzero(ix[(i + 1) as usize]);
        let mut code = h.table[idx] as u64;
        code = append_sign(code, ix[i as usize], xr[i as usize]);
        code = append_sign(code, ix[(i + 1) as usize], xr[(i + 1) as usize]);
        bs.putbits(code, length);
        i += 2;
    }
}

/// Append a value's linbits and sign to an ESC pair's codeword.
fn append_escape(code: u64, length: &mut u32, value: i32, line: i32, linbits: u32) -> u64 {
    let mut code = code;
    if value > 14 {
        code = (code << linbits) | (value - 15) as u64;
        *length += linbits;
    }
    *length += is_nonzero(value);
    append_sign(code, value, line)
}

fn encode_escape_pairs(
    bs: &mut Bitstream,
    h: &HuffCodeTab,
    ix: &[i32; 576],
    xr: &[i32; 576],
    start: i32,
    end: i32,
) {
    let linbits = h.linbits;
    let mut i = start;
    while i < end {
        let x = ix[i as usize].min(15);
        let y = ix[(i + 1) as usize].min(15);
        let idx = (x * 16 + y) as usize;
        let mut length = h.hlen[idx] as u32;
        let mut code = h.table[idx] as u64;
        code = append_escape(code, &mut length, ix[i as usize], xr[i as usize], linbits);
        code = append_escape(
            code,
            &mut length,
            ix[(i + 1) as usize],
            xr[(i + 1) as usize],
            linbits,
        );
        bs.putbits(code, length);
        i += 2;
    }
}

fn encode_big_values(
    bs: &mut Bitstream,
    table_select: u32,
    ix: &[i32; 576],
    xr: &[i32; 576],
    start: i32,
    end: i32,
) {
    let h = &SHINE_HUFFMAN_TABLE[table_select as usize];
    if table_select > 15 {
        encode_escape_pairs(bs, h, ix, xr, start, end);
    } else {
        encode_pairs(bs, h, ix, xr, start, end);
    }
}
