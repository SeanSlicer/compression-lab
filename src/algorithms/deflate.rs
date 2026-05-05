//! Deflate reference, via `flate2`.
//!
//! Included so the lab can show our hand-rolled algorithms next to a
//! production-quality codec. We use `flate2`'s pure-Rust `miniz_oxide`
//! backend so the crate compiles without a C toolchain.

use std::io::{Read, Write};

use flate2::{read::DeflateDecoder, write::DeflateEncoder, Compression};

#[derive(Debug)]
pub enum DeflateError {
    Io(std::io::Error),
}

impl std::fmt::Display for DeflateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "deflate I/O error: {e}"),
        }
    }
}

impl std::error::Error for DeflateError {}

impl From<std::io::Error> for DeflateError {
    fn from(e: std::io::Error) -> Self { Self::Io(e) }
}

pub fn encode(input: &[u8]) -> Vec<u8> {
    let mut enc = DeflateEncoder::new(Vec::with_capacity(input.len() / 2), Compression::default());
    enc.write_all(input).expect("vec write never fails");
    enc.finish().expect("vec write never fails")
}

pub fn decode(input: &[u8]) -> Result<Vec<u8>, DeflateError> {
    let mut out = Vec::with_capacity(input.len() * 2);
    DeflateDecoder::new(input).read_to_end(&mut out)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let data = b"the quick brown fox jumps over the lazy dog".repeat(20);
        let e = encode(&data);
        assert_eq!(decode(&e).unwrap(), data);
    }
}
