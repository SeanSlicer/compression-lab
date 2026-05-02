//! Variable-width LZW.
//!
//! Classic GIF-style LZW: codes start at 9 bits, grow to a hard ceiling of 12
//! bits (4096-entry dictionary), at which point we stop adding new entries
//! but keep emitting (a "static dictionary" tail). This is conservative —
//! production codecs reset the dictionary when ratio degrades — but it keeps
//! the implementation small and the demo readable.
//!
//! Reserved codes:
//!   * 0..=255  → single-byte literals (always present, 1-byte strings)
//!   * 256      → CLEAR  (reset the dictionary; we emit it once at the start)
//!   * 257      → EOI    (end of information)
//!   * 258..    → user-defined strings
//!
//! The stream is preceded by a u32 LE original length (used as a sanity
//! check on decode).

use crate::bitio::{BitReader, BitWriter};

const CLEAR: u32 = 256;
const EOI: u32 = 257;
const FIRST_FREE: u32 = 258;
const MAX_BITS: u8 = 12;
const MAX_DICT: u32 = 1 << MAX_BITS;

#[derive(Debug)]
pub enum LzwError {
    UnexpectedEof,
    InvalidCode,
    LengthMismatch,
}

impl std::fmt::Display for LzwError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnexpectedEof => f.write_str("unexpected end of LZW stream"),
            Self::InvalidCode => f.write_str("LZW code out of range"),
            Self::LengthMismatch => f.write_str("decoded length disagrees with header"),
        }
    }
}

impl std::error::Error for LzwError {}

pub fn encode(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len() / 2 + 4);
    out.extend_from_slice(&(input.len() as u32).to_le_bytes());

    let mut bw = BitWriter::with_capacity(input.len() / 2);

    // Dictionary maps (parent_code, next_byte) -> child_code. For the modest
    // dictionary size (4096) a HashMap is fine; on hot paths you'd use a
    // probing hash table keyed on packed (parent << 8 | byte).
    use std::collections::HashMap;
    let mut dict: HashMap<(u32, u8), u32> = HashMap::with_capacity(4096);

    let mut next_code = FIRST_FREE;
    let mut code_bits: u8 = 9;

    bw.write_bits(CLEAR, code_bits);

    if input.is_empty() {
        bw.write_bits(EOI, code_bits);
        out.extend(bw.finish());
        return out;
    }

    let mut current: u32 = input[0] as u32;
    for &b in &input[1..] {
        match dict.get(&(current, b)) {
            Some(&c) => current = c,
            None => {
                bw.write_bits(current, code_bits);
                if next_code < MAX_DICT {
                    dict.insert((current, b), next_code);
                    next_code += 1;
                    // GIF-style: width grows *after* emitting at the boundary.
                    if next_code == (1u32 << code_bits) && code_bits < MAX_BITS {
                        code_bits += 1;
                    }
                }
                current = b as u32;
            }
        }
    }
    bw.write_bits(current, code_bits);
    bw.write_bits(EOI, code_bits);

    out.extend(bw.finish());
    out
}

pub fn decode(input: &[u8]) -> Result<Vec<u8>, LzwError> {
    if input.len() < 4 {
        return Err(LzwError::UnexpectedEof);
    }
    let original_len = u32::from_le_bytes(input[0..4].try_into().unwrap()) as usize;
    let mut br = BitReader::new(&input[4..]);

    // Dictionary as a flat list. Entries 0..256 are single bytes, 256 = CLEAR,
    // 257 = EOI, 258.. are appended dynamically.
    let mut dict_first: Vec<u8> = (0..=255).collect();
    dict_first.extend([0u8, 0u8]); // CLEAR, EOI placeholders
    let mut dict_prev: Vec<i32> = (0..=255).map(|_| -1).collect();
    dict_prev.extend([-1i32, -1i32]);

    let mut out = Vec::with_capacity(original_len);

    let mut code_bits: u8 = 9;
    let mut prev_code: Option<u32> = None;

    loop {
        let code = br.read_bits(code_bits).ok_or(LzwError::UnexpectedEof)?;
        if code == EOI {
            break;
        }
        if code == CLEAR {
            dict_first.truncate(FIRST_FREE as usize);
            dict_prev.truncate(FIRST_FREE as usize);
            code_bits = 9;
            prev_code = None;
            continue;
        }

        let next_code = dict_first.len() as u32;

        // Look up the string for `code`.
        let (first_byte, decoded) = if (code as usize) < dict_first.len() {
            let bytes = expand(&dict_first, &dict_prev, code);
            (bytes[0], bytes)
        } else if code == next_code && prev_code.is_some() {
            // The "K omega K" edge case: the encoder used a code it just
            // defined. Reconstruct: prev string + first byte of prev string.
            let mut bytes = expand(&dict_first, &dict_prev, prev_code.unwrap());
            let first = bytes[0];
            bytes.push(first);
            (first, bytes)
        } else {
            return Err(LzwError::InvalidCode);
        };

        out.extend_from_slice(&decoded);

        if let Some(p) = prev_code {
            if (dict_first.len() as u32) < MAX_DICT {
                dict_first.push(first_byte);
                dict_prev.push(p as i32);
                if (dict_first.len() as u32) == (1u32 << code_bits) && code_bits < MAX_BITS {
                    code_bits += 1;
                }
            }
        }
        prev_code = Some(code);
    }

    if out.len() != original_len {
        return Err(LzwError::LengthMismatch);
    }
    Ok(out)
}

fn expand(first: &[u8], prev: &[i32], code: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut c = code as i32;
    while c >= 0 {
        bytes.push(first[c as usize]);
        c = prev[c as usize];
    }
    bytes.reverse();
    bytes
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
    fn single_byte() {
        let e = encode(b"!");
        assert_eq!(decode(&e).unwrap(), b"!");
    }

    #[test]
    fn classic_tobeornottobe() {
        let data = b"TOBEORNOTTOBEORTOBEORNOT";
        let e = encode(data);
        let d = decode(&e).unwrap();
        assert_eq!(d, data);
    }

    #[test]
    fn k_omega_k_edge_case() {
        // Construct an input that forces the decoder to hit the "code equals
        // next-to-be-defined" case: ABABABA tends to do it.
        let data = b"ABABABABABABABABABABABABAB";
        let e = encode(data);
        assert_eq!(decode(&e).unwrap(), data);
    }

    #[test]
    fn long_text_roundtrip() {
        let mut data = Vec::new();
        for _ in 0..400 {
            data.extend_from_slice(b"the quick brown fox jumps over the lazy dog. ");
        }
        let e = encode(&data);
        assert_eq!(decode(&e).unwrap(), data);
        assert!(e.len() < data.len());
    }
}
