# compression-lab

A Windows desktop playground for exploring classic data compression algorithms,
written in Rust. Pick an input, choose an algorithm, and watch how the bytes
shrink (or grow).

Currently planned:

- Run-Length Encoding (RLE)
- Huffman coding
- LZ77 (sliding window)
- LZW (dictionary)
- Deflate (reference, via `flate2`)

## Build

```
cargo run --release
```

Requires a stable Rust toolchain (>=1.75).
