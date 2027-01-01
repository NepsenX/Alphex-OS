//! Input loading, CSS collection, rendering, and PPM output for
//! `alphex-browser-cli`.
//!
//! The render core is deliberately split from I/O so it can be exercised by
//! unit tests without spawning the binary:
//!
//! - [`read_capped`]/[`read_local_file`] read stdin/files with a byte cap.
//! - [`extract_inline_style`] and [`find_stylesheet_link`] use the
//!   `alphex-html` DOM to find author CSS.
//! - [`render_html`] runs the `alphex-browser-engine` pipeline.
//! - [`execute_render`] glues everything together for the CLI entry point.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use alphex_browser_engine::{
    render_page, render_page_scripted, CssLimits, EngineError, EngineLimits, LayoutLimits,
    RenderedPage, ScriptLimits, ScriptRenderError,
};
use alphex_html::{find_by_tag, parse_html, text_content, HtmlError, HtmlLimits, Node};

use crate::cli::{CliError, RenderOptions};
use crate::http::{
    classify_input, fetch, resolve_location, FetchOptions, InputSource, Url,
};

/// Read everything from `reader` up to `cap` bytes.
pub fn read_capped<R: Read + ?Sized>(
    reader: &mut R,
    cap: usize,
    context: &str,
) -> Result<Vec<u8>, CliError> {
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        match reader.read(&mut chunk) {
            Ok(0) => return Ok(buf),
            Ok(n) => {
                if buf.len() + n > cap {
                    return Err(CliError::TooLarge(format!(
                        "{context} exceeds the --max-bytes cap ({cap} bytes)"
                    )));
                }
                buf.extend_from_slice(&chunk[..n]);
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => {
                return Err(CliError::Io {
                    context: context.to_string(),
                    message: e.to_string(),
                })
            }
        }
    }
}

/// Read a local file up to `cap` bytes.
pub fn read_local_file(path: &Path, cap: usize) -> Result<Vec<u8>, CliError> {
    let mut file = fs::File::open(path).map_err(|e| CliError::Io {
        context: format!("cannot open `{}`", path.display()),
        message: e.to_string(),
    })?;
    read_capped(
        &mut file,
        cap,
        &format!("input file `{}`", path.display()),
    )
}

/// Map an HTML parser failure to a CLI error.
fn map_html_error(e: HtmlError) -> CliError {
    CliError::Engine(format!("HTML: {e}"))
}

/// Extract the raw text content of the first `<style>` element, using the
/// `alphex-html` DOM. Returns `Ok(None)` when the document has no
/// non-blank `<style>`.
pub fn extract_inline_style(
    html: &str,
    limits: &HtmlLimits,
) -> Result<Option<String>, CliError> {
    let roots = parse_html(html, limits).map_err(map_html_error)?;
    for root in &roots {
        if let Some(style) = find_by_tag(root, "style") {
            let css = text_content(style);
            if !css.trim().is_empty() {
                return Ok(Some(css));
            }
        }
    }
    Ok(None)
}

/// Find the `href` of the first `<link rel="stylesheet" href="...">`
/// element (rel tokens matched ASCII case-insensitively).
pub fn find_stylesheet_link(html: &str, limits: &HtmlLimits) -> Result<Option<String>, CliError> {
    let roots = parse_html(html, limits).map_err(map_html_error)?;
    let mut stack: Vec<&Node> = roots.iter().collect();
    while let Some(node) = stack.pop() {
        if let Node::Element { tag, attrs, children } = node {
            if tag.eq_ignore_ascii_case("link") {
                let mut rel_is_stylesheet = false;
                let mut href: Option<&str> = None;
                for attr in attrs {
                    match attr.name.as_str() {
                        "rel" => {
                            rel_is_stylesheet = attr
                                .value
                                .split_ascii_whitespace()
                                .any(|t| t.eq_ignore_ascii_case("stylesheet"));
                        }
                        "href" => {
                            if href.is_none() {
                                href = Some(attr.value.as_str());
                            }
                        }
                        _ => {}
                    }
                }
                if rel_is_stylesheet {
                    if let Some(h) = href.filter(|h| !h.is_empty()) {
                        return Ok(Some(h.to_string()));
                    }
                }
            }
            for child in children.iter().rev() {
                stack.push(child);
            }
        }
    }
    Ok(None)
}

/// The collected author stylesheet plus a short description of its origin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CssPlan {
    /// Author CSS text handed to the engine (may be empty).
    pub css: String,
    /// Human-readable origin, e.g. `inline <style>`,
    /// `file main.css`, or `inline <style> + <link ...>`.
    pub origin: String,
}

/// Collect the author stylesheet for a render:
///
/// 1. `--css FILE` wins outright (no `<style>` extraction).
/// 2. Otherwise the first inline `<style>` is used, plus the first
///    same-origin `http://` `<link rel="stylesheet" href="...">` fetched
///    over HTTP when the page itself came from HTTP. Cross-origin and
///    `https://` stylesheets are skipped with a warning on stderr; a
///    failed stylesheet fetch downgrades to a warning too.
pub fn collect_css(
    opts: &RenderOptions,
    html: &str,
    page_url: Option<&Url>,
    fetch_opts: &FetchOptions,
    html_limits: &HtmlLimits,
) -> Result<CssPlan, CliError> {
    if let Some(css_path) = &opts.css_file {
        let bytes = read_local_file(css_path, opts.max_bytes)?;
        return Ok(CssPlan {
            css: String::from_utf8_lossy(&bytes).into_owned(),
            origin: format!("file `{}`", css_path.display()),
        });
    }

    let mut origins: Vec<String> = Vec::new();
    let mut css_parts: Vec<String> = Vec::new();

    if let Some(inline) = extract_inline_style(html, html_limits)? {
        origins.push("inline <style>".to_string());
        css_parts.push(inline);
    }

    if let Some(base) = page_url {
        match find_stylesheet_link(html, html_limits) {
            Ok(Some(href)) => match resolve_location(base, &href) {
                Ok(link_url) => {
                    let same_origin = link_url.scheme == "http"
                        && link_url.host == base.host
                        && link_url.port == base.port;
                    if !same_origin {
                        eprintln!(
                            "alphex-browser-cli: warning: skipping stylesheet `{href}`: only same-origin http:// stylesheets are fetched"
                        );
                    } else {
                        match fetch(&link_url, fetch_opts) {
                            Ok(res) => {
                                origins.push(format!("<link rel=stylesheet href=\"{href}\">"));
                                css_parts
                                    .push(String::from_utf8_lossy(&res.body).into_owned());
                            }
                            Err(e) => {
                                eprintln!(
                                    "alphex-browser-cli: warning: could not load stylesheet `{href}`: {e}"
                                );
                            }
                        }
                    }
                }
                Err(e) => {
                    eprintln!(
                        "alphex-browser-cli: warning: invalid stylesheet href `{href}`: {e}"
                    );
                }
            },
            Ok(None) => {}
            Err(e) => {
                eprintln!("alphex-browser-cli: warning: {e}");
            }
        }
    }

    let css = css_parts.join("\n");
    let origin = if origins.is_empty() {
        "none".to_string()
    } else {
        origins.join(" + ")
    };
    Ok(CssPlan { css, origin })
}

/// Build the engine limits for a render: HTML/CSS input caps aligned with
/// `--max-bytes`, and the layout viewport from `--width/--height`.
pub fn engine_limits_for(opts: &RenderOptions) -> EngineLimits {
    EngineLimits {
        html: HtmlLimits {
            max_input_bytes: opts.max_bytes,
            ..HtmlLimits::default()
        },
        css: CssLimits {
            max_input_bytes: opts.max_bytes,
            ..CssLimits::default()
        },
        layout: LayoutLimits {
            viewport_width: opts.width,
            viewport_height: opts.height,
            ..LayoutLimits::default()
        },
    }
}

/// Run the browser-engine pipeline over `html`/`css` without executing
/// scripts.
pub fn render_html(html: &str, css: &str, limits: &EngineLimits) -> Result<RenderedPage, CliError> {
    render_page(html, css, limits).map_err(|e: EngineError| CliError::Engine(e.to_string()))
}

/// Build the inline-script execution budget for a render.
///
/// The CLI exposes a single total-step cap (`--max-script-steps`), which is
/// applied both as the per-script step limit and as the page-wide total step
/// budget; `max_scripts` uses the engine default.
pub fn script_limits_for(opts: &RenderOptions) -> ScriptLimits {
    ScriptLimits::with_max_steps(opts.max_script_steps)
}

/// Run the scripted browser-engine pipeline over `html`/`css`.
///
/// Inline scripts execute against the parsed DOM before CSS/layout/paint.
/// Any script syntax error, runtime error, or exhausted step budget fails
/// closed with [`CliError::Engine`] (no partial page is rendered).
pub fn render_html_scripted(
    html: &str,
    css: &str,
    limits: &EngineLimits,
    script_limits: &ScriptLimits,
) -> Result<alphex_browser_engine::ScriptedPage, CliError> {
    render_page_scripted(html, css, limits, script_limits)
        .map_err(|e: ScriptRenderError| CliError::Engine(e.to_string()))
}

/// Count pixels that differ from the engine's white page background.
pub fn count_non_white(page: &RenderedPage) -> u64 {
    page.framebuffer
        .pixels
        .iter()
        .filter(|p| p.r != 255 || p.g != 255 || p.b != 255)
        .count() as u64
}

/// Write PPM bytes to `path`, creating or truncating the file.
pub fn write_ppm(path: &Path, ppm: &[u8]) -> Result<(), CliError> {
    fs::write(path, ppm).map_err(|e| CliError::Io {
        context: format!("cannot write `{}`", path.display()),
        message: e.to_string(),
    })
}

/// Everything the summary printer needs about one completed render.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderSummary {
    /// Human-readable source: `-`, a file path, or the final URL.
    pub source_detail: String,
    /// Bytes of HTML consumed (before lossy UTF-8 conversion).
    pub input_bytes: usize,
    /// Description of the CSS origin (e.g. `inline <style>`).
    pub css_origin: String,
    /// Author CSS bytes handed to the engine.
    pub css_bytes: usize,
    /// Viewport size in pixels.
    pub viewport: (u32, u32),
    /// Final HTTP status when the input was fetched, otherwise `None`.
    pub status: Option<u16>,
    /// Redirects followed (HTTP input only).
    pub redirects: usize,
    /// Body bytes fetched across all requests (HTTP input only).
    pub fetched_bytes: usize,
    /// Size of the written PPM file in bytes.
    pub ppm_bytes: usize,
    /// Pixels that differ from the white background.
    pub non_white: u64,
    /// The output path that was written.
    pub output: PathBuf,
    /// Whether inline JavaScript execution was enabled for this render.
    pub js_enabled: bool,
    /// Number of inline `<script>` elements executed.
    pub scripts_executed: usize,
    /// Number of script error diagnostics. Successful renders fail closed on
    /// script errors, so this is always `0` here; it is reported explicitly
    /// for a stable summary format.
    pub script_errors: usize,
    /// Number of log lines emitted by scripts (`print`/`console.*`).
    pub script_logs: usize,
}

/// Execute one render: classify and load the input, collect CSS, render,
/// and write the PPM file. Returns the summary for printing.
pub fn execute_render(
    opts: &RenderOptions,
    stdin: &mut dyn Read,
) -> Result<RenderSummary, CliError> {
    let source = classify_input(&opts.input)?;
    let fetch_opts = FetchOptions::with_max_bytes(opts.max_bytes);
    let limits = engine_limits_for(opts);

    // 1. Load the HTML document.
    let (html_bytes, source_detail, page_url, status, redirects, fetched_bytes) = match &source {
        InputSource::Stdin => {
            let bytes = read_capped(stdin, opts.max_bytes, "stdin input")?;
            (bytes, "-".to_string(), None, None, 0, 0)
        }
        InputSource::LocalFile(path) => {
            let bytes = read_local_file(path, opts.max_bytes)?;
            (
                bytes,
                path.display().to_string(),
                None,
                None,
                0,
                0,
            )
        }
        InputSource::Http(url) => {
            let res = fetch(url, &fetch_opts)?;
            (
                res.body,
                res.final_url.to_string(),
                Some(res.final_url),
                Some(res.status),
                res.redirects,
                res.fetched_bytes,
            )
        }
    };

    let html = String::from_utf8_lossy(&html_bytes).into_owned();
    if html.trim().is_empty() {
        return Err(CliError::Usage(format!(
            "input document is empty (`{}`)",
            opts.input
        )));
    }

    // 2. Collect the author stylesheet.
    let plan = collect_css(opts, &html, page_url.as_ref(), &fetch_opts, &limits.html)?;

    // 3. Render through the browser engine (executing inline scripts unless
    //    `--no-js` was given).
    let (page, scripts_executed, script_errors, script_logs) = if opts.js_enabled {
        let scripted = render_html_scripted(&html, &plan.css, &limits, &script_limits_for(opts))?;
        let page = RenderedPage {
            layout: scripted.layout,
            display_list: scripted.display_list,
            framebuffer: scripted.framebuffer,
            ppm: scripted.ppm,
        };
        (
            page,
            scripted.scripts_executed,
            scripted.script_errors.len(),
            scripted.script_logs.len(),
        )
    } else {
        (render_html(&html, &plan.css, &limits)?, 0, 0, 0)
    };

    // 4. Write the PPM output.
    write_ppm(&opts.output, &page.ppm)?;

    Ok(RenderSummary {
        source_detail,
        input_bytes: html_bytes.len(),
        css_origin: plan.origin,
        css_bytes: plan.css.len(),
        viewport: (opts.width, opts.height),
        status,
        redirects,
        fetched_bytes,
        ppm_bytes: page.ppm.len(),
        non_white: count_non_white(&page),
        output: opts.output.clone(),
        js_enabled: opts.js_enabled,
        scripts_executed,
        script_errors,
        script_logs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::DEFAULT_MAX_SCRIPT_STEPS;
    use std::io::Cursor;

    /// Scratch directory for test files.
    fn scratch(name: &str) -> PathBuf {
        let dir = PathBuf::from("/tmp/opencode/alphex-browser-cli");
        fs::create_dir_all(&dir).expect("create scratch dir");
        dir.join(name)
    }

    fn render_opts(input: &str, output: &Path) -> RenderOptions {
        RenderOptions {
            input: input.to_string(),
            output: output.to_path_buf(),
            width: 320,
            height: 200,
            css_file: None,
            max_bytes: 1024 * 1024,
            js_enabled: true,
            max_script_steps: DEFAULT_MAX_SCRIPT_STEPS,
        }
    }

    // --- Input reading --------------------------------------------------------

    #[test]
    fn read_capped_reads_all_and_enforces_cap() {
        let mut full = Cursor::new(b"hello".to_vec());
        assert_eq!(
            read_capped(&mut full, 100, "stdin input").expect("read ok"),
            b"hello"
        );
        let mut small = Cursor::new(b"hello".to_vec());
        match read_capped(&mut small, 3, "stdin input") {
            Err(CliError::TooLarge(_)) => {}
            other => panic!("expected TooLarge, got {other:?}"),
        }
        let mut empty = Cursor::new(Vec::new());
        assert!(read_capped(&mut empty, 10, "stdin input")
            .expect("read ok")
            .is_empty());
    }

    #[test]
    fn read_local_file_roundtrip_and_missing_file() {
        let path = scratch("read-local.html");
        fs::write(&path, b"<p>file body</p>").expect("write scratch file");
        assert_eq!(
            read_local_file(&path, 1024).expect("read ok"),
            b"<p>file body</p>"
        );
        // Oversized cap triggers TooLarge.
        match read_local_file(&path, 3) {
            Err(CliError::TooLarge(_)) => {}
            other => panic!("expected TooLarge, got {other:?}"),
        }
        // Missing file is a clean Io error.
        match read_local_file(Path::new("/nonexistent/no-such-file.html"), 1024) {
            Err(CliError::Io { context, .. }) => {
                assert!(context.contains("cannot open"), "context: {context}");
            }
            other => panic!("expected Io error, got {other:?}"),
        }
    }

    // --- CSS extraction -------------------------------------------------------

    #[test]
    fn extract_inline_style_finds_first_style() {
        let limits = HtmlLimits::default();
        let html = "<html><head><style>h1 { font-size: 40px }</style>\
                    <style>p { color: red }</style></head><body><p>hi</p></body></html>";
        let css = extract_inline_style(html, &limits)
            .expect("parse ok")
            .expect("style should exist");
        assert_eq!(css, "h1 { font-size: 40px }");

        // Case-insensitive tag, raw text preserved.
        let html2 = "<STYLE>a > b { color: red; }</STYLE>";
        let css2 = extract_inline_style(html2, &limits)
            .expect("parse ok")
            .expect("style should exist");
        assert_eq!(css2, "a > b { color: red; }");

        // No style element at all.
        assert_eq!(
            extract_inline_style("<p>plain</p>", &limits).expect("parse ok"),
            None
        );
        // Blank style is treated as absent.
        assert_eq!(
            extract_inline_style("<style>  </style>", &limits).expect("parse ok"),
            None
        );
    }

    #[test]
    fn find_stylesheet_link_variants() {
        let limits = HtmlLimits::default();
        let html = "<head>\
                    <link rel='icon' href='/favicon.ico'>\
                    <LINK REL='STYLESHEET' HREF='/a.css'>\
                    <link rel=\" preload stylesheet \" href='/b.css'>\
                    </head>";
        let href = find_stylesheet_link(html, &limits)
            .expect("parse ok")
            .expect("stylesheet link should exist");
        assert_eq!(href, "/a.css");

        // rel=stylesheet without href is not returned.
        assert_eq!(
            find_stylesheet_link("<link rel=stylesheet>", &limits).expect("parse ok"),
            None
        );
        assert_eq!(
            find_stylesheet_link("<p>nothing</p>", &limits).expect("parse ok"),
            None
        );
    }

    #[test]
    fn collect_css_prefers_css_file_flag() {
        let css_path = scratch("override.css");
        fs::write(&css_path, b"h1 { font-size: 8px }").expect("write css");
        let output = scratch("unused.ppm");
        let mut opts = render_opts("ignored.html", &output);
        opts.css_file = Some(css_path.clone());
        let html = "<style>p { color: red }</style><p>x</p>";
        let plan = collect_css(&opts, html, None, &FetchOptions::default(), &HtmlLimits::default())
            .expect("collect ok");
        assert_eq!(plan.css, "h1 { font-size: 8px }");
        assert!(plan.origin.contains("override.css"), "{}", plan.origin);
    }

    #[test]
    fn collect_css_inline_only_without_page_url() {
        let output = scratch("unused2.ppm");
        let opts = render_opts("page.html", &output);
        let html = "<style>h1 { font-size: 10px }</style><h1>Title</h1>";
        let plan = collect_css(&opts, html, None, &FetchOptions::default(), &HtmlLimits::default())
            .expect("collect ok");
        assert_eq!(plan.css, "h1 { font-size: 10px }");
        assert_eq!(plan.origin, "inline <style>");

        let plan2 =
            collect_css(&opts, "<p>no css</p>", None, &FetchOptions::default(), &HtmlLimits::default())
                .expect("collect ok");
        assert_eq!(plan2.css, "");
        assert_eq!(plan2.origin, "none");
    }

    // --- Rendering core -------------------------------------------------------

    #[test]
    fn render_html_produces_valid_ppm() {
        let opts = render_opts("unused.html", Path::new("x.ppm"));
        let limits = engine_limits_for(&opts);
        let html = "<html><body><h1>Hello</h1><p>Alphex Browser</p></body></html>";
        let css = "h1 { font-size: 24px } p { font-size: 14px; margin: 4px }";
        let page = render_html(html, css, &limits).expect("render should succeed");
        let expected_header = b"P6\n320 200\n255\n";
        assert!(page.ppm.starts_with(expected_header));
        assert_eq!(page.ppm.len(), expected_header.len() + 320 * 200 * 3);
        assert!(count_non_white(&page) > 0, "text should leave black pixels");
        assert_eq!(page.framebuffer.width, 320);
        assert_eq!(page.framebuffer.height, 200);
    }

    #[test]
    fn render_html_respects_viewport() {
        let opts = RenderOptions {
            input: "unused".to_string(),
            output: PathBuf::from("unused.ppm"),
            width: 64,
            height: 32,
            css_file: None,
            max_bytes: 1024,
            js_enabled: true,
            max_script_steps: DEFAULT_MAX_SCRIPT_STEPS,
        };
        let limits = engine_limits_for(&opts);
        let page = render_html("<p>tiny</p>", "", &limits).expect("render ok");
        assert!(page.ppm.starts_with(b"P6\n64 32\n255\n"));
        assert_eq!(page.ppm.len(), b"P6\n64 32\n255\n".len() + 64 * 32 * 3);
    }

    #[test]
    fn render_html_blank_page_is_all_white() {
        let opts = render_opts("unused.html", Path::new("x.ppm"));
        let limits = engine_limits_for(&opts);
        let page = render_html("<html><body></body></html>", "", &limits)
            .expect("render ok");
        assert_eq!(count_non_white(&page), 0);
    }

    // --- Output writing -------------------------------------------------------

    #[test]
    fn write_ppm_creates_and_truncates() {
        let path = scratch("out.ppm");
        write_ppm(&path, b"P6\n1 1\n255\nabc").expect("write ok");
        assert_eq!(fs::read(&path).expect("read back"), b"P6\n1 1\n255\nabc");
        // Second write truncates rather than appends.
        write_ppm(&path, b"P6").expect("write ok");
        assert_eq!(fs::read(&path).expect("read back"), b"P6");
    }

    // --- End-to-end via execute_render ----------------------------------------

    #[test]
    fn execute_render_local_file_end_to_end() {
        let input = scratch("e2e.html");
        fs::write(
            &input,
            b"<html><head><style>h1 { font-size: 20px }</style></head>\
              <body><h1>Hello</h1><p>Alphex</p></body></html>",
        )
        .expect("write input");
        let output = scratch("e2e.ppm");
        let opts = render_opts(input.to_str().expect("utf8 path"), &output);
        let mut stdin = Cursor::new(Vec::new());
        let summary = execute_render(&opts, &mut stdin).expect("render should succeed");

        assert_eq!(summary.viewport, (320, 200));
        assert_eq!(summary.css_origin, "inline <style>");
        assert!(summary.css_bytes > 0);
        assert_eq!(summary.status, None);
        assert_eq!(summary.redirects, 0);
        let ppm = fs::read(&output).expect("ppm written");
        assert!(ppm.starts_with(b"P6\n320 200\n255\n"));
        assert_eq!(summary.ppm_bytes, ppm.len());
        assert!(summary.non_white > 0);
    }

    #[test]
    fn execute_render_stdin_input() {
        let output = scratch("stdin.ppm");
        let opts = render_opts("-", &output);
        let mut stdin =
            Cursor::new(b"<h1>Stdin Heading</h1><p>Rendered from stdin.</p>".to_vec());
        let summary = execute_render(&opts, &mut stdin).expect("render should succeed");
        assert_eq!(summary.source_detail, "-");
        assert_eq!(summary.input_bytes, 49);
        let ppm = fs::read(&output).expect("ppm written");
        assert!(ppm.starts_with(b"P6\n320 200\n255\n"));
    }

    #[test]
    fn execute_render_missing_input_file_errors() {
        let output = scratch("missing.ppm");
        let opts = render_opts("/nonexistent/nope.html", &output);
        let mut stdin = Cursor::new(Vec::new());
        match execute_render(&opts, &mut stdin) {
            Err(CliError::Io { context, .. }) => assert!(context.contains("cannot open")),
            other => panic!("expected Io error, got {other:?}"),
        }
    }

    #[test]
    fn execute_render_empty_input_is_usage_error() {
        let output = scratch("empty.ppm");
        let opts = render_opts("-", &output);
        let mut stdin = Cursor::new(b"   \n  ".to_vec());
        match execute_render(&opts, &mut stdin) {
            Err(CliError::Usage(m)) => assert!(m.contains("empty")),
            other => panic!("expected Usage error, got {other:?}"),
        }
    }

    #[test]
    fn execute_render_input_too_large_errors() {
        let input = scratch("big.html");
        fs::write(&input, vec![b'x'; 500]).expect("write big input");
        let output = scratch("big.ppm");
        let opts = RenderOptions {
            input: input.to_str().expect("utf8 path").to_string(),
            output,
            width: 320,
            height: 200,
            css_file: None,
            max_bytes: 16,
            js_enabled: true,
            max_script_steps: DEFAULT_MAX_SCRIPT_STEPS,
        };
        let mut stdin = Cursor::new(Vec::new());
        match execute_render(&opts, &mut stdin) {
            Err(CliError::TooLarge(m)) => assert!(m.contains("--max-bytes")),
            other => panic!("expected TooLarge, got {other:?}"),
        }
    }

    #[test]
    fn execute_render_https_input_rejected_before_network() {
        let output = scratch("https.ppm");
        let opts = render_opts("https://example.com/", &output);
        let mut stdin = Cursor::new(Vec::new());
        match execute_render(&opts, &mut stdin) {
            Err(CliError::HttpsUnsupported(m)) => assert!(m.contains("no TLS")),
            other => panic!("expected HttpsUnsupported, got {other:?}"),
        }
    }

    #[test]
    fn engine_limits_align_with_options() {
        let opts = RenderOptions {
            input: "x".to_string(),
            output: PathBuf::from("y.ppm"),
            width: 640,
            height: 480,
            css_file: None,
            max_bytes: 4096,
            js_enabled: true,
            max_script_steps: DEFAULT_MAX_SCRIPT_STEPS,
        };
        let limits = engine_limits_for(&opts);
        assert_eq!(limits.html.max_input_bytes, 4096);
        assert_eq!(limits.css.max_input_bytes, 4096);
        assert_eq!(limits.layout.viewport_width, 640);
        assert_eq!(limits.layout.viewport_height, 480);
    }

    // --- Inline JavaScript + DOM integration ----------------------------------

    #[test]
    fn script_limits_mirror_option() {
        let output = scratch("limits.ppm");
        let mut opts = render_opts("x.html", &output);
        opts.max_script_steps = 1234;
        let limits = script_limits_for(&opts);
        assert_eq!(limits.js.max_steps, 1234);
        assert_eq!(limits.max_total_steps, 1234);
        assert_eq!(limits.max_scripts, alphex_browser_engine::DEFAULT_MAX_SCRIPTS);
    }

    #[test]
    fn execute_render_inline_script_mutates_dom() {
        let input = scratch("script-dom.html");
        fs::write(
            &input,
            b"<p id=\"out\">before</p>\
              <script>document.getElementById('out').textContent = 'AFTER AFTER AFTER';</script>",
        )
        .expect("write input");
        let js_output = scratch("script-dom-js.ppm");
        let mut opts = render_opts(input.to_str().expect("utf8 path"), &js_output);
        let mut stdin = Cursor::new(Vec::new());
        let js_summary = execute_render(&opts, &mut stdin).expect("scripted render");
        assert!(js_summary.js_enabled);
        assert_eq!(js_summary.scripts_executed, 1);
        assert_eq!(js_summary.script_errors, 0);
        assert_eq!(js_summary.script_logs, 0);
        assert!(js_summary.non_white > 0);
        let js_ppm = fs::read(&js_output).expect("read js ppm");

        // Same document with --no-js renders the original shorter text.
        opts.js_enabled = false;
        let nojs_output = scratch("script-dom-nojs.ppm");
        opts.output = nojs_output.clone();
        let nojs_summary = execute_render(&opts, &mut stdin).expect("no-js render");
        assert!(!nojs_summary.js_enabled);
        assert_eq!(nojs_summary.scripts_executed, 0);
        assert_eq!(nojs_summary.script_errors, 0);
        assert!(nojs_summary.non_white > 0);
        assert_eq!(nojs_summary.ppm_bytes, js_summary.ppm_bytes);
        let nojs_ppm = fs::read(&nojs_output).expect("read nojs ppm");
        assert_ne!(js_ppm, nojs_ppm, "DOM text mutation must change pixels");
    }

    #[test]
    fn execute_render_invalid_script_is_clean_error() {
        let input = scratch("script-invalid.html");
        fs::write(&input, b"<p>x</p><script>let = 1;</script>").expect("write input");
        let output = scratch("script-invalid.ppm");
        let _ = fs::remove_file(&output);
        let opts = render_opts(input.to_str().expect("utf8 path"), &output);
        let mut stdin = Cursor::new(Vec::new());
        match execute_render(&opts, &mut stdin) {
            Err(CliError::Engine(message)) => {
                assert!(message.contains("script error"), "message: {message}");
            }
            other => panic!("expected Engine error, got {other:?}"),
        }
        assert!(!output.exists(), "failed render must not write output");
    }

    #[test]
    fn execute_render_script_over_step_limit_is_clean_error() {
        let input = scratch("script-loop.html");
        fs::write(
            &input,
            b"<p id=\"out\">x</p>\
              <script>const el = document.getElementById('out'); while (true) { el.textContent = 'y'; }</script>",
        )
        .expect("write input");
        let output = scratch("script-loop.ppm");
        let _ = fs::remove_file(&output);
        let mut opts = render_opts(input.to_str().expect("utf8 path"), &output);
        opts.max_script_steps = 200;
        let mut stdin = Cursor::new(Vec::new());
        match execute_render(&opts, &mut stdin) {
            Err(CliError::Engine(message)) => {
                assert!(message.contains("script"), "message: {message}");
                assert!(
                    message.to_lowercase().contains("step") || message.contains("limit"),
                    "message: {message}"
                );
            }
            other => panic!("expected Engine error, got {other:?}"),
        }
        assert!(!output.exists(), "failed render must not write output");
        // With execution disabled the same document renders normally.
        opts.js_enabled = false;
        let summary = execute_render(&opts, &mut stdin).expect("no-js render succeeds");
        assert_eq!(summary.scripts_executed, 0);
    }

    #[test]
    fn execute_render_counts_script_logs() {
        let input = scratch("script-logs.html");
        fs::write(
            &input,
            b"<p>log test</p><script>console.log('one'); print('two'); print('three');</script>",
        )
        .expect("write input");
        let output = scratch("script-logs.ppm");
        let opts = render_opts(input.to_str().expect("utf8 path"), &output);
        let mut stdin = Cursor::new(Vec::new());
        let summary = execute_render(&opts, &mut stdin).expect("render with logs");
        assert_eq!(summary.scripts_executed, 1);
        assert_eq!(summary.script_logs, 3);
        assert_eq!(summary.script_errors, 0);
    }

    #[test]
    fn external_script_src_is_skipped() {
        let input = scratch("script-external.html");
        fs::write(
            &input,
            b"<p id=\"out\">before</p>\
              <script src=\"external.js\">document.getElementById('out').textContent = 'ignored';</script>",
        )
        .expect("write input");
        let output = scratch("script-external.ppm");
        let opts = render_opts(input.to_str().expect("utf8 path"), &output);
        let mut stdin = Cursor::new(Vec::new());
        let summary = execute_render(&opts, &mut stdin).expect("render ok");
        // External scripts are skipped (not fetched, not executed).
        assert_eq!(summary.scripts_executed, 0);
    }
}
