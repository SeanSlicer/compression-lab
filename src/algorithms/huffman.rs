//! Canonical Huffman coding for byte streams.
//!
//! The encoder builds an optimal prefix code from byte frequencies, then
//! canonicalises the code so we only need to ship the per-symbol bit lengths
//! (not the full tree) in the header. The bit stream is preceded by:
//!
//!   * u32 LE — original byte length
//!   * u16 LE — number of distinct symbols present (0..=256)
//!   * for each present symbol: u8 byte value, u8 code length (1..=24)
//!
//! Code lengths are capped at 24 bits, which is more than enough for any
//! practical input (a perfectly skewed 4 GiB file still fits comfortably).

use std::collections::BinaryHeap;

use crate::bitio::{BitReader, BitWriter};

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
    if input.is_empty() {
        let mut out = Vec::with_capacity(6);
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        return out;
    }

    let freq = count_frequencies(input);
    let lengths = length_limited_lengths(&freq, MAX_CODE_LEN);
    let codes = canonical_codes(&lengths);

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

    let mut bw = BitWriter::with_capacity(input.len() / 2 + 4);
    if present.len() == 1 {
        // Degenerate input (all one byte) — codes are empty; nothing to write.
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

    let mut lengths = [0u8; 256];
    for i in 0..n_symbols {
        let sym = input[6 + i * 2];
        let len = input[6 + i * 2 + 1];
        if len == 0 || len > MAX_CODE_LEN {
            return Err(HuffmanError::InvalidHeader);
        }
        lengths[sym as usize] = len;
    }

    if original_len == 0 {
        return Ok(Vec::new());
    }

    // Degenerate single-symbol stream: emit `original_len` copies of it.
    if n_symbols == 1 {
        let sym = input[6];
        return Ok(vec![sym; original_len]);
    }

    let codes = canonical_codes(&lengths);

    // Decode by collecting (length, code, symbol) sorted by (length, code).
    let mut table: Vec<(u8, u32, u8)> = (0..=255u16)
        .filter_map(|s| {
            let len = lengths[s as usize];
            if len > 0 { Some((len, codes[s as usize], s as u8)) } else { None }
        })
        .collect();
    table.sort_by_key(|t| (t.0, t.1));

    // Per-length first-code/first-index for canonical decoding.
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
        code = (code + count_at[len] as u32) << 1;
    }

    let mut br = BitReader::new(&input[header_end..]);
    let mut out = Vec::with_capacity(original_len);
    while out.len() < original_len {
        let mut acc: u32 = 0;
        for len in 1..=MAX_CODE_LEN as usize {
            let bit = br.read_bit().ok_or(HuffmanError::UnexpectedEof)? as u32;
            acc = (acc << 1) | bit;
            let n = count_at[len];
            if n != 0 && acc < first_code[len] + n as u32 {
                let pos = first_index[len] + (acc - first_code[len]) as usize;
                out.push(table[pos].2);
                break;
            }
            if len == MAX_CODE_LEN as usize {
                return Err(HuffmanError::CodeLengthOverflow);
            }
        }
    }
    Ok(out)
}

fn count_frequencies(input: &[u8]) -> [u64; 256] {
    let mut f = [0u64; 256];
    for &b in input {
        f[b as usize] += 1;
    }
    f
}

/// Build code lengths via package-merge (Larmore-Hirschberg), capped at
/// `max_len`. For our 8-bit alphabet this is fast even at high caps.
fn length_limited_lengths(freq: &[u64; 256], max_len: u8) -> [u8; 256] {
    // Collect (frequency, symbol) of active symbols.
    let mut active: Vec<(u64, u8)> = (0..=255u16)
        .filter_map(|s| if freq[s as usize] > 0 { Some((freq[s as usize], s as u8)) } else { None })
        .collect();
    active.sort_by_key(|(f, _)| *f);

    let mut lengths = [0u8; 256];
    match active.len() {
        0 => return lengths,
        1 => {
            // Single symbol: assign a length of 1 (it won't be emitted in
            // bits, but the decoder needs to see *something* in the header).
            lengths[active[0].1 as usize] = 1;
            return lengths;
        }
        _ => {}
    }

    // If the natural Huffman tree would already respect max_len, just build
    // it directly — that's the fast path and the common case.
    let natural = natural_huffman_lengths(&active);
    let max = *natural.iter().max().unwrap_or(&0);
    if max <= max_len {
        for (sym, len) in &natural {
            lengths[*sym as usize] = *len;
        }
        return lengths;
    }

    // Package-merge for the length-limited case.
    package_merge(&active, max_len, &mut lengths);
    lengths
}

fn natural_huffman_lengths(active: &[(u64, u8)]) -> Vec<(u8, u8)> {
    use std::cmp::Reverse;

    #[derive(PartialEq, Eq)]
    struct Node {
        freq: u64,
        id: u32,
    }
    impl Ord for Node {
        fn cmp(&self, other: &Self) -> std::cmp::Ordering {
            self.freq.cmp(&other.freq).then_with(|| self.id.cmp(&other.id))
        }
    }
    impl PartialOrd for Node {
        fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
            Some(self.cmp(other))
        }
    }

    // Min-heap via Reverse.
    let mut heap: BinaryHeap<Reverse<Node>> = BinaryHeap::new();
    // children[i] = (left, right) child ids; symbol_of[i] = optional symbol for leaves.
    let mut children: Vec<(i32, i32)> = Vec::new();
    let mut symbol_of: Vec<Option<u8>> = Vec::new();

    for (f, sym) in active {
        let id = children.len() as u32;
        children.push((-1, -1));
        symbol_of.push(Some(*sym));
        heap.push(Reverse(Node { freq: *f, id }));
    }

    while heap.len() > 1 {
        let Reverse(a) = heap.pop().unwrap();
        let Reverse(b) = heap.pop().unwrap();
        let id = children.len() as u32;
        children.push((a.id as i32, b.id as i32));
        symbol_of.push(None);
        heap.push(Reverse(Node { freq: a.freq + b.freq, id }));
    }

    let root = heap.pop().unwrap().0.id as usize;
    let mut out = Vec::with_capacity(active.len());
    let mut stack = vec![(root, 0u8)];
    while let Some((node, depth)) = stack.pop() {
        if let Some(sym) = symbol_of[node] {
            // Edge case: single-node tree (handled above), depth could be 0;
            // assign depth 1 if so.
            out.push((sym, depth.max(1)));
        } else {
            let (l, r) = children[node];
            stack.push((l as usize, depth + 1));
            stack.push((r as usize, depth + 1));
        }
    }
    out
}

fn package_merge(active: &[(u64, u8)], max_len: u8, out: &mut [u8; 256]) {
    // Each "coin" has a numismatic value of 2^-i and a weight equal to
    // symbol frequency. We need n-1 coins of total numismatic value n-1,
    // with the smallest possible total weight.
    let n = active.len();
    // packages[level] is a list of (weight, set of symbol indices).
    // For our small alphabet (n <= 256), representing the symbol set as a
    // Vec<u32> of indices is fine.
    let mut packages: Vec<Vec<(u64, Vec<u32>)>> =
        vec![active.iter().enumerate().map(|(i, (f, _))| (*f, vec![i as u32])).collect(); max_len as usize];

    for level in (1..max_len as usize).rev() {
        // Pair up packages[level] into "packaged" items at level-1.
        let mut paired: Vec<(u64, Vec<u32>)> = Vec::with_capacity(packages[level].len() / 2);
        let mut iter = packages[level].iter();
        while let (Some(a), Some(b)) = (iter.next(), iter.next()) {
            let mut syms = a.1.clone();
            syms.extend_from_slice(&b.1);
            paired.push((a.0 + b.0, syms));
        }
        // Merge with the leaf list at the lower level and sort.
        packages[level - 1].extend(paired);
        packages[level - 1].sort_by_key(|p| p.0);
    }

    // Take the cheapest 2(n-1) items from level 0.
    let take = 2 * (n - 1);
    let chosen = &packages[0][..take.min(packages[0].len())];
    // Count how many times each symbol appears -> code length.
    let mut counts = vec![0u8; n];
    for (_, syms) in chosen {
        for s in syms {
            counts[*s as usize] = counts[*s as usize].saturating_add(1);
        }
    }
    for (i, (_, sym)) in active.iter().enumerate() {
        out[*sym as usize] = counts[i].max(1);
    }
}

/// Convert per-symbol code lengths into canonical Huffman codes.
fn canonical_codes(lengths: &[u8; 256]) -> [u32; 256] {
    let mut bl_count = [0u32; (MAX_CODE_LEN as usize) + 1];
    for &l in lengths.iter() {
        if l > 0 {
            bl_count[l as usize] += 1;
        }
    }
    let mut next_code = [0u32; (MAX_CODE_LEN as usize) + 1];
    let mut code = 0u32;
    for bits in 1..=MAX_CODE_LEN as usize {
        code = (code + bl_count[bits - 1]) << 1;
        next_code[bits] = code;
    }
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
        let data = b"the quick brown fox jumps over the lazy dog. \
                     the quick brown fox jumps over the lazy dog.";
        let e = encode(data);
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
