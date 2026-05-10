# compression-lab

A Windows desktop playground for exploring classic data compression
algorithms, written in Rust with an `egui` front-end.

Pick an input — paste some text, load a file, or use one of the bundled
samples — choose an algorithm, and watch how the bytes shrink (or grow).
The **Compare** tab runs every algorithm at once and renders a coloured
ratio chart so you can immediately see which family wins on a given input.

```
┌──────────────────────────────────────────────────────────────────┐
│  compression-lab                          [Single] [Compare]     │
├──────────────┬───────────────────────────────────────────────────┤
│ Algorithm    │ Input                                             │
│  [Huffman ▾] │ ┌───────────────────────────────────────────────┐ │
│  family /    │ │ paste or load text here...                    │ │
│  one-liner   │ └───────────────────────────────────────────────┘ │
│              │                                                   │
│ Result       │ Encoded output                                    │
│  bytes...    │  00000000  78 9c cb 48 cd c9 ...  |the...|        │
│  ratio...    │                                                   │
└──────────────┴───────────────────────────────────────────────────┘
```

## Algorithms

| Algorithm | Family | What it exploits |
| --- | --- | --- |
| RLE (PackBits) | run-length | runs of identical bytes |
| Huffman | entropy / prefix code | skewed byte-frequency distribution |
| LZ77 (LZSS) | dictionary, sliding window | repeated phrases within a 4 KiB window |
| LZW (9–12 bit) | dictionary, dynamic | repeated substrings, building a code book on the fly |
| Deflate (reference) | LZ77 + Huffman | both at once — the gzip / zlib / PNG / ZIP workhorse |

Each algorithm lives in its own self-contained module under
`src/algorithms/` and exposes a tiny `encode` / `decode` pair on raw
byte slices. The unified `AlgorithmKind` enum in `src/algorithm.rs` is
what the GUI and CLI dispatch on.

## Build

You need a stable Rust toolchain (>= 1.75). On Windows:

```powershell
winget install Rustlang.Rustup
rustup default stable
cargo run --release
```

Two binaries are built:

* `compression-lab` — the desktop GUI (Windows subsystem, no console)
* `complab-cli`     — a small CLI driver

## CLI

```
complab-cli bench <path>                  # measure all algorithms on a file
complab-cli encode <algo> <in> <out>      # compress
complab-cli decode <algo> <in> <out>      # decompress
```

Example session:

```
> complab-cli bench samples\bible_snippet.txt
input: samples\bible_snippet.txt (892 bytes)
  algorithm                bytes     ratio       bpb  encode ms
  RLE (PackBits)             898     1.007     8.054       0.04
  Huffman                    540     0.605     4.843       0.21
  LZ77 / LZSS                412     0.462     3.695       0.18
  LZW (9..12 bit)            498     0.558     4.467       0.16
  Deflate (reference)        390     0.437     3.498       0.45
```

## Repo layout

```
compression-lab/
├── Cargo.toml
├── README.md
├── samples/                 # bundled inputs (text only; binaries generated in code)
├── src/
│   ├── lib.rs               # crate root
│   ├── main.rs              # GUI binary entry point
│   ├── bin/cli.rs           # complab-cli
│   ├── algorithm.rs         # AlgorithmKind dispatch + measurement helpers
│   ├── algorithms/
│   │   ├── rle.rs
│   │   ├── huffman.rs
│   │   ├── lz77.rs
│   │   ├── lzw.rs
│   │   └── deflate.rs
│   ├── bitio.rs             # MSB-first bit reader / writer
│   ├── samples.rs           # bundled & synthetic sample inputs
│   └── ui/                  # egui front-end (app shell + views)
└── tests/                   # integration round-trip tests per algorithm
```

## Notes

* Huffman caps code lengths at 24 bits and falls back to package-merge if
  the natural tree would exceed that — uncommon on real inputs but
  possible on heavily skewed distributions.
* LZ77 search walks at most 64 hash-chain entries per byte; this is a
  speed/ratio trade-off you can tune in `find_match`.
* LZW caps the dictionary at 4096 entries (12-bit codes) and goes static
  after that rather than resetting. A real codec would track ratio and
  emit CLEAR when it stalls.
* All algorithms are deliberately written for clarity over raw speed.
  Read them top-to-bottom; the comments explain the framing on disk.

## License

MIT.
