//! Deflate reference, via `flate2`.
//!
//! # Why include this?
//!
//! Deflate is the *combination* of the two ideas we implemented from
//! scratch — LZ77 to remove repetition, then Huffman to entropy-code the
//! remaining literals and back-reference fields. It's the algorithm
//! inside gzip, zlib, PNG (the IDAT chunk), the ZIP archive format, and
//! HTTP `Content-Encoding: gzip`. Including a known-good reference lets
//! the comparison tab show, at a glance, what a production codec
//! achieves on the same input — usually substantially better than any
//! single technique alone, exactly because it stacks the two families.
//!
//! # Why `flate2` (and the pure-Rust backend)?
//!
//! `flate2` is the de-facto standard Rust binding. We pin the
//! `rust_backend` feature so the crate builds with just `cargo build`
//! on a fresh Windows install — no C toolchain required (the other
//! backends are `zlib` and `zlib-ng`, both of which would force a
//! C compiler dependency on top of Rust). The pure-Rust backend is
//! `miniz_oxide`, which is plenty fast for our demo.
//!
//! # On-disk format
//!
//! We use *raw* Deflate streams here (no gzip header, no zlib header).
//! That matches what the on-screen byte view shows — pure Deflate bits
//! without an envelope around them.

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

/// Compress `input` with default Deflate settings (level 6 of 9).
///
/// The `Vec` we hand to `DeflateEncoder` will never fail on write (it's
/// in-memory and grows on demand), so the `.expect` is unreachable in
/// practice and exists only to convert the `io::Result` away.
pub fn encode(input: &[u8]) -> Vec<u8> {
    let mut enc = DeflateEncoder::new(Vec::with_capacity(input.len() / 2), Compression::default());
    enc.write_all(input).expect("vec write never fails");
    enc.finish().expect("vec write never fails")
}

/// Decompress a raw Deflate stream into a fresh `Vec<u8>`.
///
/// `read_to_end` will surface stream corruption as an `io::Error` which
/// we wrap into our local error type.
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
