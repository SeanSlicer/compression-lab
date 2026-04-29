//! Sliding-window LZ77.
//!
//! Window:    4096 bytes (12-bit offsets)
//! Look-ahead: 18 bytes (4-bit length field, biased by +3 → max match 18)
//!
//! Output is a stream of "tag groups". Each tag group is one tag byte followed
//! by eight items. Each bit of the tag byte (LSB first) describes the next
//! item:
//!
//! * bit = 1 → literal byte (1 byte follows)
//! * bit = 0 → back-reference (2 bytes follow): offset12 | length4
//!
//! The encoded stream is preceded by a u32 LE original length so empty input
//! and partial tag groups at EOF can be reconstructed unambiguously.
//!
//! This is the LZSS variant of LZ77 (literals and matches sharing a single
//! token stream via a tag bit), which is what most "hand-written LZ" codecs
//! use in practice.

const WINDOW_SIZE: usize = 4096;
const MIN_MATCH: usize = 3;
const MAX_MATCH: usize = MIN_MATCH + 15; // 4-bit length, biased by MIN_MATCH

#[derive(Debug)]
pub enum Lz77Error {
    UnexpectedEof,
    InvalidReference,
}

impl std::fmt::Display for Lz77Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnexpectedEof => f.write_str("unexpected end of LZ77 stream"),
            Self::InvalidReference => f.write_str("back-reference points outside the window"),
        }
    }
}

impl std::error::Error for Lz77Error {}

pub fn encode(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len() / 2 + 4);
    out.extend_from_slice(&(input.len() as u32).to_le_bytes());

    if input.is_empty() {
        return out;
    }

    // Hash chain over 3-byte prefixes for fast match search. `head[h]` is the
    // most recent position with prefix hash `h`; `prev[p % WINDOW]` chains
    // older positions.
    const HASH_BITS: u32 = 13;
    const HASH_SIZE: usize = 1 << HASH_BITS;
    const HASH_MASK: u32 = (1 << HASH_BITS) - 1;
    let mut head = vec![i32::MIN; HASH_SIZE];
    let mut prev = vec![i32::MIN; WINDOW_SIZE];

    let hash3 = |a: u8, b: u8, c: u8| -> usize {
        let v = (a as u32) ^ ((b as u32) << 5) ^ ((c as u32) << 11);
        ((v.wrapping_mul(2654435761)) & HASH_MASK) as usize
    };

    let mut pending: Vec<Token> = Vec::with_capacity(8);
    let mut i = 0usize;
    while i < input.len() {
        let (best_off, best_len) = if i + MIN_MATCH <= input.len() {
            find_match(input, i, &head, &prev, hash3)
        } else {
            (0, 0)
        };

        if best_len >= MIN_MATCH {
            pending.push(Token::Match { offset: best_off as u16, length: best_len as u8 });
            // Insert each position we just covered into the hash chain.
            for j in 0..best_len {
                if i + j + MIN_MATCH <= input.len() {
                    let h = hash3(input[i + j], input[i + j + 1], input[i + j + 2]);
                    let pos = (i + j) as i32;
                    prev[(pos as usize) & (WINDOW_SIZE - 1)] = head[h];
                    head[h] = pos;
                }
            }
            i += best_len;
        } else {
            pending.push(Token::Lit(input[i]));
            if i + MIN_MATCH <= input.len() {
                let h = hash3(input[i], input[i + 1], input[i + 2]);
                prev[i & (WINDOW_SIZE - 1)] = head[h];
                head[h] = i as i32;
            }
            i += 1;
        }

        if pending.len() == 8 {
            flush_group(&pending, &mut out);
            pending.clear();
        }
    }
    if !pending.is_empty() {
        flush_group(&pending, &mut out);
    }
    out
}

pub fn decode(input: &[u8]) -> Result<Vec<u8>, Lz77Error> {
    if input.len() < 4 {
        return Err(Lz77Error::UnexpectedEof);
    }
    let original_len = u32::from_le_bytes(input[0..4].try_into().unwrap()) as usize;
    let mut out = Vec::with_capacity(original_len);
    let mut p = 4usize;

    while out.len() < original_len {
        if p >= input.len() {
            return Err(Lz77Error::UnexpectedEof);
        }
        let tag = input[p];
        p += 1;
        for bit in 0..8 {
            if out.len() >= original_len {
                break;
            }
            let is_literal = (tag >> bit) & 1 == 1;
            if is_literal {
                if p >= input.len() {
                    return Err(Lz77Error::UnexpectedEof);
                }
                out.push(input[p]);
                p += 1;
            } else {
                if p + 1 >= input.len() {
                    return Err(Lz77Error::UnexpectedEof);
                }
                let lo = input[p] as u16;
                let hi = input[p + 1] as u16;
                p += 2;
                let packed = lo | (hi << 8);
                let offset = (packed >> 4) as usize;
                let length = (packed & 0x0F) as usize + MIN_MATCH;
                if offset == 0 || offset > out.len() {
                    return Err(Lz77Error::InvalidReference);
                }
                let start = out.len() - offset;
                // Copy byte-by-byte to allow length > offset (run extension).
                for k in 0..length {
                    let b = out[start + k];
                    out.push(b);
                }
            }
        }
    }
    Ok(out)
}

enum Token {
    Lit(u8),
    Match { offset: u16, length: u8 },
}

fn flush_group(tokens: &[Token], out: &mut Vec<u8>) {
    let mut tag = 0u8;
    for (i, t) in tokens.iter().enumerate() {
        if matches!(t, Token::Lit(_)) {
            tag |= 1 << i;
        }
    }
    out.push(tag);
    for t in tokens {
        match *t {
            Token::Lit(b) => out.push(b),
            Token::Match { offset, length } => {
                let len_field = (length as u16) - MIN_MATCH as u16;
                let packed = (offset << 4) | (len_field & 0x0F);
                out.push((packed & 0xFF) as u8);
                out.push((packed >> 8) as u8);
            }
        }
    }
}

fn find_match(
    input: &[u8],
    pos: usize,
    head: &[i32],
    prev: &[i32],
    hash3: impl Fn(u8, u8, u8) -> usize,
) -> (usize, usize) {
    let h = hash3(input[pos], input[pos + 1], input[pos + 2]);
    let mut cur = head[h];
    let mut best_off = 0usize;
    let mut best_len = 0usize;
    // Walk up to 64 chain entries — a "good enough" search that keeps the
    // encoder fast without sacrificing too much ratio.
    let mut chain_budget = 64;
    let min_pos_i32 = pos as i32 - WINDOW_SIZE as i32;

    while cur >= 0 && cur > min_pos_i32 && chain_budget > 0 {
        chain_budget -= 1;
        let start = cur as usize;
        let max_possible = (input.len() - pos).min(MAX_MATCH);
        if max_possible <= best_len {
            cur = prev[start & (WINDOW_SIZE - 1)];
            continue;
        }
        // Compare bytes.
        let mut k = 0;
        while k < max_possible && input[start + k] == input[pos + k] {
            k += 1;
        }
        if k > best_len {
            best_len = k;
            best_off = pos - start;
            if best_len == MAX_MATCH {
                break;
            }
        }
        cur = prev[start & (WINDOW_SIZE - 1)];
    }
    (best_off, best_len)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty() {
        let e = encode(b"");
        assert_eq!(decode(&e).unwrap(), b"");
    }

    #[test]
    fn short_literal_only() {
        let data = b"ab";
        let e = encode(data);
        assert_eq!(decode(&e).unwrap(), data);
    }

    #[test]
    fn repeating_pattern() {
        let data = b"abcabcabcabcabcabcabcabcabc";
        let e = encode(data);
        assert_eq!(decode(&e).unwrap(), data);
        assert!(e.len() < data.len());
    }

    #[test]
    fn run_extension_via_overlapping_match() {
        // Many decoders trip on offset < length cases; verify our copy loop is OK.
        let data: Vec<u8> = std::iter::once(b'x').chain(std::iter::repeat(b'x').take(200)).collect();
        let e = encode(&data);
        assert_eq!(decode(&e).unwrap(), data);
    }

    #[test]
    fn english_paragraph() {
        let data = include_bytes!("../../tests/data/lorem.txt").to_vec();
        let e = encode(&data);
        assert_eq!(decode(&e).unwrap(), data);
        assert!(e.len() < data.len());
    }
}
