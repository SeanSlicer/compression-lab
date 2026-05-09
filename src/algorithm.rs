//! Unified description of the algorithms exposed by the GUI / CLI.
//!
//! Each algorithm exposes the same interface: take `&[u8]`, return either a
//! compressed `Vec<u8>` or an error `String`. The dispatch enum is what the
//! UI binds to a combo box.

use std::time::Instant;

use crate::algorithms::{deflate, huffman, lz77, lzw, rle};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AlgorithmKind {
    Rle,
    Huffman,
    Lz77,
    Lzw,
    Deflate,
}

impl AlgorithmKind {
    pub const ALL: [AlgorithmKind; 5] = [
        AlgorithmKind::Rle,
        AlgorithmKind::Huffman,
        AlgorithmKind::Lz77,
        AlgorithmKind::Lzw,
        AlgorithmKind::Deflate,
    ];

    pub fn short_name(self) -> &'static str {
        match self {
            Self::Rle => "rle",
            Self::Huffman => "huffman",
            Self::Lz77 => "lz77",
            Self::Lzw => "lzw",
            Self::Deflate => "deflate",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Rle => "RLE (PackBits)",
            Self::Huffman => "Huffman",
            Self::Lz77 => "LZ77 / LZSS",
            Self::Lzw => "LZW (9..12 bit)",
            Self::Deflate => "Deflate (reference)",
        }
    }

    pub fn family(self) -> &'static str {
        match self {
            Self::Rle => "Run-length",
            Self::Huffman => "Entropy (prefix code)",
            Self::Lz77 | Self::Lzw | Self::Deflate => "Dictionary",
        }
    }

    pub fn one_liner(self) -> &'static str {
        match self {
            Self::Rle => "Collapses runs of identical bytes. Great on bitmaps, useless on entropy.",
            Self::Huffman => "Assigns shorter bit codes to more frequent bytes. Optimal among prefix codes.",
            Self::Lz77 => "Replaces repeated phrases with (offset, length) back-references into a sliding window.",
            Self::Lzw => "Builds a dictionary of substrings as it scans; emits dictionary indices.",
            Self::Deflate => "LZ77 + Huffman; the workhorse behind gzip, zlib, PNG, ZIP.",
        }
    }

    pub fn encode(self, input: &[u8]) -> Result<Vec<u8>, String> {
        Ok(match self {
            Self::Rle => rle::encode(input),
            Self::Huffman => huffman::encode(input),
            Self::Lz77 => lz77::encode(input),
            Self::Lzw => lzw::encode(input),
            Self::Deflate => deflate::encode(input),
        })
    }

    pub fn decode(self, input: &[u8]) -> Result<Vec<u8>, String> {
        match self {
            Self::Rle => rle::decode(input).map_err(|e| e.to_string()),
            Self::Huffman => huffman::decode(input).map_err(|e| e.to_string()),
            Self::Lz77 => lz77::decode(input).map_err(|e| e.to_string()),
            Self::Lzw => lzw::decode(input).map_err(|e| e.to_string()),
            Self::Deflate => deflate::decode(input).map_err(|e| e.to_string()),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Measurement {
    pub kind: AlgorithmKind,
    pub original_len: usize,
    pub encoded_len: usize,
    pub encode_micros: u128,
    pub decode_micros: u128,
    pub roundtrip_ok: bool,
    pub error: Option<String>,
}

impl Measurement {
    pub fn ratio(&self) -> f32 {
        if self.original_len == 0 {
            return 1.0;
        }
        self.encoded_len as f32 / self.original_len as f32
    }

    /// Encoded bits per original byte (useful when ratio < 1).
    pub fn bits_per_byte(&self) -> f32 {
        if self.original_len == 0 {
            return 0.0;
        }
        (self.encoded_len * 8) as f32 / self.original_len as f32
    }
}

pub fn measure(kind: AlgorithmKind, input: &[u8]) -> Measurement {
    let t0 = Instant::now();
    let encoded = match kind.encode(input) {
        Ok(b) => b,
        Err(e) => {
            return Measurement {
                kind,
                original_len: input.len(),
                encoded_len: 0,
                encode_micros: t0.elapsed().as_micros(),
                decode_micros: 0,
                roundtrip_ok: false,
                error: Some(e),
            };
        }
    };
    let encode_micros = t0.elapsed().as_micros();

    let t1 = Instant::now();
    let decoded = kind.decode(&encoded);
    let decode_micros = t1.elapsed().as_micros();

    let (ok, err) = match decoded {
        Ok(d) => (d == input, None),
        Err(e) => (false, Some(e)),
    };

    Measurement {
        kind,
        original_len: input.len(),
        encoded_len: encoded.len(),
        encode_micros,
        decode_micros,
        roundtrip_ok: ok,
        error: err,
    }
}

pub fn measure_all(input: &[u8]) -> Vec<Measurement> {
    AlgorithmKind::ALL.iter().map(|k| measure(*k, input)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_algorithms_roundtrip_on_short_input() {
        let input = b"the quick brown fox jumps over the lazy dog";
        for k in AlgorithmKind::ALL {
            let m = measure(k, input);
            assert!(m.roundtrip_ok, "{:?} failed: {:?}", k, m.error);
        }
    }
}
