//! Binary entry point for `alphex-release`.

#![forbid(unsafe_code)]

use std::env;
use std::io::{self, Write};
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args: Vec<String> = Vec::new();
    for argument in env::args_os().skip(1) {
        match argument.into_string() {
            Ok(text) => args.push(text),
            Err(_) => {
                let _ = writeln!(
                    io::stderr(),
                    "error: command-line arguments must be valid UTF-8"
                );
                return ExitCode::from(2);
            }
        }
    }
    ExitCode::from(alphex_release::cli::main_entry(&args))
}
