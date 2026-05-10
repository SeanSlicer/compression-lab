//! PackBits-style Run-Length Encoding.
//!
//! # The idea
//!
//! RLE is the simplest compression scheme that gives a real ratio on real
//! data: any time the input repeats the same byte, we replace the repetition
//! with a (count, byte) pair. It's perfect for bitmaps, paint-bucket fills,
//! line-art icons — anything with flat regions of identical pixels.
//!
//! The naive encoding `[(count, byte), (count, byte), ...]` has a nasty
//! failure mode: incompressible input doubles in size, because every byte
//! becomes a `(1, byte)` pair. PackBits — the variant Apple shipped with
//! MacPaint and that ended up in the TIFF spec — fixes this with a clever
//! signed-control-byte framing that lets us mix "literal blocks" and "runs"
//! in the same stream.
//!
//! # The framing
//!
//! Output is a sequence of "packets". Each packet starts with a control
//! byte interpreted as a signed `i8`:
//!
//! * `n >= 0` → copy the next `n + 1` literal bytes verbatim.
//!              (Range: 0..=127 ⇒ 1..=128 literals.)
//! * `n <  0` → repeat the next single byte `1 - n` times.
//!              (Range: -1 ⇒ 2 copies, -127 ⇒ 128 copies.)
//! * `-128`   → reserved / no-op. Never emitted. Treated as a stream error.
//!
//! Why split the negative-range that way? Because `1 - (-127) = 128`, which
//! is the largest run we can describe in one packet. And by reserving -128
//! (whose negation would overflow `i8`), the two ranges stay perfectly
//! symmetric in size (128 each).
//!
//! # Worst case
//!
//! For genuinely random input we emit ⌈N/128⌉ literal packets, each with a
//! one-byte header. That's ~0.78% overhead — basically free. Compare with
//! naive (count, byte) RLE which would double the size.
//!
//! # Examples
//!
//! ```
//! use compression_lab::algorithms::rle;
//! let data = b"aaaabbbcdddd";
//! let encoded = rle::encode(data);
//! assert_eq!(rle::decode(&encoded).unwrap(), data);
//! ```

use std::fmt;

/// Largest run a single packet can describe (in bytes). Determined by the
/// signed control byte: 1 - (-127) = 128.
const MAX_RUN: usize = 128;

/// Largest literal block a single packet can describe. Determined by the
/// positive side of the signed control byte: 127 + 1 = 128.
const MAX_LITERAL: usize = 128;

/// Minimum run length we bother encoding as a run. A run packet costs 2
/// bytes (control + payload); a 2-byte run would also cost 2 bytes as a
/// literal block (control + 2 payload, but the next byte's literal would
/// have continued the same block anyway, so it's effectively 2). Below 3
/// the run encoding is strictly worse or neutral, so the tie-breaker goes
/// to literals (which can be coalesced with neighbours).
const MIN_RUN: usize = 3;

#[derive(Debug)]
pub enum RleError {
    /// A control byte announced more data than the buffer contained.
    UnexpectedEof,
    /// Reserved control byte (-128) seen in the stream.
    ReservedControlByte,
}

impl fmt::Display for RleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RleError::UnexpectedEof => f.write_str("unexpected end of RLE stream"),
            RleError::ReservedControlByte => f.write_str("reserved control byte 0x80 in stream"),
        }
    }
}

impl std::error::Error for RleError {}

/// Encode `input` using PackBits-style RLE.
///
/// The encoder walks the input left-to-right. At each position it decides
/// whether the *next* packet should be a run or a literal block:
///
/// 1. Peek at how long a run starts here. If it's >= MIN_RUN, emit a run
///    packet for it.
/// 2. Otherwise, scan forward collecting bytes into a literal block until
///    either we hit MAX_LITERAL or we spot the start of a long-enough run
///    (which deserves its own packet).
pub fn encode(input: &[u8]) -> Vec<u8> {
    // Upper bound: output is never more than ~1.008 * input on incompressible
    // data, and usually much smaller. Reserve `input.len()` and let the Vec
    // grow if needed; this avoids a reallocation in the common case.
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        // --- Step 1: probe for a run starting at i ---
        // We greedily extend as long as bytes match and we haven't hit the
        // MAX_RUN cap (which would require splitting across packets anyway).
        let run_byte = input[i];
        let mut run_end = i + 1;
        while run_end < input.len()
            && input[run_end] == run_byte
            && run_end - i < MAX_RUN
        {
            run_end += 1;
        }
        let run_len = run_end - i;

        if run_len >= MIN_RUN {
            // --- Step 2a: emit a run packet ---
            // Control byte is `1 - run_len`, which lives in -127..=-2 for
            // run_len in 3..=128. Cast through i8 then to u8 so the bit
            // pattern is preserved (two's complement).
            out.push(((1i32 - run_len as i32) as i8) as u8);
            out.push(run_byte);
            i = run_end;
        } else {
            // --- Step 2b: emit a literal block ---
            // Walk forward, one byte at a time, until either:
            //   (a) we'd exceed MAX_LITERAL, or
            //   (b) we spot the start of a >= MIN_RUN run (which is better
            //       served by its own run packet — so we cut the literal
            //       block here and let the outer loop pick up the run).
            let lit_start = i;
            while i < input.len() && i - lit_start < MAX_LITERAL {
                // Look ahead up to MIN_RUN bytes to see if a run starts here.
                // Tight inner bound (`look - i < MIN_RUN`) keeps this O(1)
                // per outer iteration, so the encoder stays linear.
                let mut look = i + 1;
                while look < input.len()
                    && input[look] == input[i]
                    && look - i < MIN_RUN
                {
                    look += 1;
                }
                if look - i >= MIN_RUN {
                    break;
                }
                i += 1;
            }
            let lit_len = i - lit_start;
            // Literal control byte is `lit_len - 1`: 0..=127 for 1..=128.
            out.push((lit_len as i32 - 1) as i8 as u8);
            out.extend_from_slice(&input[lit_start..i]);
        }
    }
    out
}

/// Decode an RLE-encoded buffer produced by [`encode`].
///
/// The decoder is dramatically simpler than the encoder: every step is
/// determined by the next control byte, and there's no look-ahead.
pub fn decode(input: &[u8]) -> Result<Vec<u8>, RleError> {
    // Output is at minimum the same size as input (literal-only stream) and
    // at maximum 64x larger (every byte expands into a 128-run packet's
    // payload). 2x is a reasonable starting estimate.
    let mut out = Vec::with_capacity(input.len() * 2);
    let mut i = 0;
    while i < input.len() {
        let ctrl = input[i] as i8;
        i += 1;
        if ctrl >= 0 {
            // Literal packet: next (ctrl + 1) bytes are copied verbatim.
            let n = ctrl as usize + 1;
            if i + n > input.len() {
                return Err(RleError::UnexpectedEof);
            }
            out.extend_from_slice(&input[i..i + n]);
            i += n;
        } else if ctrl == -128 {
            // Reserved by the PackBits spec. The encoder above never emits
            // it; seeing it on the wire means the stream is corrupt or was
            // produced by a noncompliant encoder.
            return Err(RleError::ReservedControlByte);
        } else {
            // Run packet: repeat the next single byte (1 - ctrl) times.
            // ctrl is in -127..=-1 so (1 - ctrl) is in 2..=128.
            let n = 1 - ctrl as i32;
            if i >= input.len() {
                return Err(RleError::UnexpectedEof);
            }
            let b = input[i];
            i += 1;
            out.extend(std::iter::repeat(b).take(n as usize));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_roundtrip() {
        assert!(encode(b"").is_empty());
        assert_eq!(decode(b"").unwrap(), b"");
    }

    #[test]
    fn single_byte() {
        let e = encode(b"a");
        assert_eq!(decode(&e).unwrap(), b"a");
    }

    #[test]
    fn long_run() {
        let data = vec![0x42u8; 300];
        let e = encode(&data);
        // 300 bytes -> three runs of 128, 128, 44 -> 6 bytes of output.
        assert!(e.len() <= 8);
        assert_eq!(decode(&e).unwrap(), data);
    }

    #[test]
    fn mixed_literal_and_run() {
        let data = b"abcaaaaaadef";
        let e = encode(data);
        let d = decode(&e).unwrap();
        assert_eq!(d, data);
    }

    #[test]
    fn incompressible_overhead_is_bounded() {
        // 1000 random-looking bytes: output should stay below 1008 bytes
        // (one control byte per 128-literal block).
        let data: Vec<u8> = (0..1000u32).map(|i| (i * 1664525 + 1013904223) as u8).collect();
        let e = encode(&data);
        assert_eq!(decode(&e).unwrap(), data);
        assert!(e.len() <= data.len() + (data.len() / 128) + 2);
    }
}
