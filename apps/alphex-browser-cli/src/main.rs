//! `alphex-browser-cli` — HTTP web loader + Blood Browser render CLI.
//!
//! A small, dependency-free command line tool that fetches or reads an HTML
//! document, renders it through the `alphex-browser-engine` pipeline, and
//! writes the resulting framebuffer as a binary P6 PPM image.
//!
//! ## Usage
//!
//! ```text
//! alphex-browser-cli render <input> <output.ppm> [OPTIONS]
//! alphex-browser-cli --help
//! ```
//!
//! `<input>` is a local file path, `-` for stdin, or an `http://` URL
//! (`https://` is rejected: this client implements plain HTTP/1.1 only and
//! has no TLS support).
//!
//! ## Behavior
//!
//! - Plain HTTP/1.1 `GET` with `Connection: close`, a 5 second connect and
//!   per-read timeout, and a 30 second total deadline per fetch.
//! - Follows up to 5 redirects for 301/302/303/307/308 (absolute and
//!   relative `Location` values); non-2xx after redirects is an error.
//! - Supports `Content-Length`, `Transfer-Encoding: chunked`, and
//!   connection-close body framing, with a 64 KiB header cap and a
//!   configurable body cap (`--max-bytes`, default 2 MiB).
//! - CSS: `--css FILE` overrides; otherwise the first inline `<style>` is
//!   extracted, plus the first same-origin `http://`
//!   `<link rel="stylesheet" href="...">` when the page came from HTTP.
//! - Inline `<script>` elements run in document order against the parsed DOM
//!   before CSS/layout/paint unless `--no-js` is given, with a page-wide step
//!   budget (`--max-script-steps`). Script syntax/runtime/limit errors fail
//!   the render with exit code 1 and no output file. External `<script src>`
//!   references are not fetched.
//! - Prints a short summary (input bytes, CSS origin, viewport, JS execution
//!   counts, PPM size, non-white pixel count) to stdout.
//!
//! ## Limitations
//!
//! No TLS/HTTPS, no cookies, no external scripts, no images, blocking
//! single-threaded I/O. Inline JavaScript supports a documented subset with
//! no events, timers, or network APIs. Non-UTF-8 input is decoded leniently
//! with `String::from_utf8_lossy`.

#![forbid(unsafe_code)]

mod cli;
mod http;
mod pipeline;

use std::process::ExitCode;

use cli::Command;
use pipeline::{execute_render, RenderSummary};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            let code = if matches!(err, cli::CliError::Usage(_)) {
                2
            } else {
                1
            };
            eprintln!("{}: error: {err}", cli::PROGRAM);
            if matches!(err, cli::CliError::Usage(_)) {
                eprintln!("run `{} --help` for usage", cli::PROGRAM);
            }
            ExitCode::from(code as u8)
        }
    }
}

fn run(args: &[String]) -> Result<(), cli::CliError> {
    match cli::parse_args(args)? {
        Command::Help => {
            print!("{}", cli::usage_text());
            Ok(())
        }
        Command::Render(opts) => {
            let stdin = std::io::stdin();
            let summary = execute_render(&opts, &mut stdin.lock())?;
            print_summary(&summary);
            Ok(())
        }
    }
}

/// Print the one-screen render summary to stdout.
fn print_summary(summary: &RenderSummary) {
    println!(
        "source:   {} ({} bytes)",
        summary.source_detail, summary.input_bytes
    );
    if let Some(status) = summary.status {
        println!(
            "http:     status {}, {} redirect(s), {} body bytes fetched",
            status, summary.redirects, summary.fetched_bytes
        );
    }
    println!(
        "css:      {} ({} bytes)",
        summary.css_origin, summary.css_bytes
    );
    println!("viewport: {}x{}", summary.viewport.0, summary.viewport.1);
    println!(
        "scripts:  {} executed, {} error(s), {} log line(s) ({})",
        summary.scripts_executed,
        summary.script_errors,
        summary.script_logs,
        if summary.js_enabled {
            "js enabled"
        } else {
            "js disabled"
        }
    );
    println!(
        "ppm:      {} bytes, {} non-white pixels -> {}",
        summary.ppm_bytes,
        summary.non_white,
        summary.output.display()
    );
}
