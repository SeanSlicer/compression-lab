//! Bit-level reader/writer used by the entropy coders.
//!
//! # Why a separate module?
//!
//! Both Huffman and LZW emit variable-width codes that don't align to byte
//! boundaries: a single 7-bit Huffman code can start in the middle of one
//! byte and finish in the middle of the next. Wrapping the bit-packing in
//! a tiny shared helper means each algorithm can call `write_bits(code,
//! length)` without re-deriving the bit-twiddling every time.
//!
//! # Bit order
//!
//! We use **MSB-first** packing: the first bit written goes into the high
//! bit of the first output byte. This matches the convention used by
//! Deflate, GIF, JPEG, and most textbook descriptions of Huffman coding,
//! so people reading our output streams with a hex editor won't have to
//! re-orient.
//!
//! Within a multi-bit value, the most-significant bit is also written
//! first (so `write_bits(0b1011, 4)` emits 1, then 0, then 1, then 1).
//! That preserves the "obvious" reading order of the integer.
//!
//! # Padding
//!
//! Trailing bits in the final byte are left as zero. Callers that need to
//! know exactly how many bits are meaningful must store the length out of
//! band (Huffman does this by embedding the original byte count in its
//! header).

/// Streams bits into a growing `Vec<u8>`, MSB-first.
pub struct BitWriter {
    buf: Vec<u8>,
    /// Number of bits already pushed into the current trailing byte (0..=7).
    /// When this is 0, the next bit needs a fresh byte appended to `buf`.
    bits_in_last: u8,
}

impl BitWriter {
    pub fn new() -> Self {
        Self { buf: Vec::new(), bits_in_last: 0 }
    }

    pub fn with_capacity(bytes: usize) -> Self {
        Self { buf: Vec::with_capacity(bytes), bits_in_last: 0 }
    }

    /// Append a single bit. Only the low bit of `bit` is used.
    pub fn write_bit(&mut self, bit: u8) {
        // If the trailing byte is full (or there isn't one yet), start a
        // fresh byte. We push 0 and OR bits in as they arrive — cheaper
        // than constructing a full byte 8 bits at a time and writing it
        // when complete, because most call sites batch bits via write_bits.
        if self.bits_in_last == 0 {
            self.buf.push(0);
        }
        let last = self.buf.last_mut().unwrap();
        // The bit goes into position (7 - bits_in_last), i.e. high bit first.
        *last |= (bit & 1) << (7 - self.bits_in_last);
        // Advance, wrapping back to 0 when we fill the byte.
        self.bits_in_last = (self.bits_in_last + 1) & 7;
    }

    /// Append the low `nbits` of `value`, MSB-first.
    ///
    /// E.g. `write_bits(0b1011, 4)` writes the bits 1, 0, 1, 1 in that
    /// order. The high bits above `nbits` are ignored.
    pub fn write_bits(&mut self, value: u32, nbits: u8) {
        // Walking the bit indices from high to low gives MSB-first ordering.
        for i in (0..nbits).rev() {
            self.write_bit(((value >> i) & 1) as u8);
        }
    }

    /// Total bits written so far. Useful when the consumer needs the exact
    /// bit length (rather than rounding up to bytes).
    pub fn bit_len(&self) -> usize {
        if self.bits_in_last == 0 {
            // We're cleanly on a byte boundary, so the count is simply
            // 8 * (number of completed bytes).
            self.buf.len() * 8
        } else {
            // The last byte is partially full; count only its used bits.
            (self.buf.len() - 1) * 8 + self.bits_in_last as usize
        }
    }

    pub fn finish(self) -> Vec<u8> {
        self.buf
    }
}

impl Default for BitWriter {
    fn default() -> Self {
        Self::new()
    }
}

/// Streams bits out of a byte slice, MSB-first, matching [`BitWriter`].
pub struct BitReader<'a> {
    bytes: &'a [u8],
    /// Absolute bit position, counting from the high bit of byte 0.
    bit_pos: usize,
}

impl<'a> BitReader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, bit_pos: 0 }
    }

    /// Read one bit. Returns `None` if we ran off the end of the buffer.
    pub fn read_bit(&mut self) -> Option<u8> {
        // bit_pos / 8 selects the byte; (7 - bit_pos % 8) selects the bit
        // within that byte, mirroring how BitWriter laid them down.
        let byte = self.bytes.get(self.bit_pos / 8)?;
        let bit = (byte >> (7 - (self.bit_pos & 7))) & 1;
        self.bit_pos += 1;
        Some(bit)
    }

    /// Read `nbits` bits as an integer (MSB read first).
    ///
    /// Returns `None` if the buffer doesn't have enough bits left. We
    /// abort the whole read on EOF rather than returning a truncated
    /// value — partial reads are almost always programmer error here.
    pub fn read_bits(&mut self, nbits: u8) -> Option<u32> {
        let mut v = 0u32;
        for _ in 0..nbits {
            // Shift the accumulator and OR in the new bit at position 0.
            // This naturally reconstructs the integer in MSB-first order.
            v = (v << 1) | self.read_bit()? as u32;
        }
        Some(v)
    }

    pub fn bit_pos(&self) -> usize {
        self.bit_pos
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_and_reads_back() {
        let mut w = BitWriter::new();
        w.write_bits(0b1011, 4);
        w.write_bits(0b1, 1);
        w.write_bits(0b1010_1010, 8);
        let buf = w.finish();
        let mut r = BitReader::new(&buf);
        assert_eq!(r.read_bits(4).unwrap(), 0b1011);
        assert_eq!(r.read_bit().unwrap(), 1);
        assert_eq!(r.read_bits(8).unwrap(), 0b1010_1010);
    }
}
