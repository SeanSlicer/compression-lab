//! Compression algorithm implementations.
//!
//! Each submodule is self-contained and exposes a pair of free functions
//! (`encode` / `decode`) operating on raw byte slices.

pub mod huffman;
pub mod rle;
