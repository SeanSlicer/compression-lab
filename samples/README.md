# Sample inputs

These are tiny fixtures bundled with the app so you can try interesting cases
without hunting for files. The Load Sample menu in the GUI picks from this
folder.

| File | What it is |
| ---- | ---------- |
| `bible_snippet.txt`     | Highly compressible English prose. Expect Deflate and Huffman to do well. |
| `dna.txt`               | Four-symbol alphabet. Huffman approaches 2 bits/byte; LZ77/LZW do even better. |
| `bitmap_runs.bin`       | Synthetic bitmap-like data with long runs of identical bytes. RLE shines. |
| `random_noise.bin`      | Pseudo-random bytes. Almost incompressible — most algorithms add overhead. |
| `code_snippet.txt`      | Source-code-like text with repeating tokens. LZ77 wins. |
