//! Variable-width LZW.
//!
//! # The idea
//!
//! LZW (Lempel-Ziv-Welch, 1984) is the dictionary cousin of LZ77. Instead
//! of emitting (offset, length) pointers, it maintains an *explicit
//! dictionary* of byte strings, indexed by integer code. The encoder
//! emits a stream of codes; both encoder and decoder grow the dictionary
//! lockstep as they go, so the decoder reconstructs the exact same
//! dictionary on its side without the encoder having to ship it.
//!
//! Famous because it's the algorithm inside GIF, classic Unix `compress`
//! (.Z files), and TIFF's LZW tag.
//!
//! # Encoder algorithm
//!
//! State: `current_string` (initially the first byte).
//!
//! For each subsequent byte b:
//!   1. If `current_string + b` is already in the dictionary, extend:
//!      `current_string = current_string + b`. Don't emit anything yet.
//!   2. Otherwise, emit the code for `current_string`, add
//!      `current_string + b` as a new dictionary entry, then reset
//!      `current_string` to just `b`.
//!
//! At EOF, emit the code for whatever `current_string` is.
//!
//! The dictionary starts pre-loaded with all 256 single-byte strings, so
//! every input byte is trivially "in the dictionary" to begin with.
//!
//! # Why does the decoder stay in sync?
//!
//! Observe that the encoder adds a new entry *after* emitting the code
//! for the matching prefix. The decoder sees that emitted code, decodes
//! the corresponding string, and *also* knows that a new entry has just
//! been defined: it's the previous string + the first byte of the
//! current string. Both sides therefore add the same entries in the
//! same order, without the encoder ever transmitting the dictionary.
//!
//! # The "K omega K" edge case
//!
//! There's exactly one situation where the decoder sees a code *before*
//! it has added that entry: when the encoder uses an entry it has just
//! defined on the previous step. The classic example is `ABABABA`:
//!
//!   encoder emits A, then B, then defines entry X = "AB", then emits X
//!   to mean "AB", then defines Y = "BA"... but it can *also* immediately
//!   use Y when emitting the next "BAB" because it just added it.
//!
//! The decoder handles this by recognising "code == next_code_I'd_add"
//! and reconstructing the entry on the fly: it's always `prev_string +
//! prev_string[0]`. This is sometimes called the "K omega K" rule
//! (K = single byte, ω = some string).
//!
//! # Code widths
//!
//! GIF-style variable width: codes start at 9 bits and grow up to a hard
//! cap of 12 bits (4096 entries). When the dictionary fills, we go
//! "static" — keep emitting with the existing dictionary but stop adding
//! new entries. A production codec would issue a CLEAR code instead and
//! start fresh whenever ratio degrades; we keep it simple.
//!
//! # Reserved codes
//!
//!   * 0..=255  → single-byte literals (always present, 1-byte strings).
//!   * 256      → CLEAR code (resets the dictionary).
//!   * 257      → EOI (end of information).
//!   * 258..    → user-defined strings.
//!
//! # Stream layout
//!
//!   * u32 LE — original byte length (sanity check on decode).
//!   * Variable-width code stream, MSB-first within each code, codes
//!     concatenated bit-for-bit. The stream starts with a CLEAR and ends
//!     with an EOI.

use crate::bitio::{BitReader, BitWriter};

const CLEAR: u32 = 256;
const EOI: u32 = 257;
/// First user-defined dictionary code. 0..=255 are literals, 256 = CLEAR,
/// 257 = EOI, so user entries start at 258.
const FIRST_FREE: u32 = 258;
/// Hard cap on code width (in bits).
const MAX_BITS: u8 = 12;
/// Hard cap on dictionary size: 2^MAX_BITS = 4096 entries.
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

    // The dictionary maps `(parent_code, next_byte) → child_code`. We
    // represent strings *recursively* via parent links: the string for
    // code C is the string for `parent(C)` followed by `byte(C)`. This
    // lets us look up "does adding byte X to the current string produce
    // an existing entry?" in O(1) with a single hashmap query, instead
    // of materialising whole strings.
    //
    // A `HashMap` is fine at this size; a real codec would use a
    // direct-mapped table on `(parent << 8) | byte` for speed.
    use std::collections::HashMap;
    let mut dict: HashMap<(u32, u8), u32> = HashMap::with_capacity(4096);

    // `next_code` is the code we'll assign to the *next* new dictionary
    // entry. `code_bits` tracks the current code width, which grows
    // every time we cross a power-of-two boundary.
    let mut next_code = FIRST_FREE;
    let mut code_bits: u8 = 9;

    // Start with a CLEAR — convention; lets the decoder treat the
    // stream uniformly even when there's no real "reset" semantics here.
    bw.write_bits(CLEAR, code_bits);

    if input.is_empty() {
        bw.write_bits(EOI, code_bits);
        out.extend(bw.finish());
        return out;
    }

    // `current` is the code for the longest dictionary entry that
    // matches our pending lookahead. Starts as the first byte (a literal
    // is always in the dictionary).
    let mut current: u32 = input[0] as u32;
    for &b in &input[1..] {
        match dict.get(&(current, b)) {
            // current + b is already in the dictionary — extend our match.
            Some(&c) => current = c,
            // Need to emit `current` and define `current + b` as a new entry.
            None => {
                bw.write_bits(current, code_bits);
                if next_code < MAX_DICT {
                    dict.insert((current, b), next_code);
                    next_code += 1;
                    // GIF/zlib convention: increase code width *after*
                    // emitting at the boundary, not before. The decoder
                    // makes the same step in lockstep, so widths stay
                    // matched on every code.
                    if next_code == (1u32 << code_bits) && code_bits < MAX_BITS {
                        code_bits += 1;
                    }
                }
                // Restart matching from the current byte.
                current = b as u32;
            }
        }
    }
    // Flush the last in-progress entry, then mark end-of-stream.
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

    // Two parallel arrays form the dictionary. For an entry at index C:
    //   * dict_first[C] = the LAST byte of the string for C
    //   * dict_prev[C]  = the code for the string preceding that last byte
    //                     (or -1 for a single-byte literal).
    //
    // To expand a code, walk the `prev` chain back to a single-byte
    // literal and collect `first` bytes along the way (then reverse).
    let mut dict_first: Vec<u8> = (0..=255).collect();
    dict_first.extend([0u8, 0u8]); // CLEAR, EOI placeholders (never expanded).
    let mut dict_prev: Vec<i32> = (0..=255).map(|_| -1).collect();
    dict_prev.extend([-1i32, -1i32]);

    let mut out = Vec::with_capacity(original_len);

    let mut code_bits: u8 = 9;
    // `prev_code` is the previously-decoded code; we need it to know
    // what new dictionary entry to add on each step.
    let mut prev_code: Option<u32> = None;

    loop {
        let code = br.read_bits(code_bits).ok_or(LzwError::UnexpectedEof)?;
        if code == EOI {
            break;
        }
        if code == CLEAR {
            // Reset to the initial state — same as the encoder would on
            // emitting a CLEAR. (Our encoder only emits CLEAR at the
            // very start, but this branch supports streams that issue
            // it mid-stream.)
            dict_first.truncate(FIRST_FREE as usize);
            dict_prev.truncate(FIRST_FREE as usize);
            code_bits = 9;
            prev_code = None;
            continue;
        }

        let next_code = dict_first.len() as u32;

        // Figure out which string this code represents.
        let (first_byte, decoded) = if (code as usize) < dict_first.len() {
            // Normal case — just expand the existing entry.
            let bytes = expand(&dict_first, &dict_prev, code);
            (bytes[0], bytes)
        } else if code == next_code && prev_code.is_some() {
            // K omega K case: the encoder used the entry it would add
            // next, before the decoder has had a chance to add it.
            // The string is `prev_string + prev_string[0]`.
            let mut bytes = expand(&dict_first, &dict_prev, prev_code.unwrap());
            let first = bytes[0];
            bytes.push(first);
            (first, bytes)
        } else {
            // Any other "code I don't recognise" is corruption.
            return Err(LzwError::InvalidCode);
        };

        out.extend_from_slice(&decoded);

        // Add the new dictionary entry: prev_string + first_byte_of_current_string.
        // This mirrors the encoder's `dict.insert((current, b), next_code)`.
        if let Some(p) = prev_code {
            if (dict_first.len() as u32) < MAX_DICT {
                dict_first.push(first_byte);
                dict_prev.push(p as i32);
                // The decoder is always one dictionary entry behind the
                // encoder (its first read adds no entry; everything after
                // is shifted by one). The encoder bumps its code width
                // when `next_code` (post-insert) hits `2^W`. To keep us in
                // sync, we bump *one entry earlier* — when our table
                // would still be at `2^W - 1` after this insert — so the
                // next read uses the wider codes the encoder is already
                // emitting.
                if (dict_first.len() as u32) + 1 == (1u32 << code_bits)
                    && code_bits < MAX_BITS
                {
                    code_bits += 1;
                }
            }
        }
        prev_code = Some(code);
    }

    if out.len() != original_len {
        // Either the header lied or the stream was truncated. Either way
        // we'd rather fail loudly than silently return a partial buffer.
        return Err(LzwError::LengthMismatch);
    }
    Ok(out)
}

/// Expand a dictionary code into its underlying byte string.
///
/// We walk the parent-link chain back to a literal (prev = -1), collect
/// the per-node `first` bytes, then reverse — because the chain naturally
/// gives bytes in last-to-first order.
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
