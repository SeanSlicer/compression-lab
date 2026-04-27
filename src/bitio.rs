//! Bit-level reader/writer used by the entropy coders.
//!
//! [`BitWriter`] packs MSB-first into a `Vec<u8>`; [`BitReader`] is its inverse.
//! Both are deliberately tiny and panic-free for valid input.

pub struct BitWriter {
    buf: Vec<u8>,
    /// Number of bits already pushed into the current trailing byte (0..=7).
    bits_in_last: u8,
}

impl BitWriter {
    pub fn new() -> Self {
        Self { buf: Vec::new(), bits_in_last: 0 }
    }

    pub fn with_capacity(bytes: usize) -> Self {
        Self { buf: Vec::with_capacity(bytes), bits_in_last: 0 }
    }

    /// Append a single bit (lowest bit of `bit`).
    pub fn write_bit(&mut self, bit: u8) {
        if self.bits_in_last == 0 {
            self.buf.push(0);
        }
        let last = self.buf.last_mut().unwrap();
        *last |= (bit & 1) << (7 - self.bits_in_last);
        self.bits_in_last = (self.bits_in_last + 1) & 7;
    }

    /// Append the low `nbits` of `value`, MSB-first.
    pub fn write_bits(&mut self, value: u32, nbits: u8) {
        for i in (0..nbits).rev() {
            self.write_bit(((value >> i) & 1) as u8);
        }
    }

    /// Total bits written so far.
    pub fn bit_len(&self) -> usize {
        if self.bits_in_last == 0 {
            self.buf.len() * 8
        } else {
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

pub struct BitReader<'a> {
    bytes: &'a [u8],
    bit_pos: usize,
}

impl<'a> BitReader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, bit_pos: 0 }
    }

    pub fn read_bit(&mut self) -> Option<u8> {
        let byte = self.bytes.get(self.bit_pos / 8)?;
        let bit = (byte >> (7 - (self.bit_pos & 7))) & 1;
        self.bit_pos += 1;
        Some(bit)
    }

    pub fn read_bits(&mut self, nbits: u8) -> Option<u32> {
        let mut v = 0u32;
        for _ in 0..nbits {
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
