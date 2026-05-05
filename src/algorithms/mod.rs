//! Compression algorithm implementations.
//!
//! Each submodule is self-contained and exposes a pair of free functions
//! (`encode` / `decode`) operating on raw byte slices.

pub mod deflate;
pub mod huffman;
pub mod lz77;
pub mod lzw;
pub mod rle;
