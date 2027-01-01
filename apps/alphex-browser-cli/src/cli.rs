//! Command-line argument parsing, usage text, and the CLI error type.

use std::fmt;
use std::path::PathBuf;

/// Program name used in usage text.
pub const PROGRAM: &str = "alphex-browser-cli";
/// Crate version (kept in sync with the workspace `version`).
pub const VERSION: &str = "1.2.0";
/// User agent sent with every HTTP request.
pub const USER_AGENT: &str = "AlphexBrowser/0.1";

/// Default viewport width in pixels.
pub const DEFAULT_VIEWPORT_WIDTH: u32 = 800;
/// Default viewport height in pixels.
pub const DEFAULT_VIEWPORT_HEIGHT: u32 = 600;
/// Smallest accepted viewport dimension (matches `alphex-render`).
pub const MIN_VIEWPORT_DIM: u32 = 1;
/// Largest accepted viewport dimension (matches `alphex-render::MAX_DIMENSION`).
pub const MAX_VIEWPORT_DIM: u32 = 8192;
/// Largest accepted viewport pixel count (`alphex-render::MAX_PIXELS`).
pub const MAX_VIEWPORT_PIXELS: u64 = 64 * 1024 * 1024;

/// Default cap for fetched/read input and CSS bytes (2 MiB).
pub const DEFAULT_MAX_BYTES: usize = 2 * 1024 * 1024;
/// Smallest `--max-bytes` value after clamping.
pub const MIN_MAX_BYTES: usize = 1;
/// Largest `--max-bytes` value after clamping.
pub const MAX_MAX_BYTES: usize = 64 * 1024 * 1024;

/// Maximum number of redirects followed per fetch.
pub const MAX_REDIRECTS: usize = 5;

/// Default total JavaScript interpreter step budget for inline scripts.
pub const DEFAULT_MAX_SCRIPT_STEPS: u64 = 1_000_000;
/// Smallest `--max-script-steps` value after clamping.
pub const MIN_MAX_SCRIPT_STEPS: u64 = 1;
/// Largest `--max-script-steps` value after clamping.
pub const MAX_MAX_SCRIPT_STEPS: u64 = 100_000_000;

/// The parsed top-level command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Print the usage text and exit successfully.
    Help,
    /// Render a document.
    Render(RenderOptions),
}

/// Fully validated options for one render invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderOptions {
    /// Raw `<input>` argument: file path, `-`, or `http://` URL.
    pub input: String,
    /// Destination `.ppm` path (created or truncated).
    pub output: PathBuf,
    /// Viewport width in pixels.
    pub width: u32,
    /// Viewport height in pixels.
    pub height: u32,
    /// Optional stylesheet file that overrides `<style>` extraction.
    pub css_file: Option<PathBuf>,
    /// Cap for fetched/read input and CSS bytes.
    pub max_bytes: usize,
    /// Whether inline `<script>` elements are executed before rendering
    /// (`--no-js` disables execution).
    pub js_enabled: bool,
    /// Total interpreter step budget across all inline scripts, clamped to
    /// `MIN_MAX_SCRIPT_STEPS..=MAX_MAX_SCRIPT_STEPS`.
    pub max_script_steps: u64,
}

/// All errors surfaced by the CLI. `Usage` maps to exit code 2; every other
/// variant maps to exit code 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliError {
    /// Bad command line (exit code 2).
    Usage(String),
    /// URL validation failed.
    InvalidUrl(String),
    /// HTTPS was requested but TLS is not supported.
    HttpsUnsupported(String),
    /// DNS resolution or TCP connection failed.
    ConnectionFailed(String),
    /// A socket operation or overall deadline timed out.
    Timeout(String),
    /// A header, body, or chunk line exceeded its configured byte cap.
    TooLarge(String),
    /// The server response could not be parsed.
    MalformedResponse(String),
    /// The connection closed before the message was complete.
    TruncatedResponse(String),
    /// The final HTTP status was not 2xx.
    NonSuccess {
        /// The non-2xx status code.
        status: u16,
        /// The server's reason phrase (may be empty).
        reason: String,
        /// The URL that produced the status.
        url: String,
    },
    /// The redirect chain exceeded the limit.
    TooManyRedirects {
        /// The configured redirect limit.
        limit: usize,
        /// The URL that would have been the next hop.
        url: String,
    },
    /// A `Location` header could not be resolved.
    InvalidRedirect(String),
    /// Local file or stdin I/O error with context.
    Io {
        /// What was being done.
        context: String,
        /// The underlying I/O error message.
        message: String,
    },
    /// The rendering pipeline failed.
    Engine(String),
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CliError::Usage(m) => write!(f, "{m}"),
            CliError::InvalidUrl(m) => write!(f, "invalid URL: {m}"),
            CliError::HttpsUnsupported(m) => write!(f, "{m}"),
            CliError::ConnectionFailed(m) => write!(f, "connection failed: {m}"),
            CliError::Timeout(m) => write!(f, "timed out: {m}"),
            CliError::TooLarge(m) => write!(f, "too large: {m}"),
            CliError::MalformedResponse(m) => write!(f, "malformed HTTP response: {m}"),
            CliError::TruncatedResponse(m) => write!(f, "truncated HTTP response: {m}"),
            CliError::NonSuccess { status, reason, url } => {
                if reason.is_empty() {
                    write!(f, "HTTP status {status} fetching `{url}`")
                } else {
                    write!(f, "HTTP status {status} {reason} fetching `{url}`")
                }
            }
            CliError::TooManyRedirects { limit, url } => {
                write!(f, "more than {limit} redirects; last Location was `{url}`")
            }
            CliError::InvalidRedirect(m) => write!(f, "invalid redirect: {m}"),
            CliError::Io { context, message } => write!(f, "{context}: {message}"),
            CliError::Engine(m) => write!(f, "render failed: {m}"),
        }
    }
}

/// Full `--help` text, built from the program constants so the name,
/// version, and defaults stay in one place.
pub fn usage_text() -> String {
    format!(
        "\
{PROGRAM} {VERSION} — HTTP web loader + Blood Browser PPM renderer

USAGE:
    {PROGRAM} render <input> <output.ppm> [OPTIONS]
    {PROGRAM} --help

ARGUMENTS:
    <input>        HTML source: a local file path, `-` for stdin, or an
                   http://host[:port]/path URL. https:// is rejected
                   (this client is plain HTTP only; no TLS).
    <output.ppm>   destination PPM (P6) file; created or truncated.

OPTIONS:
    --width N      viewport width in pixels (default {DEFAULT_VIEWPORT_WIDTH}, range {MIN_VIEWPORT_DIM}..={MAX_VIEWPORT_DIM})
    --height N     viewport height in pixels (default {DEFAULT_VIEWPORT_HEIGHT}, range {MIN_VIEWPORT_DIM}..={MAX_VIEWPORT_DIM})
    --css FILE     author stylesheet; overrides inline <style> extraction
    --max-bytes N  cap for fetched/read input and CSS bytes
                   (default {DEFAULT_MAX_BYTES}, clamped to {MIN_MAX_BYTES}..={MAX_MAX_BYTES})
    --no-js        do not execute inline <script> elements
    --max-script-steps N
                   total JavaScript interpreter step budget across all inline
                   scripts (default {DEFAULT_MAX_SCRIPT_STEPS}, clamped to
                   {MIN_MAX_SCRIPT_STEPS}..={MAX_MAX_SCRIPT_STEPS})
    --help, -h     show this help

BEHAVIOR:
    - Plain HTTP/1.1 GET with Connection: close; 5s connect/read and 30s
      total timeouts; up to {MAX_REDIRECTS} redirects (301/302/303/307/308) with
      absolute or relative Location; non-2xx after redirects is an error.
    - Content-Length, Transfer-Encoding: chunked, and connection-close
      bodies are supported; header sections are capped at 64 KiB.
    - CSS: --css FILE wins; otherwise the first inline <style> is used,
      plus the first same-origin http <link rel=stylesheet> when the page
      came from HTTP. Cross-origin or https stylesheets are skipped.
    - Inline <script> elements run in document order against the parsed DOM
      before CSS, layout, and paint. Scripts can mutate element text and
      attributes (for example document.getElementById('id').textContent,
      innerText, className, setAttribute/getAttribute). External <script src>
      references are not fetched. A syntax error, runtime error, or exhausted
      step budget fails the render (exit code 1) with no partial output.
    - A short summary is printed to stdout, including script counts.

LIMITS:
    No TLS/HTTPS, no cookies, no external scripts, no images; inline
    JavaScript supports a documented subset with no events, timers, or
    network APIs; blocking single-threaded I/O; non-UTF-8 input is decoded
    leniently.

EXIT CODES:
    0 success, 1 runtime error, 2 usage error.
"
    )
}

/// Parse command-line arguments (without the program name).
pub fn parse_args(args: &[String]) -> Result<Command, CliError> {
    let Some(first) = args.first() else {
        return Err(CliError::Usage(
            "missing command; expected `render <input> <output.ppm>`".to_string(),
        ));
    };
    match first.as_str() {
        "--help" | "-h" | "help" => Ok(Command::Help),
        "render" => parse_render_args(&args[1..]),
        other => Err(CliError::Usage(format!(
            "unknown command `{other}`; expected `render <input> <output.ppm>`"
        ))),
    }
}

/// Parse the arguments after the `render` subcommand.
fn parse_render_args(args: &[String]) -> Result<Command, CliError> {
    let mut positional: Vec<&str> = Vec::new();
    let mut width: Option<u32> = None;
    let mut height: Option<u32> = None;
    let mut css_file: Option<PathBuf> = None;
    let mut max_bytes: Option<u64> = None;
    let mut js_enabled = true;
    let mut max_script_steps: Option<u64> = None;

    let mut i = 0usize;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--help" || arg == "-h" {
            return Ok(Command::Help);
        }
        // Space-separated and `=`-joined forms are both accepted.
        if arg == "--width" {
            width = Some(parse_flag_u32("--width", next_value(args, i, "--width")?)?);
            i += 2;
        } else if let Some(v) = arg.strip_prefix("--width=") {
            width = Some(parse_flag_u32("--width", v)?);
            i += 1;
        } else if arg == "--height" {
            height = Some(parse_flag_u32("--height", next_value(args, i, "--height")?)?);
            i += 2;
        } else if let Some(v) = arg.strip_prefix("--height=") {
            height = Some(parse_flag_u32("--height", v)?);
            i += 1;
        } else if arg == "--css" {
            let v = next_value(args, i, "--css")?;
            if v.is_empty() {
                return Err(CliError::Usage("`--css` requires a file path".to_string()));
            }
            css_file = Some(PathBuf::from(v));
            i += 2;
        } else if let Some(v) = arg.strip_prefix("--css=") {
            if v.is_empty() {
                return Err(CliError::Usage("`--css` requires a file path".to_string()));
            }
            css_file = Some(PathBuf::from(v));
            i += 1;
        } else if arg == "--max-bytes" {
            max_bytes = Some(parse_flag_u64("--max-bytes", next_value(args, i, "--max-bytes")?)?);
            i += 2;
        } else if let Some(v) = arg.strip_prefix("--max-bytes=") {
            max_bytes = Some(parse_flag_u64("--max-bytes", v)?);
            i += 1;
        } else if arg == "--no-js" {
            js_enabled = false;
            i += 1;
        } else if arg == "--max-script-steps" {
            max_script_steps = Some(parse_flag_u64(
                "--max-script-steps",
                next_value(args, i, "--max-script-steps")?,
            )?);
            i += 2;
        } else if let Some(v) = arg.strip_prefix("--max-script-steps=") {
            max_script_steps = Some(parse_flag_u64("--max-script-steps", v)?);
            i += 1;
        } else if let Some(long) = arg.strip_prefix("--") {
            return Err(CliError::Usage(format!("unknown option `--{long}`")));
        } else if arg.starts_with('-') && arg.len() > 1 {
            return Err(CliError::Usage(format!("unknown option `{arg}`")));
        } else {
            positional.push(arg);
            i += 1;
        }
    }

    if positional.len() != 2 {
        return Err(CliError::Usage(
            "`render` expects exactly two positional arguments: <input> and <output.ppm>"
                .to_string(),
        ));
    }
    let input = positional[0].to_string();
    if input.is_empty() {
        return Err(CliError::Usage("<input> must not be empty".to_string()));
    }
    let output = PathBuf::from(positional[1]);

    let width = width.unwrap_or(DEFAULT_VIEWPORT_WIDTH);
    let height = height.unwrap_or(DEFAULT_VIEWPORT_HEIGHT);
    validate_viewport(width, height)?;

    // Clamp into [1, 64 MiB] (documented in --help).
    let max_bytes = max_bytes
        .unwrap_or(DEFAULT_MAX_BYTES as u64)
        .clamp(MIN_MAX_BYTES as u64, MAX_MAX_BYTES as u64)
        as usize;
    let max_script_steps = max_script_steps
        .unwrap_or(DEFAULT_MAX_SCRIPT_STEPS)
        .clamp(MIN_MAX_SCRIPT_STEPS, MAX_MAX_SCRIPT_STEPS);

    Ok(Command::Render(RenderOptions {
        input,
        output,
        width,
        height,
        css_file,
        max_bytes,
        js_enabled,
        max_script_steps,
    }))
}

/// The value after a space-separated flag, or a usage error.
fn next_value<'a>(args: &'a [String], i: usize, flag: &str) -> Result<&'a str, CliError> {
    args.get(i + 1)
        .map(String::as_str)
        .ok_or_else(|| CliError::Usage(format!("`{flag}` requires a value")))
}

fn parse_flag_u32(flag: &str, raw: &str) -> Result<u32, CliError> {
    raw.parse::<u32>()
        .map_err(|_| CliError::Usage(format!("invalid `{flag}` value `{raw}`: expected an integer")))
}

fn parse_flag_u64(flag: &str, raw: &str) -> Result<u64, CliError> {
    raw.parse::<u64>()
        .map_err(|_| CliError::Usage(format!("invalid `{flag}` value `{raw}`: expected an integer")))
}

/// Validate viewport dimensions against the framebuffer's hard limits.
fn validate_viewport(width: u32, height: u32) -> Result<(), CliError> {
    if width < MIN_VIEWPORT_DIM || height < MIN_VIEWPORT_DIM {
        return Err(CliError::Usage(format!(
            "viewport dimensions must be at least {MIN_VIEWPORT_DIM}x{MIN_VIEWPORT_DIM} (got {width}x{height})"
        )));
    }
    if width > MAX_VIEWPORT_DIM || height > MAX_VIEWPORT_DIM {
        return Err(CliError::Usage(format!(
            "viewport dimensions must be at most {MAX_VIEWPORT_DIM}x{MAX_VIEWPORT_DIM} (got {width}x{height})"
        )));
    }
    let pixels = u64::from(width) * u64::from(height);
    if pixels > MAX_VIEWPORT_PIXELS {
        return Err(CliError::Usage(format!(
            "viewport {width}x{height} exceeds the {MAX_VIEWPORT_PIXELS} pixel limit"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parse_args_render_defaults() {
        let cmd = parse_args(&args(&["render", "page.html", "out.ppm"])).expect("parse ok");
        let Command::Render(opts) = cmd else {
            panic!("expected render command");
        };
        assert_eq!(opts.input, "page.html");
        assert_eq!(opts.output, PathBuf::from("out.ppm"));
        assert_eq!(opts.width, DEFAULT_VIEWPORT_WIDTH);
        assert_eq!(opts.height, DEFAULT_VIEWPORT_HEIGHT);
        assert_eq!(opts.max_bytes, DEFAULT_MAX_BYTES);
        assert_eq!(opts.css_file, None);
        assert!(opts.js_enabled);
        assert_eq!(opts.max_script_steps, DEFAULT_MAX_SCRIPT_STEPS);
    }

    #[test]
    fn parse_args_flags_space_and_equals_forms() {
        let cmd = parse_args(&args(&[
            "render",
            "in.html",
            "o.ppm",
            "--width",
            "1024",
            "--height=768",
            "--css",
            "s.css",
            "--max-bytes",
            "4096",
        ]))
        .expect("parse ok");
        let Command::Render(opts) = cmd else {
            panic!("expected render command");
        };
        assert_eq!(opts.width, 1024);
        assert_eq!(opts.height, 768);
        assert_eq!(opts.css_file, Some(PathBuf::from("s.css")));
        assert_eq!(opts.max_bytes, 4096);

        // Flags may precede the positional arguments.
        let cmd2 = parse_args(&args(&["render", "--width=100", "--height=200", "in", "out"]))
            .expect("parse ok");
        let Command::Render(opts2) = cmd2 else {
            panic!("expected render command");
        };
        assert_eq!(opts2.input, "in");
        assert_eq!(opts2.output, PathBuf::from("out"));
        assert_eq!(opts2.width, 100);
        assert_eq!(opts2.height, 200);
    }

    #[test]
    fn parse_args_usage_errors() {
        // Missing/misplaced arguments and unknown flags.
        for bad in [
            Vec::new(),
            args(&["render"]),
            args(&["render", "only-one"]),
            args(&["render", "a", "b", "c"]),
            args(&["wat"]),
            args(&["render", "a", "b", "--nope"]),
            args(&["render", "a", "b", "-x"]),
            args(&["render", "a", "b", "--width"]),
            args(&["render", "a", "b", "--width", "abc"]),
            args(&["render", "a", "b", "--width", "10.5"]),
            args(&["render", "a", "b", "--css"]),
            args(&["render", "a", "b", "--max-bytes", "-5"]),
            args(&["render", "a", "b", "--max-script-steps"]),
            args(&["render", "a", "b", "--max-script-steps", "many"]),
        ] {
            match parse_args(&bad) {
                Err(CliError::Usage(_)) => {}
                other => panic!("expected usage error for {bad:?}, got {other:?}"),
            }
        }
    }

    #[test]
    fn parse_args_viewport_validation() {
        assert!(matches!(
            parse_args(&args(&["render", "a", "b", "--width", "0"])),
            Err(CliError::Usage(_))
        ));
        assert!(matches!(
            parse_args(&args(&["render", "a", "b", "--height", "0"])),
            Err(CliError::Usage(_))
        ));
        assert!(matches!(
            parse_args(&args(&["render", "a", "b", "--width", "8193"])),
            Err(CliError::Usage(_))
        ));
        // 8192x8192 is exactly the 64 Mi pixel cap and must be accepted.
        let cmd = parse_args(&args(&[
            "render", "a", "b", "--width", "8192", "--height", "8192",
        ]))
        .expect("8192x8192 is within limits");
        let Command::Render(opts) = cmd else {
            panic!("expected render command");
        };
        assert_eq!((opts.width, opts.height), (8192, 8192));
    }

    #[test]
    fn parse_args_max_bytes_clamped() {
        let cmd = parse_args(&args(&["render", "a", "b", "--max-bytes", "0"])).expect("parse ok");
        let Command::Render(opts) = cmd else {
            panic!("expected render command");
        };
        assert_eq!(opts.max_bytes, MIN_MAX_BYTES);

        let cmd = parse_args(&args(&["render", "a", "b", "--max-bytes", "999999999999999"]))
            .expect("parse ok");
        let Command::Render(opts) = cmd else {
            panic!("expected render command");
        };
        assert_eq!(opts.max_bytes, MAX_MAX_BYTES);

        let cmd = parse_args(&args(&["render", "a", "b", "--max-bytes", "4096"]))
            .expect("parse ok");
        let Command::Render(opts) = cmd else {
            panic!("expected render command");
        };
        assert_eq!(opts.max_bytes, 4096);
    }

    #[test]
    fn parse_args_script_options() {
        let cmd = parse_args(&args(&[
            "render",
            "a",
            "b",
            "--no-js",
            "--max-script-steps",
            "500",
        ]))
        .expect("parse ok");
        let Command::Render(opts) = cmd else {
            panic!("expected render command");
        };
        assert!(!opts.js_enabled);
        assert_eq!(opts.max_script_steps, 500);

        let cmd = parse_args(&args(&[
            "render",
            "a",
            "b",
            "--no-js",
            "--max-script-steps=2500",
        ]))
        .expect("parse ok");
        let Command::Render(opts) = cmd else {
            panic!("expected render command");
        };
        assert!(!opts.js_enabled);
        assert_eq!(opts.max_script_steps, 2500);

        // Zero clamps to the minimum, huge values clamp to the maximum.
        let Command::Render(opts) =
            parse_args(&args(&["render", "a", "b", "--max-script-steps", "0"])).expect("parse")
        else {
            panic!("expected render command");
        };
        assert_eq!(opts.max_script_steps, MIN_MAX_SCRIPT_STEPS);

        let Command::Render(opts) = parse_args(&args(&[
            "render",
            "a",
            "b",
            "--max-script-steps",
            "999999999999999",
        ]))
        .expect("parse")
        else {
            panic!("expected render command");
        };
        assert_eq!(opts.max_script_steps, MAX_MAX_SCRIPT_STEPS);
    }

    #[test]
    fn help_variants() {
        for good in [
            args(&["--help"]),
            args(&["-h"]),
            args(&["help"]),
            args(&["render", "a", "b", "--help"]),
        ] {
            assert_eq!(parse_args(&good), Ok(Command::Help), "args {good:?}");
        }
    }

    #[test]
    fn usage_text_documents_key_behavior() {
        let usage = usage_text();
        for needle in [
            "render <input> <output.ppm>",
            "--width",
            "--max-bytes",
            "--no-js",
            "--max-script-steps",
            "Inline <script>",
            "https:// is rejected",
            "EXIT CODES",
            PROGRAM,
            VERSION,
        ] {
            assert!(usage.contains(needle), "usage text missing `{needle}`");
        }
    }
}
