//! Bit stream writer and frame slot layout (Shine 4.0 `bitstream.c`).
//!
//! `Bitstream` mirrors C `bitstream_t` (u64 cache, most significant
//! bit first); `FrameStream` mirrors `frame_stream_t`, which lays
//! out frames as fixed slots whose main data may begin in an earlier
//! slot (the bit reservoir, doc/psy/reservoir.md).

/// Slots whose capacity main data has not reached yet.
pub const SLOT_QUEUE: usize = 128;
/// Frame buffer size opened by the encoder (`BUFFER_SIZE`).
pub const BUFFER_SIZE: usize = 4096;

/// Bit-level writer (C `bitstream_t`). `data_size` is the capacity
/// booked so far; growth failures in C drop bits, here the Vec
/// growth is infallible in practice.
#[derive(Debug, Clone, Default)]
pub struct Bitstream {
    pub data: Vec<u8>,
    pub data_size: i32,
    pub data_position: i32,
    pub cache: u64,
    pub cache_bits: u32,
}

impl Bitstream {
    /// Open the device to write into (C `shine_open_bit_stream`).
    pub fn new(size: i32) -> Self {
        Self {
            data: vec![0; size.max(0) as usize],
            data_size: size,
            data_position: 0,
            cache: 0,
            cache_bits: 64,
        }
    }

    fn ensure_word_space(&mut self) -> i32 {
        if self.data_position + 8 < self.data_size {
            return 0;
        }
        let new_size = self.data_size + self.data_size / 2;
        self.data.resize(new_size.max(0) as usize, 0);
        self.data_size = new_size;
        0
    }

    /// Most significant byte first, on any host.
    fn store_word(&mut self, word: u64) {
        let pos = self.data_position as usize;
        for byte in 0..8 {
            self.data[pos + byte] = (word >> (56 - 8 * byte)) as u8;
        }
    }

    /// The part of `putbits` that fills the cache: N >= cache_bits.
    pub fn putbits_word(&mut self, val: u64, n_in: u32) {
        if self.ensure_word_space() < 0 {
            return;
        }
        let n = n_in - self.cache_bits;
        let shifted = if n >= 64 { 0 } else { val >> n };
        self.store_word(self.cache | shifted);
        self.data_position += 8;
        self.cache_bits = 64 - n;
        self.cache = if n != 0 { val << self.cache_bits } else { 0 };
    }

    /// Write the N low bits of val, 0 <= N <= 64 (C `shine_putbits`).
    pub fn putbits(&mut self, val: u64, n: u32) {
        if n == 0 {
            return;
        }
        if self.cache_bits > n {
            self.cache_bits -= n;
            self.cache |= val << self.cache_bits;
        } else {
            self.putbits_word(val, n);
        }
    }

    /// Write out the whole bytes left in the cache.
    pub fn flush(&mut self) {
        if self.ensure_word_space() < 0 {
            return;
        }
        while self.cache_bits <= 56 {
            let pos = self.data_position as usize;
            self.data[pos] = (self.cache >> 56) as u8;
            self.data_position += 1;
            self.cache <<= 8;
            self.cache_bits += 8;
        }
    }

    pub fn get_bits_count(&self) -> i32 {
        self.data_position * 8 + 64 - self.cache_bits as i32
    }
}

/// The frames of a stream, laid out as slots of fixed length whose
/// main data may begin in an earlier slot (C `frame_stream_t`).
#[derive(Debug, Clone)]
pub struct FrameStream {
    pub data: Vec<u8>,
    pub size: i32,
    pub length: i32,
    pub main: i32,
    pub slot: i32,
    pub returned: i32,
    pub starts: [i32; SLOT_QUEUE],
    pub first: i32,
    pub count: i32,
    pub failed: bool,
}

impl Default for FrameStream {
    fn default() -> Self {
        Self {
            data: Vec::new(),
            size: 0,
            length: 0,
            main: 0,
            slot: 0,
            returned: 0,
            starts: [0; SLOT_QUEUE],
            first: 0,
            count: 0,
            failed: false,
        }
    }
}

impl FrameStream {
    fn drop_returned(&mut self) {
        let dropped = self.returned;
        if dropped == 0 {
            return;
        }
        self.data.drain(..dropped as usize);
        self.length -= dropped;
        self.main -= dropped;
        self.slot -= dropped;
        for i in 0..self.count {
            let idx = (self.first + i) as usize % SLOT_QUEUE;
            self.starts[idx] -= dropped;
        }
        self.returned = 0;
    }

    fn reserve_slot(&mut self, slot_bytes: i32) -> i32 {
        let needed = self.length + slot_bytes;
        if needed > self.size {
            self.data.resize((2 * needed).max(0) as usize, 0);
            self.size = 2 * needed;
            return 0;
        }
        // drop_returned shrinks the Vec length below the booked
        // capacity; restore it so slot writes stay in bounds.
        if (self.data.len() as i32) < needed {
            self.data.resize(needed.max(0) as usize, 0);
        }
        0
    }

    /// Append a frame's slot and its main data. `frame` holds
    /// header_bytes of header and side information, then main_bytes
    /// of main data; the slot is slot_bytes long. Returns -1 when
    /// the frame does not fit the layout, and on every call after
    /// that (C `shine_stream_frame`).
    pub fn stream_frame(
        &mut self,
        frame: &[u8],
        header_bytes: i32,
        main_bytes_in: i32,
        slot_bytes: i32,
    ) -> i32 {
        let mut main_data = &frame[header_bytes as usize..];
        let mut main_bytes = main_bytes_in;
        if self.failed {
            return -1;
        }
        self.drop_returned();
        if self.count as usize == SLOT_QUEUE || self.reserve_slot(slot_bytes) < 0 {
            self.failed = true;
            return -1;
        }
        let len = self.length as usize;
        let hb = header_bytes as usize;
        self.data[len..len + hb].copy_from_slice(&frame[..hb]);
        for b in &mut self.data[len + hb..len + slot_bytes as usize] {
            *b = 0;
        }
        self.starts[(self.first + self.count) as usize % SLOT_QUEUE] = self.length;
        self.count += 1;
        self.length += slot_bytes;

        while main_bytes > 0 {
            if self.count > 0 && self.main == self.starts[self.first as usize] {
                self.slot = self.main;
                self.main += header_bytes;
                self.first = (self.first + 1) % SLOT_QUEUE as i32;
                self.count -= 1;
            }
            let limit = if self.count > 0 {
                self.starts[self.first as usize]
            } else {
                self.length
            };
            let bytes = main_bytes.min(limit - self.main);
            if bytes <= 0 {
                self.failed = true;
                return -1;
            }
            let m = self.main as usize;
            self.data[m..m + bytes as usize].copy_from_slice(&main_data[..bytes as usize]);
            self.main += bytes;
            main_data = &main_data[bytes as usize..];
            main_bytes -= bytes;
        }
        0
    }

    /// The complete slots not returned yet, or every slot begun when
    /// ending the stream; written is -1 once a frame has failed
    /// (C `shine_stream_take`).
    pub fn take(&mut self, end: bool) -> (&[u8], i32) {
        if self.failed {
            return (&[], -1);
        }
        if self.size == 0 {
            return (&[], 0);
        }
        let mut complete = self.slot;
        if end || self.main == self.length {
            complete = self.length;
        } else if self.count > 0 && self.main == self.starts[self.first as usize] {
            complete = self.main;
        }
        let written = complete - self.returned;
        self.returned = complete;
        (
            &self.data[(complete - written) as usize..complete as usize],
            written,
        )
    }
}
