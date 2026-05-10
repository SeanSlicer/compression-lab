//! Sliding-window LZ77 (LZSS variant).
//!
//! # The idea
//!
//! Where Huffman exploits skew in *byte frequencies*, LZ77 exploits the
//! repetition of *phrases*. The encoder maintains a "sliding window" of
//! recently-seen input; for each new position, it looks for the longest
//! matching substring within that window and emits a back-reference
//! `(distance, length)` instead of the raw bytes. The whole file is
//! decoded by replaying these instructions: "copy 17 bytes from 234
//! positions back" expands the same 17 bytes as if they had been written
//! literally.
//!
//! LZ77's strength is that it makes *no* assumption about the byte
//! distribution. It works just as well on a hex-dump of an ELF binary
//! as on English prose, as long as something repeats.
//!
//! # LZSS, not raw LZ77
//!
//! Raw LZ77 emits a 3-tuple per token: `(distance, length, next_literal)`.
//! That wastes bits whenever there's no useful match: you still pay for
//! a useless distance+length pair. LZSS, the variant we implement here,
//! prepends a single tag bit per token saying "literal or match", so
//! literals cost ~1 byte + 1/8 bit and matches cost ~2 bytes + 1/8 bit.
//!
//! # Choice of window & match sizes
//!
//! Real codecs use 32 KiB windows and up to 258-byte matches (Deflate)
//! or megabyte-sized windows (zstd, LZMA). We use a much smaller window
//! to keep the code readable and the encoded byte layout obvious in a
//! hex dump:
//!
//!   * Window:    4096 bytes  (12-bit offset, range 1..=4096)
//!   * Look-ahead: 18 bytes   (4-bit length field, biased by +3 → 3..=18)
//!
//! Packed into 16 bits as `offset12 | length4` (little-endian).
//!
//! # Stream layout
//!
//!   * u32 LE — original byte length.
//!   * Repeating: 1 tag byte + 8 items.
//!     - tag bit i = 1  → next item is one literal byte.
//!     - tag bit i = 0  → next item is a 16-bit packed back-reference.
//!     (Bits are read LSB-first within the tag byte.)
//!
//! The original length is stored explicitly so we know when to stop —
//! the final tag group may be partially used and we can't recover its
//! "used items" count from the byte count alone.

/// 4 KiB sliding window. Offsets fit in 12 bits (1..=4096).
const WINDOW_SIZE: usize = 4096;

/// Below 3 bytes, a match costs more than emitting literals. So the
/// minimum match is 3 and we bias the length field by this value.
const MIN_MATCH: usize = 3;

/// The 4-bit length field stores `length - MIN_MATCH`, so the largest
/// representable match is `3 + 15 = 18` bytes. Longer runs get split
/// across multiple back-references.
const MAX_MATCH: usize = MIN_MATCH + 15;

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

/// Encode `input` using LZSS-style LZ77.
///
/// At each position the encoder asks: "is there a useful match starting
/// here?" — using a hash table keyed on the 3-byte prefix to find
/// candidate previous occurrences quickly. If the longest such match is
/// at least MIN_MATCH bytes, we emit it; otherwise we emit a literal.
pub fn encode(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len() / 2 + 4);
    out.extend_from_slice(&(input.len() as u32).to_le_bytes());

    if input.is_empty() {
        return out;
    }

    // --- Hash chain data structures ---
    //
    // We can't afford to compare against every position in the window for
    // every byte (that's O(n * window) — too slow). Instead we hash the
    // 3-byte prefix at each position and bucket positions sharing a hash.
    //
    //   * head[h]   = most recent position whose 3-byte prefix hashes to h.
    //   * prev[p]   = position immediately before p that shares its hash.
    //
    // `prev` is indexed modulo WINDOW_SIZE since older entries fall off the
    // window anyway; this keeps `prev` to a tiny 16 KiB. `i32::MIN` is the
    // "no such entry" sentinel — negative enough that the window-bounds
    // check below filters it out without a separate `is_some` flag.
    const HASH_BITS: u32 = 13;
    const HASH_SIZE: usize = 1 << HASH_BITS;
    const HASH_MASK: u32 = (1 << HASH_BITS) - 1;
    let mut head = vec![i32::MIN; HASH_SIZE];
    let mut prev = vec![i32::MIN; WINDOW_SIZE];

    // Cheap-but-decent hash on 3 bytes. The multiply-by-Knuth's-constant
    // distributes hash buckets well enough on real text/binary input.
    let hash3 = |a: u8, b: u8, c: u8| -> usize {
        let v = (a as u32) ^ ((b as u32) << 5) ^ ((c as u32) << 11);
        ((v.wrapping_mul(2654435761)) & HASH_MASK) as usize
    };

    // Tokens accumulate in groups of 8, so we can emit one tag byte
    // describing the whole group at once.
    let mut pending: Vec<Token> = Vec::with_capacity(8);
    let mut i = 0usize;
    while i < input.len() {
        // Need at least MIN_MATCH bytes left to even try a match.
        let (best_off, best_len) = if i + MIN_MATCH <= input.len() {
            find_match(input, i, &head, &prev, hash3)
        } else {
            (0, 0)
        };

        if best_len >= MIN_MATCH {
            // --- Emit a match token ---
            pending.push(Token::Match { offset: best_off as u16, length: best_len as u8 });
            // Insert every position covered by the match into the hash
            // chain. Skipping this would leave the future encoder blind to
            // potential matches that overlap with what we just emitted.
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
            // --- Emit a literal token ---
            pending.push(Token::Lit(input[i]));
            if i + MIN_MATCH <= input.len() {
                let h = hash3(input[i], input[i + 1], input[i + 2]);
                prev[i & (WINDOW_SIZE - 1)] = head[h];
                head[h] = i as i32;
            }
            i += 1;
        }

        // Flush a full group as soon as we have 8 tokens. The final
        // partial group is flushed after the loop.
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

    // We decode until we've reconstructed `original_len` bytes — *not*
    // until we run out of input — because the final tag group may have
    // fewer than 8 meaningful items.
    while out.len() < original_len {
        if p >= input.len() {
            return Err(Lz77Error::UnexpectedEof);
        }
        let tag = input[p];
        p += 1;
        for bit in 0..8 {
            if out.len() >= original_len {
                // Final partial group — break out without consuming
                // the unused trailing tag bits.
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
                // Unpack the 16-bit back-reference. Layout: top 12 bits
                // are the offset, low 4 bits are `length - MIN_MATCH`.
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
                    // Either the encoder is buggy or the stream is
                    // corrupted — a reference can never point before
                    // the start of the decoded output.
                    return Err(Lz77Error::InvalidReference);
                }
                let start = out.len() - offset;
                // Byte-by-byte copy is *intentional* — it lets us handle
                // the "run extension" case where length > offset. E.g.
                // offset=1, length=5 means "copy the byte 1 back five
                // times", which expands `[x]` into `[x, x, x, x, x, x]`.
                // A bulk memcpy would either read uninitialised memory
                // or refuse to alias source and destination.
                for k in 0..length {
                    let b = out[start + k];
                    out.push(b);
                }
            }
        }
    }
    Ok(out)
}

/// In-memory token between the match search and the byte emitter.
enum Token {
    Lit(u8),
    Match { offset: u16, length: u8 },
}

/// Emit one tag group: tag byte + 1..=8 items.
fn flush_group(tokens: &[Token], out: &mut Vec<u8>) {
    // Build the tag byte first by setting bit i for each literal token.
    // Bit ordering is LSB-first, matching the decoder's `(tag >> bit) & 1`.
    let mut tag = 0u8;
    for (i, t) in tokens.iter().enumerate() {
        if matches!(t, Token::Lit(_)) {
            tag |= 1 << i;
        }
    }
    out.push(tag);
    // Now the payload for each token in order.
    for t in tokens {
        match *t {
            Token::Lit(b) => out.push(b),
            Token::Match { offset, length } => {
                // Bias length down so it fits in 4 bits.
                let len_field = (length as u16) - MIN_MATCH as u16;
                // Pack as `offset12 | length4`, little-endian.
                let packed = (offset << 4) | (len_field & 0x0F);
                out.push((packed & 0xFF) as u8);
                out.push((packed >> 8) as u8);
            }
        }
    }
}

/// Walk the hash chain rooted at the 3-byte prefix of `input[pos..]` and
/// return the (offset, length) of the longest match found, or (0, 0) if
/// no MIN_MATCH-or-better match exists in the current window.
///
/// We bound the chain walk at 64 entries: an unbounded walk would give a
/// slightly better ratio on highly repetitive data but at quadratic cost
/// (consider a million-byte file of all 'a's — every position would walk
/// every earlier position). 64 is the classic Deflate "fast" preset value.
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

    // Search budget: how many chain entries we're willing to inspect.
    let mut chain_budget = 64;

    // Positions older than `pos - WINDOW_SIZE` have fallen off the window
    // and can't be referenced. Computed in i32 because `head` uses signed
    // sentinels.
    let min_pos_i32 = pos as i32 - WINDOW_SIZE as i32;

    while cur >= 0 && cur > min_pos_i32 && chain_budget > 0 {
        chain_budget -= 1;
        let start = cur as usize;

        // Theoretical upper bound on how long this match could possibly be.
        // If it's already <= best_len, this candidate can't improve us, so
        // skip the byte comparison entirely.
        let max_possible = (input.len() - pos).min(MAX_MATCH);
        if max_possible <= best_len {
            cur = prev[start & (WINDOW_SIZE - 1)];
            continue;
        }

        // Count matching prefix bytes.
        let mut k = 0;
        while k < max_possible && input[start + k] == input[pos + k] {
            k += 1;
        }
        if k > best_len {
            best_len = k;
            best_off = pos - start;
            // Found a maximum-length match — no point looking further.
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
