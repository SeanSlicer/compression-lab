//! compression-lab — library crate.
//!
//! The crate is structured so each compression algorithm lives in its own
//! module under [`algorithms`] and exposes a small `encode` / `decode` pair.
//! The GUI binary depends on this library; integration tests in `tests/`
//! exercise the algorithms directly.

pub mod algorithm;
pub mod algorithms;
pub mod bitio;
pub mod samples;
pub mod ui;

pub use algorithm::{measure, measure_all, AlgorithmKind, Measurement};
