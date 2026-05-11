//! Canonical Huffman coding for byte streams.
//!
//! # The idea
//!
//! In a 1-byte alphabet every symbol costs the same: 8 bits. But real data
//! has skewed distributions — in English text 'e' shows up a hundred times
//! more often than 'z'. If we could spend 2 bits on 'e' and 12 bits on 'z',
//! and the average came out below 8, we'd win.
//!
//! Huffman coding builds the *optimal* such code among all prefix codes (no
//! codeword is a prefix of another, so the decoder never needs separators).
//! The classic algorithm: repeatedly merge the two least-frequent symbols
//! into a meta-symbol whose frequency is their sum. The depth of a symbol
//! in the resulting binary tree is its code length. Information theory
//! guarantees you can't do better than ≈ -log2(p) bits per symbol of
//! probability p.
//!
//! # Canonical form
//!
//! Storing the actual tree in the file header is wasteful. **Canonical
//! Huffman** observes that, given each symbol's code *length*, the actual
//! bit patterns are determined up to one trivial convention. So we ship
//! only the lengths and reconstruct identical codes on both sides. This
//! cuts the header from ~hundreds of bytes to ~one byte per present symbol.
//!
//! The reconstruction rule: assign codes in order of (length asc, symbol
//! asc), starting at 0, incrementing by 1 within a length, and shifting
//! left by 1 when the length increases. Concretely:
//!
//! ```text
//! lengths = [2, 2, 2, 3, 3]
//! codes   = [00, 01, 10, 110, 111]
//! ```
//!
//! # Length limiting
//!
//! With 8-bit symbols the natural Huffman tree can in principle reach
//! depth 255 (e.g. on a Fibonacci-frequency distribution). That breaks
//! fixed-width decode tables. We cap at 24 bits, which is enough for any
//! realistic byte distribution. If the natural tree exceeds the cap, we
//! fall back to the **package-merge** algorithm (Larmore-Hirschberg) which
//! finds the optimal length-limited code.
//!
//! # Stream layout
//!
//!   * u32 LE — original byte length (needed because the bit stream has
//!              no end marker; we just decode `original_len` symbols).
//!   * u16 LE — number of distinct symbols present (0..=256).
//!   * for each present symbol: u8 byte value, u8 code length (1..=24).
//!   * packed bit stream.
//!
//! Empty input is a length-0 stream with zero symbols. A single-symbol
//! input is also a special case (code length "0" would be ambiguous, so
//! we assign length 1 and rely on the decoder to special-case it).

use std::collections::BinaryHeap;

use crate::bitio::{BitReader, BitWriter};

/// Hard ceiling on per-symbol code length. 24 bits comfortably fits any
/// realistic byte distribution and keeps the decode table small. Deflate
/// uses 15; gzip uses 15; we splurge to 24 because we can.
const MAX_CODE_LEN: u8 = 24;

#[derive(Debug)]
pub enum HuffmanError {
    UnexpectedEof,
    InvalidHeader,
    CodeLengthOverflow,
}

impl std::fmt::Display for HuffmanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnexpectedEof => f.write_str("unexpected end of Huffman stream"),
            Self::InvalidHeader => f.write_str("malformed Huffman header"),
            Self::CodeLengthOverflow => f.write_str("code length exceeded 24 bits"),
        }
    }
}

impl std::error::Error for HuffmanError {}

pub fn encode(input: &[u8]) -> Vec<u8> {
    // --- Special case: empty input ---
    // We still emit a valid (length=0, n_symbols=0) header so the decoder
    // has something well-formed to parse.
    if input.is_empty() {
        let mut out = Vec::with_capacity(6);
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        return out;
    }

    // --- Step 1: count how often each byte value appears ---
    let freq = count_frequencies(input);

    // --- Step 2: derive optimal code lengths ---
    // Bounded at MAX_CODE_LEN bits per code so a hostile/pathological input
    // can't blow up our decode table.
    let lengths = length_limited_lengths(&freq, MAX_CODE_LEN);

    // --- Step 3: turn lengths into actual bit patterns ---
    // Canonical assignment means both encoder and decoder will agree on
    // the codes given only the lengths.
    let codes = canonical_codes(&lengths);

    // --- Step 4: build the header ---
    // Only symbols that actually appear get an entry. For an alphabet of
    // size 256 this saves ~zero on full-spectrum input but a lot on small
    // / specialised inputs (e.g. DNA: 4 symbols ⇒ 4 header entries).
    let present: Vec<(u8, u8)> = (0..=255u16)
        .filter_map(|s| {
            let len = lengths[s as usize];
            if len > 0 { Some((s as u8, len)) } else { None }
        })
        .collect();

    let mut out = Vec::with_capacity(input.len() / 2 + 16);
    out.extend_from_slice(&(input.len() as u32).to_le_bytes());
    out.extend_from_slice(&(present.len() as u16).to_le_bytes());
    for (sym, len) in &present {
        out.push(*sym);
        out.push(*len);
    }

    // --- Step 5: emit the bit stream ---
    let mut bw = BitWriter::with_capacity(input.len() / 2 + 4);
    if present.len() == 1 {
        // Degenerate case: only one distinct byte value. Its code would
        // have length 0, which is nonsense; instead we emit nothing in the
        // bit stream and let the decoder replay `original_len` copies of
        // the single header symbol.
    } else {
        for &b in input {
            let len = lengths[b as usize];
            let code = codes[b as usize];
            bw.write_bits(code, len);
        }
    }
    out.extend(bw.finish());
    out
}

pub fn decode(input: &[u8]) -> Result<Vec<u8>, HuffmanError> {
    // --- Parse fixed-size header ---
    if input.len() < 6 {
        return Err(HuffmanError::UnexpectedEof);
    }
    let original_len = u32::from_le_bytes(input[0..4].try_into().unwrap()) as usize;
    let n_symbols = u16::from_le_bytes(input[4..6].try_into().unwrap()) as usize;
    if n_symbols > 256 {
        return Err(HuffmanError::InvalidHeader);
    }

    let header_end = 6 + n_symbols * 2;
    if input.len() < header_end {
        return Err(HuffmanError::UnexpectedEof);
    }

    // --- Parse the (symbol, length) table back into a dense array ---
    let mut lengths = [0u8; 256];
    for i in 0..n_symbols {
        let sym = input[6 + i * 2];
        let len = input[6 + i * 2 + 1];
        if len == 0 || len > MAX_CODE_LEN {
            return Err(HuffmanError::InvalidHeader);
        }
        lengths[sym as usize] = len;
    }

    // Special-case the two degenerate inputs the encoder handles specially.
    if original_len == 0 {
        return Ok(Vec::new());
    }
    if n_symbols == 1 {
        // No bit stream — just replay the one symbol from the header.
        let sym = input[6];
        return Ok(vec![sym; original_len]);
    }

    // --- Rebuild the canonical codes on the decoder side ---
    let codes = canonical_codes(&lengths);

    // Build a (length, code, symbol) table sorted by (length, code) — this
    // ordering is what canonical Huffman decoding relies on so we can
    // compute the symbol from `(length, code - first_code_of_length)`
    // without a per-symbol search.
    let mut table: Vec<(u8, u32, u8)> = (0..=255u16)
        .filter_map(|s| {
            let len = lengths[s as usize];
            if len > 0 { Some((len, codes[s as usize], s as u8)) } else { None }
        })
        .collect();
    table.sort_by_key(|t| (t.0, t.1));

    // For each code length L, precompute:
    //   * count_at[L]   = number of codes of that length
    //   * first_code[L] = the smallest code with that length
    //   * first_index[L] = position in `table` where length-L codes start
    //
    // These three together let us decode any code in O(L) bit-reads with
    // no tree traversal: read bits one at a time, and the moment the
    // accumulator falls inside [first_code[L], first_code[L] + count_at[L])
    // we know the length and the index into `table`.
    let mut first_code = [0u32; (MAX_CODE_LEN as usize) + 1];
    let mut first_index = [0usize; (MAX_CODE_LEN as usize) + 1];
    let mut count_at = [0usize; (MAX_CODE_LEN as usize) + 1];
    for &(len, _, _) in &table {
        count_at[len as usize] += 1;
    }
    let mut code = 0u32;
    let mut idx = 0usize;
    for len in 1..=MAX_CODE_LEN as usize {
        first_code[len] = code;
        first_index[len] = idx;
        idx += count_at[len];
        // Shifting left by 1 when length increases is exactly what
        // canonical assignment does on the encode side, so both stay in
        // lockstep.
        code = (code + count_at[len] as u32) << 1;
    }

    // --- Main decode loop ---
    let mut br = BitReader::new(&input[header_end..]);
    let mut out = Vec::with_capacity(original_len);
    while out.len() < original_len {
        let mut acc: u32 = 0;
        for len in 1..=MAX_CODE_LEN as usize {
            // Read one more bit and shift it into the accumulator.
            let bit = br.read_bit().ok_or(HuffmanError::UnexpectedEof)? as u32;
            acc = (acc << 1) | bit;
            let n = count_at[len];
            // Does this exact bit-length range contain our accumulator?
            // If so, the offset inside the range maps directly to the
            // symbol via `table`.
            if n != 0 && acc < first_code[len] + n as u32 {
                let pos = first_index[len] + (acc - first_code[len]) as usize;
                out.push(table[pos].2);
                break;
            }
            if len == MAX_CODE_LEN as usize {
                // We read MAX_CODE_LEN bits and never matched — the
                // stream is corrupt or the lengths table is inconsistent.
                return Err(HuffmanError::CodeLengthOverflow);
            }
        }
    }
    Ok(out)
}

/// Tally byte frequencies in one pass.
fn count_frequencies(input: &[u8]) -> [u64; 256] {
    let mut f = [0u64; 256];
    for &b in input {
        f[b as usize] += 1;
    }
    f
}

/// Build per-symbol code lengths, capped at `max_len`.
///
/// Strategy: try the natural Huffman tree first (cheap, optimal). If its
/// deepest leaf exceeds the cap, fall back to package-merge.
fn length_limited_lengths(freq: &[u64; 256], max_len: u8) -> [u8; 256] {
    // Gather the symbols that actually appear, sorted by frequency. The
    // sort isn't required for correctness but makes the iteration order
    // deterministic, which makes test output stable.
    let mut active: Vec<(u64, u8)> = (0..=255u16)
        .filter_map(|s| if freq[s as usize] > 0 { Some((freq[s as usize], s as u8)) } else { None })
        .collect();
    active.sort_by_key(|(f, _)| *f);

    let mut lengths = [0u8; 256];
    match active.len() {
        // Empty input — caller already short-circuited, but defend.
        0 => return lengths,
        // Single symbol — there's no meaningful code length, but the
        // header format requires a non-zero length so we pick 1.
        // Encoder/decoder both special-case n_symbols == 1.
        1 => {
            lengths[active[0].1 as usize] = 1;
            return lengths;
        }
        _ => {}
    }

    // --- Fast path: natural Huffman ---
    // For "well-behaved" distributions this is always within the cap, so
    // we pay package-merge's cost only when we have to.
    let natural = natural_huffman_lengths(&active);
    let max = natural.iter().map(|(_, len)| *len).max().unwrap_or(0);
    if max <= max_len {
        for (sym, len) in &natural {
            lengths[*sym as usize] = *len;
        }
        return lengths;
    }

    // --- Slow path: length-limited optimal ---
    package_merge(&active, max_len, &mut lengths);
    lengths
}

/// Build a Huffman tree and return each symbol's depth (= code length).
///
/// Standard algorithm: maintain a min-heap of nodes keyed on frequency.
/// Pop two cheapest, push their parent. After n-1 merges the heap
/// contains the root. Each leaf's depth becomes its code length.
fn natural_huffman_lengths(active: &[(u64, u8)]) -> Vec<(u8, u8)> {
    use std::cmp::Reverse;

    // We use indices instead of Box<Node> to keep the data structure flat
    // and the borrow checker happy. `children[i]` is the (left, right)
    // child pair for node i; -1 marks "leaf, no children". `symbol_of[i]`
    // is the byte value for leaves, `None` for internal nodes.
    #[derive(PartialEq, Eq)]
    struct Node {
        freq: u64,
        id: u32,
    }
    impl Ord for Node {
        fn cmp(&self, other: &Self) -> std::cmp::Ordering {
            // Tie-break on id so the order is fully deterministic. Different
            // tie-breaks can produce different (but equally optimal) trees.
            self.freq.cmp(&other.freq).then_with(|| self.id.cmp(&other.id))
        }
    }
    impl PartialOrd for Node {
        fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
            Some(self.cmp(other))
        }
    }

    // BinaryHeap is a max-heap; wrap in Reverse for min-heap behaviour.
    let mut heap: BinaryHeap<Reverse<Node>> = BinaryHeap::new();
    let mut children: Vec<(i32, i32)> = Vec::new();
    let mut symbol_of: Vec<Option<u8>> = Vec::new();

    // Seed the heap with one leaf per active symbol.
    for (f, sym) in active {
        let id = children.len() as u32;
        children.push((-1, -1));
        symbol_of.push(Some(*sym));
        heap.push(Reverse(Node { freq: *f, id }));
    }

    // Repeatedly merge the two cheapest nodes into an internal parent.
    // After (n - 1) merges only the root remains.
    while heap.len() > 1 {
        let Reverse(a) = heap.pop().unwrap();
        let Reverse(b) = heap.pop().unwrap();
        let id = children.len() as u32;
        children.push((a.id as i32, b.id as i32));
        symbol_of.push(None);
        heap.push(Reverse(Node { freq: a.freq + b.freq, id }));
    }

    // Walk the tree to compute leaf depths. Iterative to avoid stack
    // overflow on very deep / pathological trees.
    let root = heap.pop().unwrap().0.id as usize;
    let mut out = Vec::with_capacity(active.len());
    let mut stack = vec![(root, 0u8)];
    while let Some((node, depth)) = stack.pop() {
        if let Some(sym) = symbol_of[node] {
            // Guard for the impossible-here single-leaf case (depth 0):
            // assign 1 so we never return a zero-length code.
            out.push((sym, depth.max(1)));
        } else {
            let (l, r) = children[node];
            stack.push((l as usize, depth + 1));
            stack.push((r as usize, depth + 1));
        }
    }
    out
}

/// Package-merge (a.k.a. Larmore-Hirschberg) — optimal length-limited
/// prefix coding.
///
/// # The "coin collector" framing
///
/// Imagine each symbol is a *coin denomination*, with numismatic value
/// `2^-L` at level L (L ∈ 1..=max_len) and weight = symbol frequency.
/// We must pay an amount of (n-1) using exactly (2n-2) coins, minimising
/// total weight. Each time symbol s appears in the chosen multiset, its
/// code length grows by 1. Selecting the optimal multiset turns out to
/// produce the optimal length-limited code.
///
/// The algorithm builds, level by level, the cheapest packages available
/// at each numismatic value, then picks the cheapest 2(n-1) of them.
fn package_merge(active: &[(u64, u8)], max_len: u8, out: &mut [u8; 256]) {
    let n = active.len();
    // packages[level] = list of (combined_weight, symbol_indices) for the
    // items available at numismatic value 2^-(level+1).
    //
    // We start every level seeded with the n original "single coin" items.
    // (Conceptually only the deepest level needs seeding, but seeding
    // every level lets us write the merge loop uniformly.)
    let mut packages: Vec<Vec<(u64, Vec<u32>)>> =
        vec![active.iter().enumerate().map(|(i, (f, _))| (*f, vec![i as u32])).collect(); max_len as usize];

    // Walk levels from deepest to shallowest, pairing consecutive items
    // to form "packages" promoted to the next-shallower level. The merge
    // with the original seed list keeps single coins available alongside
    // the larger packages.
    for level in (1..max_len as usize).rev() {
        let mut paired: Vec<(u64, Vec<u32>)> = Vec::with_capacity(packages[level].len() / 2);
        let mut iter = packages[level].iter();
        while let (Some(a), Some(b)) = (iter.next(), iter.next()) {
            let mut syms = a.1.clone();
            syms.extend_from_slice(&b.1);
            paired.push((a.0 + b.0, syms));
        }
        packages[level - 1].extend(paired);
        packages[level - 1].sort_by_key(|p| p.0);
    }

    // The 2(n-1) cheapest items at the top level form our chosen multiset.
    let take = 2 * (n - 1);
    let chosen = &packages[0][..take.min(packages[0].len())];

    // Count occurrences of each symbol in the chosen multiset — that's
    // the code length we wanted.
    let mut counts = vec![0u8; n];
    for (_, syms) in chosen {
        for s in syms {
            counts[*s as usize] = counts[*s as usize].saturating_add(1);
        }
    }
    for (i, (_, sym)) in active.iter().enumerate() {
        // `.max(1)` defends against rare degenerate seedings.
        out[*sym as usize] = counts[i].max(1);
    }
}

/// Convert per-symbol code lengths into canonical Huffman codes.
///
/// The recipe is straight out of the Deflate RFC (section 3.2.2). The
/// invariant is: codes are assigned in increasing (length, symbol) order,
/// starting at 0, incrementing by 1 within a length, and shifting left
/// by 1 each time the length grows. The bookkeeping below is the
/// canonical "step 2 + step 3" of that recipe rolled into a single pass.
fn canonical_codes(lengths: &[u8; 256]) -> [u32; 256] {
    // bl_count[L] = how many symbols have code length L.
    let mut bl_count = [0u32; (MAX_CODE_LEN as usize) + 1];
    for &l in lengths.iter() {
        if l > 0 {
            bl_count[l as usize] += 1;
        }
    }

    // next_code[L] = the next available code for length L. Computed by
    // the canonical recurrence: next_code[L] = (next_code[L-1] +
    // bl_count[L-1]) << 1.
    let mut next_code = [0u32; (MAX_CODE_LEN as usize) + 1];
    let mut code = 0u32;
    for bits in 1..=MAX_CODE_LEN as usize {
        code = (code + bl_count[bits - 1]) << 1;
        next_code[bits] = code;
    }

    // Walk symbols in ascending order; this gives each its canonical code.
    // We sweep the symbol index, not the (length, symbol) pair, because
    // within a length the spec says "lowest symbol gets lowest code" —
    // which is exactly the natural order here.
    let mut codes = [0u32; 256];
    for sym in 0..256 {
        let l = lengths[sym] as usize;
        if l != 0 {
            codes[sym] = next_code[l];
            next_code[l] += 1;
        }
    }
    codes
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
    fn single_byte_repeated() {
        let data = vec![0xABu8; 500];
        let e = encode(&data);
        assert_eq!(decode(&e).unwrap(), data);
    }

    #[test]
    fn ascii_text() {
        // The header costs 6 + 2*n_unique bytes, so very short inputs can
        // legitimately fail to compress (the header overhead dominates).
        // Bulk the input up to where the per-byte savings clearly beat
        // that fixed cost.
        let phrase: &[u8] = b"the quick brown fox jumps over the lazy dog. ";
        let mut data = Vec::new();
        for _ in 0..20 {
            data.extend_from_slice(phrase);
        }
        let e = encode(&data);
        assert_eq!(decode(&e).unwrap(), data);
        assert!(e.len() < data.len());
    }

    #[test]
    fn skewed_distribution() {
        let mut data = Vec::new();
        data.extend(std::iter::repeat(b'a').take(5000));
        data.extend(std::iter::repeat(b'b').take(50));
        data.extend(std::iter::repeat(b'c').take(5));
        let e = encode(&data);
        assert_eq!(decode(&e).unwrap(), data);
        assert!(e.len() * 4 < data.len()); // should be heavily compressed
    }

    #[test]
    fn full_byte_alphabet() {
        let data: Vec<u8> = (0..=255u16).flat_map(|i| {
            std::iter::repeat(i as u8).take(((i * 7 + 3) % 17) as usize + 1)
        }).collect();
        let e = encode(&data);
        assert_eq!(decode(&e).unwrap(), data);
    }
}
