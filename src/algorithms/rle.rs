//! PackBits-style Run-Length Encoding.
//!
//! Output stream is a sequence of "packets". Each packet begins with a control
//! byte interpreted as a signed `i8`:
//!
//! * `n >= 0`  — copy the next `n + 1` literal bytes verbatim
//! * `n <  0`  — repeat the next single byte `1 - n` times (so `-1` → 2 copies,
//!               `-127` → 128 copies)
//! * `-128`    — reserved / no-op (never emitted)
//!
//! This is the same shape used by classic image formats (TIFF, MacPaint). It
//! degrades gracefully on incompressible input — the worst case is a
//! one-byte-per-128 overhead instead of the doubling you get with naive
//! `(count, byte)` pair RLE.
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

const MAX_RUN: usize = 128;
const MAX_LITERAL: usize = 128;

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
pub fn encode(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        // Probe for a run of the same byte at position i.
        let run_byte = input[i];
        let mut run_end = i + 1;
        while run_end < input.len()
            && input[run_end] == run_byte
            && run_end - i < MAX_RUN
        {
            run_end += 1;
        }
        let run_len = run_end - i;

        if run_len >= 3 {
            // Worth encoding as a run: control byte 1 - run_len, then the byte.
            out.push(((1i32 - run_len as i32) as i8) as u8);
            out.push(run_byte);
            i = run_end;
        } else {
            // Collect a literal block until we find a long enough run.
            let lit_start = i;
            while i < input.len() && i - lit_start < MAX_LITERAL {
                // Look ahead to see if a run of length >=3 starts here.
                let mut look = i + 1;
                while look < input.len()
                    && input[look] == input[i]
                    && look - i < 3
                {
                    look += 1;
                }
                if look - i >= 3 {
                    break;
                }
                i += 1;
            }
            let lit_len = i - lit_start;
            out.push((lit_len as i32 - 1) as i8 as u8);
            out.extend_from_slice(&input[lit_start..i]);
        }
    }
    out
}

/// Decode an RLE-encoded buffer produced by [`encode`].
pub fn decode(input: &[u8]) -> Result<Vec<u8>, RleError> {
    let mut out = Vec::with_capacity(input.len() * 2);
    let mut i = 0;
    while i < input.len() {
        let ctrl = input[i] as i8;
        i += 1;
        if ctrl >= 0 {
            let n = ctrl as usize + 1;
            if i + n > input.len() {
                return Err(RleError::UnexpectedEof);
            }
            out.extend_from_slice(&input[i..i + n]);
            i += n;
        } else if ctrl == -128 {
            return Err(RleError::ReservedControlByte);
        } else {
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
