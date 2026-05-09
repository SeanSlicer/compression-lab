//! Bundled sample inputs accessible from the GUI menu.
//!
//! Text samples live in `samples/*.txt` and are embedded via `include_bytes!`.
//! Synthetic binary samples are generated on demand so the repo stays
//! human-readable.

pub struct Sample {
    pub name: &'static str,
    pub description: &'static str,
    /// Pre-baked bytes (for embedded text samples) or `None` for generated.
    pub bytes: Option<&'static [u8]>,
    pub generator: Option<fn() -> Vec<u8>>,
}

pub fn all() -> Vec<Sample> {
    vec![
        Sample {
            name: "English prose",
            description: "Highly compressible natural language.",
            bytes: Some(include_bytes!("../samples/bible_snippet.txt")),
            generator: None,
        },
        Sample {
            name: "DNA (4-symbol alphabet)",
            description: "Huffman approaches the 2 bits/byte floor here.",
            bytes: Some(include_bytes!("../samples/dna.txt")),
            generator: None,
        },
        Sample {
            name: "Source code",
            description: "Repeated identifiers/keywords reward LZ77.",
            bytes: Some(include_bytes!("../samples/code_snippet.txt")),
            generator: None,
        },
        Sample {
            name: "Bitmap-style runs",
            description: "Long runs of identical bytes — RLE territory.",
            bytes: None,
            generator: Some(generate_bitmap_runs),
        },
        Sample {
            name: "Pseudo-random noise",
            description: "Effectively incompressible — watch headers add overhead.",
            bytes: None,
            generator: Some(generate_random_noise),
        },
    ]
}

impl Sample {
    pub fn load(&self) -> Vec<u8> {
        if let Some(b) = self.bytes {
            return b.to_vec();
        }
        if let Some(g) = self.generator {
            return g();
        }
        Vec::new()
    }
}

fn generate_bitmap_runs() -> Vec<u8> {
    let mut out = Vec::with_capacity(8192);
    let palette = [0x00u8, 0xFF, 0x80, 0x40, 0xC0];
    let mut s: u32 = 0xA5A5_A5A5;
    while out.len() < 8192 {
        s = s.wrapping_mul(1664525).wrapping_add(1013904223);
        let run = ((s >> 24) % 80) as usize + 10;
        let b = palette[(s >> 16) as usize % palette.len()];
        for _ in 0..run {
            if out.len() == 8192 { break; }
            out.push(b);
        }
    }
    out
}

fn generate_random_noise() -> Vec<u8> {
    let mut out = Vec::with_capacity(4096);
    let mut s: u64 = 0x1234_5678_9ABC_DEF0;
    while out.len() < 4096 {
        s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        out.push((s >> 56) as u8);
    }
    out
}
