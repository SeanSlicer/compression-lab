//! `complab-cli` — small CLI driver used to sanity-check algorithms outside
//! the GUI. Usage:
//!
//!   complab-cli bench <path>          # measure all algorithms on a file
//!   complab-cli encode <algo> <in> <out>
//!   complab-cli decode <algo> <in> <out>

use std::process::ExitCode;

use compression_lab::{measure_all, AlgorithmKind};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let result = match args.get(1).map(String::as_str) {
        Some("bench") if args.len() == 3 => bench(&args[2]),
        Some("encode") if args.len() == 5 => encode(&args[2], &args[3], &args[4]),
        Some("decode") if args.len() == 5 => decode(&args[2], &args[3], &args[4]),
        _ => {
            eprintln!("usage:");
            eprintln!("  complab-cli bench <path>");
            eprintln!("  complab-cli encode <algo> <in> <out>");
            eprintln!("  complab-cli decode <algo> <in> <out>");
            eprintln!();
            eprintln!("algorithms: rle | huffman | lz77 | lzw | deflate");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn parse_algo(s: &str) -> Result<AlgorithmKind, String> {
    Ok(match s {
        "rle" => AlgorithmKind::Rle,
        "huffman" => AlgorithmKind::Huffman,
        "lz77" => AlgorithmKind::Lz77,
        "lzw" => AlgorithmKind::Lzw,
        "deflate" => AlgorithmKind::Deflate,
        other => return Err(format!("unknown algorithm: {other}")),
    })
}

fn bench(path: &str) -> Result<(), String> {
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    println!(
        "input: {} ({} bytes)\n  {:<20} {:>10} {:>9} {:>9} {:>10}",
        path, data.len(), "algorithm", "encoded", "ratio", "bpb", "encode ms"
    );
    for m in measure_all(&data) {
        let status = if m.roundtrip_ok { " " } else { "!" };
        println!(
            "{} {:<20} {:>10} {:>9.3} {:>9.3} {:>10.2}",
            status,
            m.kind.name(),
            m.encoded_len,
            m.ratio(),
            m.bits_per_byte(),
            m.encode_micros as f64 / 1000.0,
        );
    }
    Ok(())
}

fn encode(algo: &str, input: &str, output: &str) -> Result<(), String> {
    let k = parse_algo(algo)?;
    let data = std::fs::read(input).map_err(|e| e.to_string())?;
    let out = k.encode(&data)?;
    std::fs::write(output, out).map_err(|e| e.to_string())
}

fn decode(algo: &str, input: &str, output: &str) -> Result<(), String> {
    let k = parse_algo(algo)?;
    let data = std::fs::read(input).map_err(|e| e.to_string())?;
    let out = k.decode(&data)?;
    std::fs::write(output, out).map_err(|e| e.to_string())
}
