//! CLI binary `vm-obfuscate` (crate `vm-obf`).
//!
//! Usage:
//!   vm-obfuscate INPUT.luau OUTPUT.luau [--seed N] [--stages 2] [--selftest]

#![forbid(unsafe_code)]

use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use rand::RngCore;
use vm_core::obfuscate_luau;

#[derive(Parser, Debug)]
#[command(name = "vm-obfuscate", about = "Luraph-style Luau VM obfuscator (Rust)")]
struct Args {
    /// Input .luau source file
    input: PathBuf,
    /// Output obfuscated .luau file
    output: PathBuf,
    /// Fixed integer seed for repeatable builds
    #[arg(long)]
    seed: Option<u64>,
    /// Number of nested client wrapper stages (default: 2)
    #[arg(long, default_value_t = 2)]
    stages: usize,
    /// Emit a selftest build printing decoded length and rolling hash instead of running
    #[arg(long, default_value_t = false)]
    selftest: bool,
}

fn main() -> ExitCode {
    let args = Args::parse();
    let src = match fs::read(&args.input) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("error reading {}: {e}", args.input.display());
            return ExitCode::FAILURE;
        }
    };

    let seed = args.seed.unwrap_or_else(|| rand::rngs::OsRng.next_u64());
    let (out_text, stats) = match obfuscate_luau(&src, seed, args.stages, args.selftest) {
        Ok(res) => res,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };

    if let Some(parent) = args.output.parent() {
        if !parent.as_os_str().is_empty() {
            if let Err(e) = fs::create_dir_all(parent) {
                eprintln!("error creating output directory: {e}");
                return ExitCode::FAILURE;
            }
        }
    }

    if let Err(e) = fs::write(&args.output, out_text.as_bytes()) {
        eprintln!("error writing {}: {e}", args.output.display());
        return ExitCode::FAILURE;
    }

    println!(
        "{}: {} bytes (hash {}) -> program {} bytes (hash {}), output {} bytes (stages={})",
        args.input.display(),
        stats.source_len,
        stats.source_hash,
        stats.program_len,
        stats.program_hash,
        stats.output_len,
        args.stages
    );
    ExitCode::SUCCESS
}
