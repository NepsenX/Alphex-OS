//! # alphex-browser-engine
//!
//! Blood Browser rendering pipeline: HTML parser -> CSS cascade -> box layout
//! -> software display list -> RGBA framebuffer and P6 PPM output.
//!
//! The crate is a thin, safe-Rust coordinator over four existing crates:
//!
//! 1. [`alphex_html`] parses HTML into a forgiving DOM tree.
//! 2. [`alphex_css`] parses the author stylesheet, matches selectors against
//!    a flat element list, and cascades declarations.
//! 3. This crate maps the cascaded declarations to a resolved
//!    [`alphex_layout::Style`], applying user-agent-like defaults and
//!    inheritance, and converts the DOM into a [`alphex_layout::LayoutNode`]
//!    tree.
//! 4. [`alphex_layout`] produces absolute [`alphex_layout::LayoutBox`]es.
//! 5. [`alphex_render`] receives a [`DisplayList`] that paints a white page
//!    background, element backgrounds and borders, and colored bitmap text,
//!    renders it into a [`Framebuffer`], and exports the result as P6 PPM
//!    bytes.
//!
//! ## What is drawn
//!
//! Painting happens in deterministic document order inside a viewport clip:
//!
//! 1. The viewport is filled white ([`DEFAULT_BACKGROUND_COLOR`]).
//! 2. Each element box (a [`BoxKind::Block`] or [`BoxKind::Inline`] box with a
//!    tag) paints its resolved `background-color` over its border box, then
//!    its four borders (top, right, bottom, left widths from the layout box)
//!    in its resolved `border-color`. Dashed and dotted border styles are
//!    painted as solid (documented approximation); `none`/`hidden` zero the
//!    border widths.
//! 3. Children are painted after their parent, so a child background covers
//!    the parent background and text is painted over backgrounds.
//! 4. Every non-empty [`BoxKind::Text`] box emits a
//!    [`alphex_render::Command::DrawText`] at `(content_x, content_y)` using
//!    the nearest element ancestor's resolved `color` and `font-size`. The
//!    scale is `clamp((font_size + 6) / 12, 1, 8)`, chosen so the 6-pixel
//!    font cell advance approximates the layout engine's
//!    `max(1, font_size / 2)` character advance (for example 16px -> scale 1,
//!    24px -> scale 2, 32px -> scale 3).
//!
//! Paint colors are RGBA8 and composited source-over by the renderer, so
//! semi-transparent backgrounds/borders/text blend with what is underneath.
//! Images, gradients, shadows, and text decorations are not painted.
//!
//! All drawing is wrapped in [`alphex_render::Command::PushClip`] of the
//! viewport rectangle, so geometry outside the viewport is clipped.
//!
//! ## Supported CSS properties
//!
//! Author declarations are cascaded by `alphex-css` (specificity, source
//! order, `!important`) and then mapped as follows (unknown properties and
//! unsupported values are ignored safely):
//!
//! - `display`: `block`, `inline`, `none`.
//! - `width`, `height`: `auto`, `<number>px`, `<number>%`.
//! - `min-width`, `max-width`, `min-height`, `max-height`: `<number>px`.
//! - `margin` (1-4 values) and `margin-top/right/bottom/left`: px or `auto`
//!   (treated as `0`; auto margins are not implemented). Negative values
//!   clamp to `0`.
//! - `padding` (1-4 values) and `padding-top/right/bottom/left`: px.
//! - `border` and `border-top/right/bottom/left` shorthands: width token in
//!   px or `thin`/`medium`/`thick` (1/3/5), or `none`/`hidden` (0); a style
//!   or color without a width uses the CSS default `medium` (3). The
//!   shorthand sets all four sides; the per-side shorthand sets one side.
//! - `border-width` (1-4 values) and `border-*-width`: px or keywords.
//! - `border-style`, `border-*-style`: `solid`, `dashed`, `dotted`,
//!   `double` (all painted solid), or `none`/`hidden` (zero the border
//!   width on that side).
//! - `color`: inherited text color.
//! - `background-color` and `background` shorthand color (not inherited,
//!   default transparent).
//! - `border-color` and `border-top/right/bottom/left-color`: border color;
//!   the clone is a single resolved color per box (the last specified side
//!   or shorthand color wins).
//! - Color syntax: named colors (`black`, `white`, `red`, `green`, `blue`,
//!   `gray`/`grey`, `yellow`, `cyan`/`aqua`, `magenta`/`fuchsia`, `orange`,
//!   `purple`, `navy`, `teal`, `silver`, `maroon`, `lime`, `olive`, `pink`,
//!   `brown`, `gold`, `transparent`), `#rgb`, `#rgba`, `#rrggbb`,
//!   `#rrggbbaa`, `rgb(r, g, b)`, and `rgba(r, g, b, a)` with numeric or
//!   percentage channels clamped to range. Invalid colors are ignored
//!   (leaving the inherited/default value).
//! - `font-size`: px, `em`, `%` (relative to the parent's computed size),
//!   or keywords `xx-small`..`xx-large` (9/10/13/16/18/24/32).
//! - `line-height`: `normal` (1.25x factor), unitless factor, px, or `%`.
//! - `text-align`: `left`/`start`, `center`, `right`/`end`.
//! - `white-space`: `normal`, `pre` (`pre-wrap` and `pre-line` map to `pre`).
//!
//! `font-family`, `background-image`, gradients, and all other properties
//! are accepted by the CSS parser but ignored by style resolution.
//!
//! ## User-agent-like defaults and inheritance
//!
//! The UA-like defaults are applied before author declarations, so author
//! CSS always overrides them:
//!
//! - Block: `html`, `body`, `div`, `p`, `h1`-`h6`, `ul`, `ol`, `li`,
//!   `section`, `article`, `header`, `footer`, `main`, `nav`, `blockquote`,
//!   `pre`, `hr`, `form`, `fieldset`, `figure`, `figcaption`, `dl`, `dt`,
//!   `dd`.
//! - Inline: every other element except the hidden set below.
//! - Hidden (`display: none`): `head`, `style`, `script`, `title`, `meta`,
//!   `link`, `base`, `template`.
//! - `body` has an 8px margin on all sides.
//! - `h1`/`h2`/`h3`/`h4`/`h5`/`h6` have font sizes 32/24/19/16/13/11 px and
//!   a `1.25` line-height factor (giving 40/30/24/20/16/14 px lines).
//! - `pre` has `white-space: pre`.
//! - All other elements and text start at font size 16px, line-height factor
//!   1.25 (20px), left alignment, normal whitespace, and zero spacing.
//!
//! `font-size`, `line-height` (as a computed px value or unitless factor),
//! `text-align`, `white-space`, and `color` inherit from the parent
//! element. `background-color` and borders are not inherited; `border-color`
//! defaults to the element's computed `color` (`currentColor`). When an
//! element changes its font size without setting `line-height`, an inherited
//! unitless factor is re-applied to the new font size; an inherited px
//! line-height stays fixed. Text nodes receive a copy of their parent
//! element's resolved style.
//!
//! ## Document order and element indices
//!
//! Parsed DOM elements are flattened in document pre-order with a parent
//! index pointing at the nearest ancestor element. Text nodes do not receive
//! an element index. Comments, doctypes, and processing instructions are
//! already dropped by the HTML parser and never reach layout. `script` and
//! `style` elements are kept as hidden nodes (`display: none`), so their raw
//! text is never rendered.
//!
//! ## Scripted rendering
//!
//! [`render_page`] is the unscripted pipeline: HTML and CSS are parsed, laid
//! out, painted, and rasterized without executing any script. The parser keeps
//! `<script>` elements as hidden nodes whose raw text is never rendered.
//!
//! [`render_page_scripted`] adds inline JavaScript and DOM mutation before
//! style resolution. Its exact semantics are:
//!
//! 1. HTML is parsed once with [`EngineLimits::html`]. If parsing fails, the
//!    error is returned as [`ScriptRenderError::Html`].
//! 2. All `<script>` elements are collected in document pre-order. Elements
//!    with a non-empty `src` attribute are skipped (external scripts are never
//!    fetched); inline elements contribute the concatenated raw text of their
//!    descendants. If the number of inline scripts exceeds
//!    [`ScriptLimits::max_scripts`], [`ScriptRenderError::TooManyScripts`] is
//!    returned before any script runs.
//! 3. Each inline script runs in document order in a **fresh interpreter**
//!    (global variables/functions do not persist from one `<script>` to the
//!    next; DOM mutations do persist). The browser-engine host exposes
//!    `document.getElementById(id)`, `document.createElement(tag)`,
//!    `document.title` (initialized from the first `<title>` element and
//!    reported in [`ScriptedPage::title`]), element
//!    `textContent`/`innerText` (read returns the concatenated descendant
//!    text; write replaces the element's children with a single text node),
//!    `id`/`className` attribute properties, `getAttribute`/`setAttribute`,
//!    and structural `appendChild`/`removeChild`. `print`/`console.*` lines
//!    are collected into [`ScriptedPage::script_logs`].
//! 4. Every script runs under [`ScriptLimits::js`] (source size, steps, call
//!    depth, string length, array length). The effective step cap is also
//!    clamped to the remaining [`ScriptLimits::max_total_steps`] budget across
//!    all scripts of the page. Exhausting the total budget yields
//!    [`ScriptRenderError::ScriptBudgetExceeded`].
//! 5. Script errors are **fail-closed**: any syntax error, runtime error,
//!    resource-limit failure, or DOM mutation rejected by the host aborts
//!    rendering and returns [`ScriptRenderError::Script`] with the zero-based
//!    index of the failing inline script. No partial page is rendered.
//! 6. DOM mutations are bounded by the HTML limits as well: setting text, a
//!    title, or an attribute rejects values longer than
//!    [`HtmlLimits::max_text_len`] or [`HtmlLimits::max_attr_len`], rejects
//!    attribute names containing whitespace, control characters, or one of
//!    `= > / " ' <`, rejects more than 1024 attributes on one element, and
//!    rejects text replacements or element creations that would push the
//!    live node count past [`HtmlLimits::max_nodes`]. `createElement` only
//!    accepts lowercased ASCII tag names (up to 64 bytes, starting with a
//!    letter), `appendChild` rejects self/ancestor cycles that would create
//!    a cycle and subtrees deeper than [`HtmlLimits::max_depth`], and
//!    `removeChild` rejects children that are not direct children of the
//!    given parent. Invalid tags are reported as script `TypeError`s; host
//!    rejections (bounds, cycles, stale handles) are reported as fail-closed
//!    host errors.
//! 7. After scripts finish, the mutated DOM is handed to the same CSS
//!    cascade, style resolution, layout, display-list, framebuffer, and PPM
//!    stages as [`render_page`], with errors reported as
//!    [`ScriptRenderError::Css`], [`ScriptRenderError::Layout`], or
//!    [`ScriptRenderError::Framebuffer`].
//!
//! For HTML that contains no inline scripts (or only skipped external
//! scripts), [`render_page_scripted`] produces the same layout, display list,
//! framebuffer, and PPM bytes as [`render_page`].
//!
//! Elements created during a script are ordinary parsed-DOM nodes: they
//! participate in CSS cascade, layout, and paint after scripts finish.
//! `appendChild` moves an existing child (detaching it from its previous
//! parent first); `removeChild` detaches a direct child, which stays alive
//! through its script handle and can be re-appended, while its descendants
//! and stale handles behave like detached DOM nodes. Creating a `<script>`
//! element does not execute it because scripts are collected before execution.
//!
//! Scripted rendering is deliberately inline-only and DOM-minimal: there are
//! no external `<script src>` fetches, DOM events, timers, `innerHTML`,
//! `querySelector`, CSSOM, or network APIs.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::collections::HashMap;

use alphex_css::{computed_style, parse_stylesheet, ElementNode as CssElementNode};
pub use alphex_css::{CssError, CssLimits};
use alphex_html::{parse_html, text_content, Attribute, Node};
pub use alphex_html::{HtmlError, HtmlLimits};
use alphex_js::{eval_with_host_report, EvalReport, Host, MAX_TAG_NAME_LEN};
pub use alphex_js::{ElementId, JsError, JsLimits};
use alphex_layout::{
    layout, BoxKind, Dimension, Display, LayoutNode, PaintStyle, Style, TextAlign, WhiteSpace,
    MAX_COORD,
};
pub use alphex_layout::{LayoutBox, LayoutError, LayoutLimits};
use alphex_render::{Color, DisplayList, Framebuffer, Rect};
pub use alphex_render::FramebufferError;

/// Opaque white used to fill the viewport background.
pub const DEFAULT_BACKGROUND_COLOR: Color = Color::WHITE;

/// Opaque black used for all rendered text.
pub const DEFAULT_TEXT_COLOR: Color = Color::BLACK;

/// Resource limits for one pipeline pass.
///
/// Each stage uses its own crate's limits; the layout stage also provides
/// the viewport size (default `800x600`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EngineLimits {
    /// Limits for HTML parsing.
    pub html: HtmlLimits,
    /// Limits for CSS parsing.
    pub css: CssLimits,
    /// Limits and viewport for layout.
    pub layout: LayoutLimits,
}

impl Default for EngineLimits {
    fn default() -> Self {
        Self {
            html: HtmlLimits::default(),
            css: CssLimits::default(),
            layout: LayoutLimits::default(),
        }
    }
}

/// Error returned by [`render_page`] or any pipeline stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineError {
    /// HTML parsing failed (input size or resource limit).
    Html(HtmlError),
    /// Stylesheet parsing failed.
    Css(CssError),
    /// Layout failed (node or depth limit).
    Layout(LayoutError),
    /// Framebuffer allocation or dimensions were rejected (for example a
    /// zero-sized or oversized viewport).
    Framebuffer(FramebufferError),
}

impl core::fmt::Display for EngineError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            EngineError::Html(e) => write!(f, "HTML error: {e}"),
            EngineError::Css(e) => write!(f, "CSS error: {e}"),
            EngineError::Layout(e) => write!(f, "layout error: {e}"),
            EngineError::Framebuffer(e) => write!(f, "framebuffer error: {e}"),
        }
    }
}

impl std::error::Error for EngineError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            EngineError::Html(e) => Some(e),
            EngineError::Css(e) => Some(e),
            EngineError::Layout(e) => Some(e),
            EngineError::Framebuffer(e) => Some(e),
        }
    }
}

impl From<HtmlError> for EngineError {
    fn from(value: HtmlError) -> Self {
        EngineError::Html(value)
    }
}

impl From<CssError> for EngineError {
    fn from(value: CssError) -> Self {
        EngineError::Css(value)
    }
}

impl From<LayoutError> for EngineError {
    fn from(value: LayoutError) -> Self {
        EngineError::Layout(value)
    }
}

impl From<FramebufferError> for EngineError {
    fn from(value: FramebufferError) -> Self {
        EngineError::Framebuffer(value)
    }
}

/// Complete output of one rendering pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedPage {
    /// Laid-out box tree in viewport coordinates.
    pub layout: LayoutBox,
    /// Drawing commands used to paint the framebuffer.
    pub display_list: DisplayList,
    /// Rendered opaque RGBA framebuffer of the viewport size.
    pub framebuffer: Framebuffer,
    /// Binary P6 PPM encoding of `framebuffer`.
    pub ppm: Vec<u8>,
}

/// Default maximum number of inline `<script>` elements per page.
pub const DEFAULT_MAX_SCRIPTS: usize = 64;

/// Default total interpreter step budget across all inline scripts of a page.
pub const DEFAULT_MAX_TOTAL_SCRIPT_STEPS: u64 = 1_000_000;

/// Resource limits and execution budgets for [`render_page_scripted`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScriptLimits {
    /// Per-script interpreter limits (source size, steps, call depth, string
    /// length, array length). The effective `max_steps` is additionally
    /// clamped to the remaining [`ScriptLimits::max_total_steps`].
    pub js: JsLimits,
    /// Maximum total interpreter steps across every inline script executed
    /// for the page.
    pub max_total_steps: u64,
    /// Maximum number of inline `<script>` elements executed for the page.
    pub max_scripts: usize,
}

impl Default for ScriptLimits {
    fn default() -> Self {
        Self {
            js: JsLimits::default(),
            max_total_steps: DEFAULT_MAX_TOTAL_SCRIPT_STEPS,
            max_scripts: DEFAULT_MAX_SCRIPTS,
        }
    }
}

impl ScriptLimits {
    /// Creates limits whose per-script step cap and total step budget are both
    /// `max_steps`.
    ///
    /// Other [`JsLimits`] fields keep their defaults and `max_scripts` is
    /// [`DEFAULT_MAX_SCRIPTS`].
    #[must_use]
    pub fn with_max_steps(max_steps: u64) -> Self {
        Self {
            js: JsLimits {
                max_steps,
                ..JsLimits::default()
            },
            max_total_steps: max_steps,
            max_scripts: DEFAULT_MAX_SCRIPTS,
        }
    }
}

/// Error returned by [`render_page_scripted`].
#[derive(Debug, Clone)]
pub enum ScriptRenderError {
    /// HTML parsing failed (input size or resource limit).
    Html(HtmlError),
    /// Stylesheet parsing failed.
    Css(CssError),
    /// Layout failed (node or depth limit).
    Layout(LayoutError),
    /// Framebuffer allocation or dimensions were rejected.
    Framebuffer(FramebufferError),
    /// An inline script failed with a syntax error, runtime error, resource
    /// limit, or host/DOM rejection. Script execution is fail-closed, so no
    /// partial page is rendered.
    Script {
        /// Zero-based index of the failing inline `<script>` in document
        /// order.
        index: usize,
        /// Underlying JavaScript error.
        error: JsError,
    },
    /// The document contains more inline `<script>` elements than
    /// [`ScriptLimits::max_scripts`].
    TooManyScripts {
        /// Number of inline `<script>` elements found.
        found: usize,
        /// Configured limit.
        limit: usize,
    },
    /// The total interpreter step budget [`ScriptLimits::max_total_steps`]
    /// was exhausted while executing a script.
    ScriptBudgetExceeded {
        /// Configured total budget in steps.
        limit: u64,
    },
}

impl core::fmt::Display for ScriptRenderError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            ScriptRenderError::Html(e) => write!(f, "HTML error: {e}"),
            ScriptRenderError::Css(e) => write!(f, "CSS error: {e}"),
            ScriptRenderError::Layout(e) => write!(f, "layout error: {e}"),
            ScriptRenderError::Framebuffer(e) => write!(f, "framebuffer error: {e}"),
            ScriptRenderError::Script { index, error } => {
                write!(f, "script error in inline script #{index}: {error}")
            }
            ScriptRenderError::TooManyScripts { found, limit } => {
                write!(f, "too many inline scripts ({found}) exceed limit {limit}")
            }
            ScriptRenderError::ScriptBudgetExceeded { limit } => {
                write!(f, "total script step budget exceeded ({limit} steps)")
            }
        }
    }
}

impl std::error::Error for ScriptRenderError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ScriptRenderError::Html(e) => Some(e),
            ScriptRenderError::Css(e) => Some(e),
            ScriptRenderError::Layout(e) => Some(e),
            ScriptRenderError::Framebuffer(e) => Some(e),
            ScriptRenderError::Script { error, .. } => Some(error),
            ScriptRenderError::TooManyScripts { .. }
            | ScriptRenderError::ScriptBudgetExceeded { .. } => None,
        }
    }
}

impl From<HtmlError> for ScriptRenderError {
    fn from(value: HtmlError) -> Self {
        ScriptRenderError::Html(value)
    }
}

impl From<CssError> for ScriptRenderError {
    fn from(value: CssError) -> Self {
        ScriptRenderError::Css(value)
    }
}

impl From<LayoutError> for ScriptRenderError {
    fn from(value: LayoutError) -> Self {
        ScriptRenderError::Layout(value)
    }
}

impl From<FramebufferError> for ScriptRenderError {
    fn from(value: FramebufferError) -> Self {
        ScriptRenderError::Framebuffer(value)
    }
}

/// Complete output of one scripted rendering pass.
///
/// The four rendered fields mirror [`RenderedPage`]; the remaining fields are
/// script execution diagnostics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptedPage {
    /// Laid-out box tree in viewport coordinates.
    pub layout: LayoutBox,
    /// Drawing commands used to paint the framebuffer.
    pub display_list: DisplayList,
    /// Rendered opaque RGBA framebuffer of the viewport size.
    pub framebuffer: Framebuffer,
    /// Binary P6 PPM encoding of `framebuffer`.
    pub ppm: Vec<u8>,
    /// Document title metadata: the text of the first `<title>` element in
    /// the parsed document, updated by scripted `document.title` writes.
    pub title: String,
    /// Number of inline `<script>` elements executed.
    pub scripts_executed: usize,
    /// Script error diagnostics. Under fail-closed execution a failing script
    /// returns [`ScriptRenderError::Script`] instead of a page, so a
    /// successful `ScriptedPage` always has this empty.
    pub script_errors: Vec<String>,
    /// Log lines emitted through `print`/`console.*`, in execution order.
    pub script_logs: Vec<String>,
}

/// Run the full pipeline: parse HTML and CSS, resolve styles, lay out, build
/// a display list, rasterize into a framebuffer, and export PPM bytes.
///
/// Stages run in order and the first error is returned as [`EngineError`].
/// Layout results, display lists, framebuffers, and PPM output are fully
/// deterministic for equal inputs. No scripts are executed; see
/// [`render_page_scripted`] for inline-script execution with DOM mutation.
pub fn render_page(
    html: &str,
    css: &str,
    limits: &EngineLimits,
) -> Result<RenderedPage, EngineError> {
    let dom = parse_html(html, &limits.html)?;
    render_parsed(&dom, css, limits)
}

/// Run the scripted pipeline: parse HTML once, execute inline `<script>`
/// elements in document order with a DOM-backed host that mutates the parsed
/// tree, then run CSS cascade, layout, paint, and PPM export on the mutated
/// DOM.
///
/// Semantics, limits, ordering, and fail-closed error behavior are documented
/// at the crate level. Each inline script runs in a fresh interpreter, so
/// global state does not carry across `<script>` tags, while DOM mutations
/// persist in the tree. External `<script src>` elements are skipped.
///
/// # Errors
/// Returns [`ScriptRenderError`] for HTML/CSS/layout/framebuffer failures,
/// script count or total-step budget violations, or any script syntax,
/// runtime, limit, or host/DOM error. Script failures are fail-closed: no
/// partial page is returned.
pub fn render_page_scripted(
    html: &str,
    css: &str,
    limits: &EngineLimits,
    script_limits: &ScriptLimits,
) -> Result<ScriptedPage, ScriptRenderError> {
    let mut dom = parse_html(html, &limits.html).map_err(ScriptRenderError::Html)?;
    let mut title = document_title(&dom);
    let scripts = collect_inline_scripts(&dom);
    if scripts.len() > script_limits.max_scripts {
        return Err(ScriptRenderError::TooManyScripts {
            found: scripts.len(),
            limit: script_limits.max_scripts,
        });
    }

    let mut logs = Vec::new();
    let mut remaining = script_limits.max_total_steps;
    for (index, source) in scripts.iter().enumerate() {
        let effective_steps = script_limits.js.max_steps.min(remaining);
        let script_limits_for_run = JsLimits {
            max_steps: effective_steps,
            ..script_limits.js
        };
        let (outcome, script_logs) =
            run_script(&mut dom, &mut title, source, &script_limits_for_run, limits.html);
        logs.extend(script_logs);
        match outcome {
            Ok(report) => {
                remaining = remaining.saturating_sub(report.steps);
            }
            Err(error) => {
                let budget_limited = effective_steps < script_limits.js.max_steps;
                return if budget_limited && matches!(error, JsError::StepLimit { .. }) {
                    Err(ScriptRenderError::ScriptBudgetExceeded {
                        limit: script_limits.max_total_steps,
                    })
                } else {
                    Err(ScriptRenderError::Script { index, error })
                };
            }
        }
    }

    let page = render_parsed(&dom, css, limits).map_err(|error| match error {
        EngineError::Html(e) => ScriptRenderError::Html(e),
        EngineError::Css(e) => ScriptRenderError::Css(e),
        EngineError::Layout(e) => ScriptRenderError::Layout(e),
        EngineError::Framebuffer(e) => ScriptRenderError::Framebuffer(e),
    })?;

    Ok(ScriptedPage {
        layout: page.layout,
        display_list: page.display_list,
        framebuffer: page.framebuffer,
        ppm: page.ppm,
        title,
        scripts_executed: scripts.len(),
        script_errors: Vec::new(),
        script_logs: logs,
    })
}

/// CSS cascade, style resolution, layout, display list, framebuffer, and PPM
/// export over an already-parsed DOM (HTML parsing has already happened).
fn render_parsed(
    dom: &[Node],
    css: &str,
    limits: &EngineLimits,
) -> Result<RenderedPage, EngineError> {
    let sheet = parse_stylesheet(css, &limits.css)?;

    let elements = collect_elements(dom);
    let mut resolved: Vec<Resolved> = Vec::with_capacity(elements.len());
    for (index, element) in elements.iter().enumerate() {
        let declarations = computed_style(&sheet, &elements, index);
        let parent = element.parent.and_then(|p| resolved.get(p));
        resolved.push(resolve_style(&element.tag, parent, &declarations));
    }

    let layout_root = build_layout_root(dom, &resolved);
    let layout_box = layout(&layout_root, &limits.layout)?;
    let viewport_width = limits.layout.viewport_width;
    let viewport_height = limits.layout.viewport_height;
    let display_list = build_display_list(&layout_box, viewport_width, viewport_height);

    let mut framebuffer = Framebuffer::new(viewport_width, viewport_height)?;
    display_list.render(&mut framebuffer);
    let ppm = framebuffer.to_ppm();

    Ok(RenderedPage {
        layout: layout_box,
        display_list,
        framebuffer,
        ppm,
    })
}

/// Build the deterministic display list for a laid-out page.
///
/// Commands are, in order: a [`Color::WHITE`] fill of the viewport, a
/// `PushClip` of the viewport, then box painting in document pre-order
/// (element background fills, border fills, and `DrawText` for non-empty
/// text boxes), and a final `PopClip`. See the crate documentation for the
/// paint order and text scale rule.
pub fn build_display_list(
    layout: &LayoutBox,
    viewport_width: u32,
    viewport_height: u32,
) -> DisplayList {
    let vw = viewport_width.min(i32::MAX as u32) as i32;
    let vh = viewport_height.min(i32::MAX as u32) as i32;
    let viewport = Rect::new(0, 0, vw, vh);
    let mut list = DisplayList::new();
    list.fill_rect(viewport, DEFAULT_BACKGROUND_COLOR);
    list.push_clip(viewport);
    emit_paint_commands(layout, PaintStyle::default(), &mut list);
    list.pop_clip();
    list
}

fn color_from_rgba(rgba: [u8; 4]) -> Color {
    Color::rgba(rgba[0], rgba[1], rgba[2], rgba[3])
}

/// Derive the bitmap font scale from a resolved font size.
///
/// The layout engine advances `max(1, font_size / 2)` pixels per character;
/// the bitmap font cell advance is 6 pixels times `scale`, so
/// `clamp((font_size + 6) / 12, 1, 8)` keeps text roughly aligned with the
/// laid-out advance (16px -> 1, 24px -> 2, 32px -> 3).
fn text_scale(font_size: i32) -> u32 {
    let size = i64::from(font_size.max(0));
    ((size + 6) / 12).clamp(1, 8) as u32
}

/// Paint element backgrounds, borders, and text in document pre-order.
///
/// Text boxes inherit the paint (text color and font size) of their nearest
/// element ancestor, matching CSS `color`/`font-size` inheritance. Iterative
/// so deep box trees never recurse.
fn emit_paint_commands(root: &LayoutBox, initial_paint: PaintStyle, list: &mut DisplayList) {
    let mut stack: Vec<(&LayoutBox, PaintStyle)> = vec![(root, initial_paint)];
    while let Some((b, inherited)) = stack.pop() {
        let paint = if b.tag.is_some() { b.paint } else { inherited };

        if b.tag.is_some() && matches!(b.kind, BoxKind::Block | BoxKind::Inline) {
            let background = color_from_rgba(paint.background_color);
            if background.a != 0 {
                list.fill_rect(Rect::new(b.x, b.y, b.width, b.height), background);
            }
            let border = color_from_rgba(paint.border_color);
            if border.a != 0 && b.width > 0 && b.height > 0 {
                let top = b.border_top.clamp(0, b.height);
                let bottom = b.border_bottom.clamp(0, b.height);
                let left = b.border_left.clamp(0, b.width);
                let right = b.border_right.clamp(0, b.width);
                if top > 0 {
                    list.fill_rect(Rect::new(b.x, b.y, b.width, top), border);
                }
                if bottom > 0 {
                    list.fill_rect(
                        Rect::new(b.x, b.y.saturating_add(b.height).saturating_sub(bottom), b.width, bottom),
                        border,
                    );
                }
                if left > 0 {
                    list.fill_rect(Rect::new(b.x, b.y, left, b.height), border);
                }
                if right > 0 {
                    list.fill_rect(
                        Rect::new(b.x.saturating_add(b.width).saturating_sub(right), b.y, right, b.height),
                        border,
                    );
                }
            }
        }

        if b.kind == BoxKind::Text && !b.text.is_empty() {
            list.draw_text(
                b.content_x,
                b.content_y,
                &b.text,
                color_from_rgba(paint.color),
                text_scale(paint.font_size),
            );
        }

        for child in b.children.iter().rev() {
            stack.push((child, paint));
        }
    }
}

/// Flatten the parsed DOM into the pre-order element list used by the CSS
/// selector matcher. Text nodes are skipped; parent links point at the
/// nearest ancestor element.
fn collect_elements(roots: &[Node]) -> Vec<CssElementNode> {
    let mut elements: Vec<CssElementNode> = Vec::new();
    let mut stack: Vec<(&Node, Option<usize>)> = Vec::new();
    for root in roots.iter().rev() {
        stack.push((root, None));
    }
    while let Some((node, parent)) = stack.pop() {
        if let Node::Element {
            tag,
            attrs,
            children,
        } = node
        {
            let index = elements.len();
            let mut id: Option<String> = None;
            let mut classes: Vec<String> = Vec::new();
            for attr in attrs {
                match attr.name.as_str() {
                    "id" => {
                        if id.is_none() {
                            id = Some(attr.value.clone());
                        }
                    }
                    "class" => {
                        classes.extend(
                            attr.value
                                .split_ascii_whitespace()
                                .map(str::to_string),
                        );
                    }
                    _ => {}
                }
            }
            elements.push(CssElementNode {
                tag: tag.clone(),
                id,
                classes,
                parent,
            });
            for child in children.iter().rev() {
                stack.push((child, Some(index)));
            }
        }
    }
    elements
}

/// A resolved layout style plus the line-height value that descendants
/// inherit.
#[derive(Debug, Clone)]
struct Resolved {
    style: Style,
    line_height_spec: LineHeightSpec,
}

/// Inherited line-height representation: a fixed px value or a unitless
/// factor multiplied by the element's own font size.
#[derive(Debug, Clone, Copy)]
enum LineHeightSpec {
    Px(i32),
    Factor(f64),
}

/// Resolve one element's layout style from UA-like defaults, inherited
/// values, and the cascaded author declarations (in winning source order).
fn resolve_style(
    tag: &str,
    parent: Option<&Resolved>,
    declarations: &[(String, String)],
) -> Resolved {
    let parent_style = parent.map(|r| &r.style);
    let inherited_font_size = parent_style.map_or(16, |s| s.font_size);
    let inherited_line_height = parent
        .map_or(LineHeightSpec::Factor(1.25), |r| r.line_height_spec);
    let inherited_align = parent_style.map_or(TextAlign::Left, |s| s.text_align);
    let inherited_white_space = parent_style.map_or(WhiteSpace::Normal, |s| s.white_space);
    let inherited_color = parent_style.map_or([0, 0, 0, 255], |s| s.color);

    let mut color = inherited_color;
    let mut background: Option<ParsedColor> = None;
    let mut border_color: Option<ParsedColor> = None;
    let mut border_suppressed = [false; 4];

    let mut display = ua_display(tag);
    let mut width = Dimension::Auto;
    let mut height = Dimension::Auto;
    let mut min_width: Option<i32> = None;
    let mut max_width: Option<i32> = None;
    let mut min_height: Option<i32> = None;
    let mut max_height: Option<i32> = None;
    let mut margins = [0i32; 4]; // top, right, bottom, left
    let mut paddings = [0i32; 4];
    let mut borders = [0i32; 4];
    if tag == "body" {
        margins = [8, 8, 8, 8];
    }

    let ua_font_size = ua_font_size(tag);
    let mut font_size: Option<i32> = ua_font_size;
    let mut line_height_spec: Option<LineHeightSpec> = if ua_font_size.is_some() {
        Some(LineHeightSpec::Factor(1.25))
    } else {
        None
    };
    let mut text_align: Option<TextAlign> = None;
    let mut white_space: Option<WhiteSpace> = ua_white_space(tag);

    for (property, value) in declarations {
        match property.as_str() {
            "display" => {
                if let Some(v) = parse_display(value) {
                    display = v;
                }
            }
            "width" => {
                if let Some(v) = parse_dimension(value) {
                    width = v;
                }
            }
            "height" => {
                if let Some(v) = parse_dimension(value) {
                    height = v;
                }
            }
            "min-width" => {
                if let Some(v) = parse_px(value) {
                    min_width = Some(v);
                }
            }
            "max-width" => {
                if let Some(v) = parse_px(value) {
                    max_width = Some(v);
                }
            }
            "min-height" => {
                if let Some(v) = parse_px(value) {
                    min_height = Some(v);
                }
            }
            "max-height" => {
                if let Some(v) = parse_px(value) {
                    max_height = Some(v);
                }
            }
            "margin" => {
                if let Some(v) = parse_box_shorthand(value, true) {
                    margins = v;
                }
            }
            "margin-top" => {
                if let Some(v) = parse_nonneg_or_auto(value, true) {
                    margins[0] = v;
                }
            }
            "margin-right" => {
                if let Some(v) = parse_nonneg_or_auto(value, true) {
                    margins[1] = v;
                }
            }
            "margin-bottom" => {
                if let Some(v) = parse_nonneg_or_auto(value, true) {
                    margins[2] = v;
                }
            }
            "margin-left" => {
                if let Some(v) = parse_nonneg_or_auto(value, true) {
                    margins[3] = v;
                }
            }
            "padding" => {
                if let Some(v) = parse_box_shorthand(value, false) {
                    paddings = v;
                }
            }
            "padding-top" => {
                if let Some(v) = parse_nonneg_or_auto(value, false) {
                    paddings[0] = v;
                }
            }
            "padding-right" => {
                if let Some(v) = parse_nonneg_or_auto(value, false) {
                    paddings[1] = v;
                }
            }
            "padding-bottom" => {
                if let Some(v) = parse_nonneg_or_auto(value, false) {
                    paddings[2] = v;
                }
            }
            "padding-left" => {
                if let Some(v) = parse_nonneg_or_auto(value, false) {
                    paddings[3] = v;
                }
            }
            "color" => {
                if let Some(v) = parse_color(value) {
                    color = resolve_parsed_color(v, inherited_color);
                }
            }
            "background-color" => {
                if let Some(v) = parse_color(value) {
                    background = Some(v);
                }
            }
            "background" => {
                if let Some(v) = parse_background_shorthand(value) {
                    background = Some(v);
                }
            }
            "border-color" => {
                if let Some(v) = parse_last_color(value) {
                    border_color = Some(v);
                }
            }
            "border-top-color" => {
                if let Some(v) = parse_color(value) {
                    border_color = Some(v);
                }
            }
            "border-right-color" => {
                if let Some(v) = parse_color(value) {
                    border_color = Some(v);
                }
            }
            "border-bottom-color" => {
                if let Some(v) = parse_color(value) {
                    border_color = Some(v);
                }
            }
            "border-left-color" => {
                if let Some(v) = parse_color(value) {
                    border_color = Some(v);
                }
            }
            "border-style" => {
                if let Some(v) = parse_border_style_box(value) {
                    border_suppressed = v;
                }
            }
            "border-top-style" => {
                if let Some(v) = parse_border_style(value) {
                    border_suppressed[0] = v;
                }
            }
            "border-right-style" => {
                if let Some(v) = parse_border_style(value) {
                    border_suppressed[1] = v;
                }
            }
            "border-bottom-style" => {
                if let Some(v) = parse_border_style(value) {
                    border_suppressed[2] = v;
                }
            }
            "border-left-style" => {
                if let Some(v) = parse_border_style(value) {
                    border_suppressed[3] = v;
                }
            }
            "border" => {
                if let Some(v) = parse_border_parts(value) {
                    borders = [v.width; 4];
                    if let Some(suppressed) = v.style_suppressed {
                        border_suppressed = [suppressed; 4];
                    }
                    if let Some(c) = v.color {
                        border_color = Some(c);
                    }
                }
            }
            "border-width" => {
                if let Some(v) = parse_border_width_box(value) {
                    borders = v;
                }
            }
            "border-top" => {
                if let Some(v) = parse_border_parts(value) {
                    borders[0] = v.width;
                    if let Some(suppressed) = v.style_suppressed {
                        border_suppressed[0] = suppressed;
                    }
                    if let Some(c) = v.color {
                        border_color = Some(c);
                    }
                }
            }
            "border-right" => {
                if let Some(v) = parse_border_parts(value) {
                    borders[1] = v.width;
                    if let Some(suppressed) = v.style_suppressed {
                        border_suppressed[1] = suppressed;
                    }
                    if let Some(c) = v.color {
                        border_color = Some(c);
                    }
                }
            }
            "border-bottom" => {
                if let Some(v) = parse_border_parts(value) {
                    borders[2] = v.width;
                    if let Some(suppressed) = v.style_suppressed {
                        border_suppressed[2] = suppressed;
                    }
                    if let Some(c) = v.color {
                        border_color = Some(c);
                    }
                }
            }
            "border-left" => {
                if let Some(v) = parse_border_parts(value) {
                    borders[3] = v.width;
                    if let Some(suppressed) = v.style_suppressed {
                        border_suppressed[3] = suppressed;
                    }
                    if let Some(c) = v.color {
                        border_color = Some(c);
                    }
                }
            }
            "border-top-width" => {
                if let Some(v) = parse_border_width_token(value) {
                    borders[0] = v;
                }
            }
            "border-right-width" => {
                if let Some(v) = parse_border_width_token(value) {
                    borders[1] = v;
                }
            }
            "border-bottom-width" => {
                if let Some(v) = parse_border_width_token(value) {
                    borders[2] = v;
                }
            }
            "border-left-width" => {
                if let Some(v) = parse_border_width_token(value) {
                    borders[3] = v;
                }
            }
            "font-size" => {
                if let Some(v) = parse_font_size(value, inherited_font_size) {
                    font_size = Some(v);
                }
            }
            "line-height" => {
                if let Some(v) = parse_line_height(value) {
                    line_height_spec = Some(v);
                }
            }
            "text-align" => {
                if let Some(v) = parse_text_align(value) {
                    text_align = Some(v);
                }
            }
            "white-space" => {
                if let Some(v) = parse_white_space(value) {
                    white_space = Some(v);
                }
            }
            _ => {}
        }
    }

    let font_size = font_size.unwrap_or(inherited_font_size);
    let spec = line_height_spec.unwrap_or(inherited_line_height);
    let background_color = background
        .map(|c| resolve_parsed_color(c, color))
        .unwrap_or([0, 0, 0, 0]);
    let border_color = border_color
        .map(|c| resolve_parsed_color(c, color))
        .unwrap_or(color);
    for (width, suppressed) in borders.iter_mut().zip(border_suppressed) {
        if suppressed {
            *width = 0;
        }
    }
    let line_height = match spec {
        LineHeightSpec::Px(px) => px,
        LineHeightSpec::Factor(factor) => clamp_px_f64(font_size as f64 * factor),
    };

    Resolved {
        style: Style {
            display,
            width,
            height,
            min_width,
            max_width,
            min_height,
            max_height,
            margin_top: margins[0],
            margin_right: margins[1],
            margin_bottom: margins[2],
            margin_left: margins[3],
            padding_top: paddings[0],
            padding_right: paddings[1],
            padding_bottom: paddings[2],
            padding_left: paddings[3],
            border_top: borders[0],
            border_right: borders[1],
            border_bottom: borders[2],
            border_left: borders[3],
            font_size,
            line_height,
            text_align: text_align.unwrap_or(inherited_align),
            white_space: white_space.unwrap_or(inherited_white_space),
            color,
            background_color,
            border_color,
        },
        line_height_spec: spec,
    }
}

/// User-agent-like default display mode for an HTML tag.
fn ua_display(tag: &str) -> Display {
    match tag {
        "html" | "body" | "div" | "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "ul" | "ol"
        | "li" | "section" | "article" | "header" | "footer" | "main" | "nav" | "blockquote"
        | "pre" | "hr" | "form" | "fieldset" | "figure" | "figcaption" | "dl" | "dt" | "dd" => {
            Display::Block
        }
        "head" | "style" | "script" | "title" | "meta" | "link" | "base" | "template" => {
            Display::None
        }
        _ => Display::Inline,
    }
}

/// User-agent-like default font size for headings.
fn ua_font_size(tag: &str) -> Option<i32> {
    match tag {
        "h1" => Some(32),
        "h2" => Some(24),
        "h3" => Some(19),
        "h4" => Some(16),
        "h5" => Some(13),
        "h6" => Some(11),
        _ => None,
    }
}

/// User-agent-like default white-space mode.
fn ua_white_space(tag: &str) -> Option<WhiteSpace> {
    if tag == "pre" {
        Some(WhiteSpace::Pre)
    } else {
        None
    }
}

/// Round a finite pixel value to an integer in `[0, MAX_COORD]`.
/// Negative and non-finite values become `0`.
fn clamp_px_f64(value: f64) -> i32 {
    if !value.is_finite() || value <= 0.0 {
        0
    } else if value >= MAX_COORD as f64 {
        MAX_COORD
    } else {
        value.round() as i32
    }
}

/// Parse a px length (`0`, `12`, `12px`, `2.5px`). Returns `None` for any
/// other unit or malformed number.
fn parse_px(value: &str) -> Option<i32> {
    let low = value.trim().to_ascii_lowercase();
    if low == "0" {
        return Some(0);
    }
    let number = low.strip_suffix("px")?.trim();
    let parsed: f64 = number.parse().ok()?;
    if !parsed.is_finite() {
        return None;
    }
    Some(clamp_px_f64(parsed))
}

/// Parse a margin or padding value: px or (when allowed) `auto` as `0`.
fn parse_nonneg_or_auto(value: &str, allow_auto: bool) -> Option<i32> {
    let low = value.trim().to_ascii_lowercase();
    if low == "auto" {
        return if allow_auto { Some(0) } else { None };
    }
    parse_px(&low)
}

/// Expand 1-4 box shorthand values into `[top, right, bottom, left]`.
fn expand4(values: &[i32]) -> [i32; 4] {
    match values {
        [a] => [*a; 4],
        [a, b] => [*a, *b, *a, *b],
        [a, b, c] => [*a, *b, *c, *b],
        [a, b, c, d] => [*a, *b, *c, *d],
        _ => [0; 4],
    }
}

/// Parse a 1-4 value margin/padding shorthand.
fn parse_box_shorthand(value: &str, allow_auto: bool) -> Option<[i32; 4]> {
    let tokens: Vec<&str> = value.split_ascii_whitespace().collect();
    if tokens.is_empty() || tokens.len() > 4 {
        return None;
    }
    let mut values = Vec::with_capacity(tokens.len());
    for token in tokens {
        values.push(parse_nonneg_or_auto(token, allow_auto)?);
    }
    Some(expand4(&values))
}

/// Parse a `width`/`height` value: `auto`, px, or percentage.
fn parse_dimension(value: &str) -> Option<Dimension> {
    let low = value.trim().to_ascii_lowercase();
    if low == "auto" {
        return Some(Dimension::Auto);
    }
    if let Some(number) = low.strip_suffix('%') {
        let parsed: f64 = number.trim().parse().ok()?;
        if !parsed.is_finite() {
            return None;
        }
        return Some(Dimension::Percent(
            parsed.clamp(0.0, MAX_COORD as f64) as f32
        ));
    }
    parse_px(&low).map(Dimension::Px)
}

/// Parse one border width token: px or `thin`/`medium`/`thick`/`none`.
fn parse_border_width_token(token: &str) -> Option<i32> {
    let low = token.trim().to_ascii_lowercase();
    match low.as_str() {
        "thin" => Some(1),
        "medium" => Some(3),
        "thick" => Some(5),
        "none" | "hidden" => Some(0),
        _ => parse_px(&low),
    }
}

/// A parsed color token before `currentColor` is resolved against the
/// element's computed text color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParsedColor {
    /// Concrete RGBA8 value.
    Rgba([u8; 4]),
    /// CSS `currentColor`, resolving to the element's computed `color`.
    CurrentColor,
}

/// Resolves a [`ParsedColor`] against the element's computed text color.
fn resolve_parsed_color(value: ParsedColor, current: [u8; 4]) -> [u8; 4] {
    match value {
        ParsedColor::Rgba(rgba) => rgba,
        ParsedColor::CurrentColor => current,
    }
}

/// Splits a CSS value on ASCII whitespace while keeping parenthesized
/// function arguments (such as `rgb(1, 2, 3)`) in a single token.
fn split_css_tokens(value: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut depth: u32 = 0;
    for ch in value.chars() {
        match ch {
            '(' => {
                depth = depth.saturating_add(1);
                current.push(ch);
            }
            ')' => {
                depth = depth.saturating_sub(1);
                current.push(ch);
            }
            c if c.is_ascii_whitespace() && depth == 0 => {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

/// Parses one hex digit.
fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Parses a hex color without the leading `#` (`rgb`, `rgba`, `rrggbb`,
/// `rrggbbaa`).
fn parse_hex_color(hex: &str) -> Option<[u8; 4]> {
    let bytes = hex.as_bytes();
    let expand = |hi: u8, lo: u8| -> Option<u8> {
        Some(hex_nibble(hi)? * 16 + hex_nibble(lo)?)
    };
    match bytes.len() {
        3 | 4 => {
            let mut out = [255u8; 4];
            for (i, &b) in bytes.iter().enumerate() {
                let nib = hex_nibble(b)?;
                out[i] = nib * 16 + nib;
            }
            Some(out)
        }
        6 | 8 => {
            let mut out = [255u8; 4];
            let channels = bytes.len() / 2;
            for i in 0..channels {
                out[i] = expand(bytes[i * 2], bytes[i * 2 + 1])?;
            }
            Some(out)
        }
        _ => None,
    }
}

/// Looks up a CSS named color (lowercase).
fn named_color(name: &str) -> Option<[u8; 4]> {
    let rgba = match name {
        "black" => [0, 0, 0, 255],
        "white" => [255, 255, 255, 255],
        "red" => [255, 0, 0, 255],
        "green" => [0, 128, 0, 255],
        "blue" => [0, 0, 255, 255],
        "gray" | "grey" => [128, 128, 128, 255],
        "yellow" => [255, 255, 0, 255],
        "cyan" | "aqua" => [0, 255, 255, 255],
        "magenta" | "fuchsia" => [255, 0, 255, 255],
        "orange" => [255, 165, 0, 255],
        "purple" => [128, 0, 128, 255],
        "navy" => [0, 0, 128, 255],
        "teal" => [0, 128, 128, 255],
        "silver" => [192, 192, 192, 255],
        "maroon" => [128, 0, 0, 255],
        "lime" => [0, 255, 0, 255],
        "olive" => [128, 128, 0, 255],
        "pink" => [255, 192, 203, 255],
        "brown" => [165, 42, 42, 255],
        "gold" => [255, 215, 0, 255],
        "transparent" => [0, 0, 0, 0],
        _ => return None,
    };
    Some(rgba)
}

/// Parses one `rgb()` channel: a number in `0..=255` or a percentage.
fn parse_rgb_channel(token: &str) -> Option<u8> {
    let token = token.trim();
    if token.is_empty() {
        return None;
    }
    let value: f64 = if let Some(pct) = token.strip_suffix('%') {
        let parsed: f64 = pct.trim().parse().ok()?;
        if !parsed.is_finite() {
            return None;
        }
        parsed.clamp(0.0, 100.0) * 2.55
    } else {
        let parsed: f64 = token.parse().ok()?;
        if !parsed.is_finite() {
            return None;
        }
        parsed.clamp(0.0, 255.0)
    };
    Some(value.round() as u8)
}

/// Parses an alpha channel: a number in `0..=1` or a percentage.
fn parse_alpha_channel(token: &str) -> Option<u8> {
    let token = token.trim();
    if token.is_empty() {
        return None;
    }
    let value: f64 = if let Some(pct) = token.strip_suffix('%') {
        let parsed: f64 = pct.trim().parse().ok()?;
        if !parsed.is_finite() {
            return None;
        }
        parsed.clamp(0.0, 100.0) / 100.0
    } else {
        let parsed: f64 = token.parse().ok()?;
        if !parsed.is_finite() {
            return None;
        }
        parsed.clamp(0.0, 1.0)
    };
    Some((value * 255.0).round() as u8)
}

/// Parses the argument list of `rgb(...)` / `rgba(...)`.
fn parse_rgb_arguments(args: &str) -> Option<[u8; 4]> {
    let (channels, alpha_part) = match args.split_once('/') {
        Some((c, a)) => (c, Some(a.trim())),
        None => (args, None),
    };
    let raw_parts: Vec<&str> = if channels.contains(',') {
        channels.split(',').map(str::trim).collect()
    } else {
        channels.split_whitespace().collect()
    };
    if raw_parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    let (rgb, alpha_token) = match (raw_parts.len(), alpha_part) {
        (3, alpha) => (&raw_parts[..3], alpha),
        (4, None) => (&raw_parts[..3], Some(raw_parts[3])),
        _ => return None,
    };
    let r = parse_rgb_channel(rgb[0])?;
    let g = parse_rgb_channel(rgb[1])?;
    let b = parse_rgb_channel(rgb[2])?;
    let a = match alpha_token {
        Some(token) => parse_alpha_channel(token)?,
        None => 255,
    };
    Some([r, g, b, a])
}

/// Parses a CSS color: named colors, `transparent`, `currentColor`, hex
/// colors, and `rgb()`/`rgba()` functions with numeric or percentage
/// channels. Returns `None` for unsupported or malformed values.
fn parse_color(value: &str) -> Option<ParsedColor> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    let low = trimmed.to_ascii_lowercase();
    if low == "currentcolor" {
        return Some(ParsedColor::CurrentColor);
    }
    if let Some(hex) = low.strip_prefix('#') {
        return parse_hex_color(hex).map(ParsedColor::Rgba);
    }
    if let Some(rgba) = named_color(&low) {
        return Some(ParsedColor::Rgba(rgba));
    }
    if let Some(open) = low.find('(') {
        let name = low[..open].trim();
        let rest = low[open + 1..].trim_end();
        let args = rest.strip_suffix(')')?;
        if name != "rgb" && name != "rgba" {
            return None;
        }
        return parse_rgb_arguments(args).map(ParsedColor::Rgba);
    }
    None
}

/// Parses a `background` shorthand value, returning the last valid color
/// token it contains (or transparent when only `none`/no color is
/// present). `None` means the value was empty or malformed.
fn parse_background_shorthand(value: &str) -> Option<ParsedColor> {
    let tokens = split_css_tokens(value);
    if tokens.is_empty() {
        return None;
    }
    let mut found: Option<ParsedColor> = None;
    let mut saw_none = false;
    for token in &tokens {
        if token.eq_ignore_ascii_case("none") {
            saw_none = true;
            continue;
        }
        if let Some(c) = parse_color(token) {
            found = Some(c);
        }
    }
    if let Some(c) = found {
        Some(c)
    } else if saw_none {
        Some(ParsedColor::Rgba([0, 0, 0, 0]))
    } else {
        // A background shorthand without a color resets the color to
        // transparent (e.g. `background: url(...) no-repeat`).
        Some(ParsedColor::Rgba([0, 0, 0, 0]))
    }
}

/// Parses a `border-color` shorthand, returning the last valid color token
/// since a box carries a single resolved border color.
fn parse_last_color(value: &str) -> Option<ParsedColor> {
    let tokens = split_css_tokens(value);
    let mut found = None;
    for token in &tokens {
        if let Some(c) = parse_color(token) {
            found = Some(c);
        }
    }
    found
}

/// Returns `Some(true)` for `none`/`hidden`, `Some(false)` for a paintable
/// border style, or `None` for an unrecognized token. Dashed, dotted and
/// double borders are painted solid (documented approximation).
fn parse_border_style(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "none" | "hidden" => Some(true),
        "solid" | "dashed" | "dotted" | "double" | "groove" | "ridge" | "inset" | "outset" => {
            Some(false)
        }
        _ => None,
    }
}

/// Parses a 1-4 value `border-style` shorthand.
fn parse_border_style_box(value: &str) -> Option<[bool; 4]> {
    let tokens = split_css_tokens(value);
    if tokens.is_empty() || tokens.len() > 4 {
        return None;
    }
    let mut values = Vec::with_capacity(tokens.len());
    for token in &tokens {
        values.push(parse_border_style(token)?);
    }
    Some(match values.as_slice() {
        [a] => [*a; 4],
        [a, b] => [*a, *b, *a, *b],
        [a, b, c] => [*a, *b, *c, *b],
        [a, b, c, d] => [*a, *b, *c, *d],
        _ => return None,
    })
}

/// Parsed components of a `border` / `border-<side>` shorthand.
#[derive(Debug, Clone, Copy)]
struct BorderParts {
    /// Resolved border width in pixels (`0` when suppressed explicitly or
    /// via `none`/`hidden`).
    width: i32,
    /// Whether the style was explicitly `none`/`hidden` (`Some(true)`), a
    /// paintable style (`Some(false)`), or omitted (`None`).
    style_suppressed: Option<bool>,
    /// Optional color token.
    color: Option<ParsedColor>,
}

/// Parses a border shorthand (`border`, `border-top`, ...): the first width
/// token wins; a style/color alone defaults to `medium` (3); `none` or
/// `hidden` yields 0 and suppresses the border on that side.
fn parse_border_parts(value: &str) -> Option<BorderParts> {
    let tokens = split_css_tokens(value);
    if tokens.is_empty() || tokens.len() > 4 {
        return None;
    }
    let mut width: Option<i32> = None;
    let mut style_suppressed: Option<bool> = None;
    let mut color: Option<ParsedColor> = None;
    for token in &tokens {
        let low = token.to_ascii_lowercase();
        if low == "none" || low == "hidden" {
            style_suppressed = Some(true);
            continue;
        }
        if let Some(suppressed) = parse_border_style(&low) {
            style_suppressed = Some(suppressed);
            continue;
        }
        if let Some(c) = parse_color(&low) {
            color = Some(c);
            continue;
        }
        if width.is_none() {
            if let Some(w) = parse_border_width_token(&low) {
                width = Some(w);
            }
        }
    }
    let suppressed = style_suppressed == Some(true);
    let width = if suppressed {
        0
    } else {
        width.unwrap_or(3)
    };
    if width == 0 && style_suppressed.is_none() {
        // Explicit `0` width still suppresses nothing but paints nothing.
    }
    Some(BorderParts {
        width,
        style_suppressed,
        color,
    })
}

/// Parse a 1-4 value `border-width` shorthand.
fn parse_border_width_box(value: &str) -> Option<[i32; 4]> {
    let tokens: Vec<&str> = value.split_ascii_whitespace().collect();
    if tokens.is_empty() || tokens.len() > 4 {
        return None;
    }
    let mut values = Vec::with_capacity(tokens.len());
    for token in tokens {
        values.push(parse_border_width_token(token)?);
    }
    Some(expand4(&values))
}

/// Parse `font-size`: px, `em`, `%`, or size keywords.
fn parse_font_size(value: &str, parent_font_size: i32) -> Option<i32> {
    let low = value.trim().to_ascii_lowercase();
    match low.as_str() {
        "xx-small" => return Some(9),
        "x-small" => return Some(10),
        "small" => return Some(13),
        "medium" => return Some(16),
        "large" => return Some(18),
        "x-large" => return Some(24),
        "xx-large" => return Some(32),
        _ => {}
    }
    if let Some(v) = parse_px(&low) {
        return Some(v);
    }
    if let Some(number) = low.strip_suffix("em") {
        let parsed: f64 = number.trim().parse().ok()?;
        if !parsed.is_finite() {
            return None;
        }
        return Some(clamp_px_f64(parsed * f64::from(parent_font_size)));
    }
    if let Some(number) = low.strip_suffix('%') {
        let parsed: f64 = number.trim().parse().ok()?;
        if !parsed.is_finite() {
            return None;
        }
        return Some(clamp_px_f64(
            parsed * f64::from(parent_font_size) / 100.0,
        ));
    }
    None
}

/// Parse `line-height`: `normal` (1.25 factor), unitless factor, px, or `%`.
fn parse_line_height(value: &str) -> Option<LineHeightSpec> {
    let low = value.trim().to_ascii_lowercase();
    if low == "normal" {
        return Some(LineHeightSpec::Factor(1.25));
    }
    if let Some(px) = parse_px(&low) {
        return Some(LineHeightSpec::Px(px));
    }
    if let Some(number) = low.strip_suffix('%') {
        let parsed: f64 = number.trim().parse().ok()?;
        if !parsed.is_finite() {
            return None;
        }
        return Some(LineHeightSpec::Factor((parsed / 100.0).clamp(0.0, 1000.0)));
    }
    let parsed: f64 = low.parse().ok()?;
    if !parsed.is_finite() {
        return None;
    }
    Some(LineHeightSpec::Factor(parsed.clamp(0.0, 1000.0)))
}

/// Parse `display`: `block`, `inline`, or `none` (other values ignored).
fn parse_display(value: &str) -> Option<Display> {
    match value.trim().to_ascii_lowercase().as_str() {
        "block" => Some(Display::Block),
        "inline" => Some(Display::Inline),
        "none" => Some(Display::None),
        _ => None,
    }
}

/// Parse `text-align`.
fn parse_text_align(value: &str) -> Option<TextAlign> {
    match value.trim().to_ascii_lowercase().as_str() {
        "left" | "start" => Some(TextAlign::Left),
        "center" => Some(TextAlign::Center),
        "right" | "end" => Some(TextAlign::Right),
        _ => None,
    }
}

/// Parse `white-space`.
fn parse_white_space(value: &str) -> Option<WhiteSpace> {
    match value.trim().to_ascii_lowercase().as_str() {
        "normal" => Some(WhiteSpace::Normal),
        "pre" | "pre-wrap" | "pre-line" => Some(WhiteSpace::Pre),
        _ => None,
    }
}

/// Flat arena entry used while building the layout tree iteratively.
enum FlatNode<'a> {
    Element {
        tag: &'a str,
        style: Style,
    },
    Text {
        text: &'a str,
        style: Style,
    },
}

/// Convert the parsed DOM and resolved element styles into the single
/// [`LayoutNode`] tree expected by `layout()`.
///
/// The DOM walk is iterative (safe for deep documents) and mirrors the
/// pre-order element indexing of [`collect_elements`], so resolved style `i`
/// is applied to element `i`. Non-rendered nodes (`script`, `style`, `head`,
/// ...) are kept with `display: none`; the layout engine excludes them and
/// their subtrees. An empty document yields an empty `html` root, and a
/// multi-root fragment is wrapped in an empty `html` root.
fn build_layout_root(roots: &[Node], resolved: &[Resolved]) -> LayoutNode {
    let mut flat: Vec<(FlatNode<'_>, Option<usize>)> = Vec::new();
    let mut stack: Vec<(&Node, Option<usize>)> = Vec::new();
    for root in roots.iter().rev() {
        stack.push((root, None));
    }
    let mut element_index = 0usize;
    while let Some((node, parent)) = stack.pop() {
        let my_index = flat.len();
        match node {
            Node::Element { tag, children, .. } => {
                let style = resolved
                    .get(element_index)
                    .map(|r| r.style.clone())
                    .unwrap_or_default();
                element_index += 1;
                flat.push((
                    FlatNode::Element {
                        tag: tag.as_str(),
                        style,
                    },
                    parent,
                ));
                for child in children.iter().rev() {
                    stack.push((child, Some(my_index)));
                }
            }
            Node::Text(text) => {
                let style = parent
                    .and_then(|p| flat.get(p))
                    .map(|(node, _)| match node {
                        FlatNode::Element { style, .. } => style.clone(),
                        FlatNode::Text { style, .. } => style.clone(),
                    })
                    .unwrap_or_default();
                flat.push((
                    FlatNode::Text {
                        text: text.as_str(),
                        style,
                    },
                    parent,
                ));
            }
        }
    }

    let mut child_lists: Vec<Vec<LayoutNode>> = (0..flat.len()).map(|_| Vec::new()).collect();
    let mut top: Vec<LayoutNode> = Vec::new();
    for i in (0..flat.len()).rev() {
        let mut children = std::mem::take(&mut child_lists[i]);
        children.reverse();
        let (node, parent) = &flat[i];
        let layout_node = match node {
            FlatNode::Element { tag, style } => LayoutNode::Element {
                tag: (*tag).to_string(),
                style: style.clone(),
                children,
            },
            FlatNode::Text { text, style } => LayoutNode::Text {
                text: (*text).to_string(),
                style: style.clone(),
            },
        };
        match parent {
            Some(p) if *p < child_lists.len() => child_lists[*p].push(layout_node),
            _ => top.push(layout_node),
        }
    }
    top.reverse();

    match top.len() {
        0 => LayoutNode::Element {
            tag: "html".to_string(),
            style: Style::default(),
            children: Vec::new(),
        },
        1 => top.pop().unwrap_or_else(|| LayoutNode::Element {
            tag: "html".to_string(),
            style: Style::default(),
            children: Vec::new(),
        }),
        _ => LayoutNode::Element {
            tag: "html".to_string(),
            style: Style::default(),
            children: top,
        },
    }
}

/// Maximum number of attributes a script may leave on one element.
const MAX_ATTRS_PER_ELEMENT: usize = 1024;

/// Collect the raw source of every inline `<script>` element in document
/// pre-order. Elements with a non-empty `src` attribute are skipped because
/// external scripts are not fetched.
fn collect_inline_scripts(roots: &[Node]) -> Vec<String> {
    let mut scripts = Vec::new();
    let mut stack: Vec<&Node> = Vec::new();
    for root in roots.iter().rev() {
        stack.push(root);
    }
    while let Some(node) = stack.pop() {
        if let Node::Element {
            tag,
            attrs,
            children,
        } = node
        {
            if tag.eq_ignore_ascii_case("script") {
                let has_src = attrs.iter().any(|attr| {
                    attr.name.eq_ignore_ascii_case("src") && !attr.value.trim().is_empty()
                });
                if !has_src {
                    scripts.push(text_content(node));
                }
                continue;
            }
            for child in children.iter().rev() {
                stack.push(child);
            }
        }
    }
    scripts
}

/// Extract the initial document title from the first `<title>` element in
/// document pre-order, or the empty string when absent.
fn document_title(roots: &[Node]) -> String {
    let mut stack: Vec<&Node> = roots.iter().rev().collect();
    while let Some(node) = stack.pop() {
        if let Node::Element {
            tag, children, ..
        } = node
        {
            if tag.eq_ignore_ascii_case("title") {
                return text_content(node);
            }
            for child in children.iter().rev() {
                stack.push(child);
            }
        }
    }
    String::new()
}

/// Execute one script against `roots`, returning the evaluation report and
/// any host log lines emitted before completion or failure.
fn run_script(
    roots: &mut Vec<Node>,
    title: &mut String,
    source: &str,
    limits: &JsLimits,
    html_limits: HtmlLimits,
) -> (Result<EvalReport, JsError>, Vec<String>) {
    let mut tree = HostTree::from_dom(std::mem::take(roots), html_limits);
    let (result, logs) = {
        let mut host = DomHost {
            tree: &mut tree,
            title,
            logs: Vec::new(),
        };
        let result = eval_with_host_report(source, limits, &mut host);
        let logs = std::mem::take(&mut host.logs);
        (result, logs)
    };
    *roots = tree.into_dom();
    (result, logs)
}

/// DOM-backed [`Host`] that mutates the parsed HTML tree while one script
/// runs.
///
/// Structural mutations go through [`HostTree`], which keeps stable element
/// handles across sibling insertions and removals and rejects cycles, depth
/// limit violations, and node-count limit violations fail-closed.
struct DomHost<'a> {
    tree: &'a mut HostTree,
    title: &'a mut String,
    logs: Vec<String>,
}

impl Host for DomHost<'_> {
    fn log(&mut self, message: &str) {
        self.logs.push(message.to_string());
    }

    fn document_get_element_by_id(&mut self, id: &str) -> Option<ElementId> {
        self.tree.get_element_by_id(id)
    }

    fn document_get_title(&mut self) -> Option<String> {
        Some(self.title.clone())
    }

    fn document_set_title(&mut self, title: &str) -> bool {
        if title.len() > self.tree.limits.max_text_len {
            return false;
        }
        *self.title = title.to_string();
        true
    }

    fn document_create_element(&mut self, tag: &str) -> Option<ElementId> {
        self.tree.create_element(tag)
    }

    fn element_get_text(&mut self, element: ElementId) -> Option<String> {
        self.tree.get_text(element)
    }

    fn element_set_text(&mut self, element: ElementId, text: &str) -> bool {
        self.tree.set_text(element, text)
    }

    fn element_get_attribute(&mut self, element: ElementId, name: &str) -> Option<String> {
        self.tree.get_attribute(element, name)
    }

    fn element_set_attribute(&mut self, element: ElementId, name: &str, value: &str) -> bool {
        self.tree.set_attribute(element, name, value)
    }

    fn element_append_child(&mut self, parent: ElementId, child: ElementId) -> bool {
        self.tree.append_child(parent, child)
    }

    fn element_remove_child(&mut self, parent: ElementId, child: ElementId) -> bool {
        self.tree.remove_child(parent, child)
    }
}

/// Whether `name` is a non-empty attribute name accepted by script mutations.
fn valid_attribute_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().all(|ch| {
            !ch.is_ascii_whitespace()
                && !ch.is_control()
                && !matches!(ch, '=' | '>' | '/' | '"' | '\'' | '<')
        })
}

/// Whether `tag` is a valid lowercased tag name accepted by
/// `document.createElement`.
fn valid_tag_name(tag: &str) -> bool {
    if tag.is_empty() || tag.len() > MAX_TAG_NAME_LEN {
        return false;
    }
    let mut chars = tag.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_alphabetic()
        && chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | ':'))
}

/// A node stored in [`HostTree`].
struct HostNode {
    data: HostNodeData,
    parent: Option<usize>,
    children: Vec<usize>,
    handle: Option<ElementId>,
}

/// Element or text payload of a [`HostNode`].
enum HostNodeData {
    Element { tag: String, attrs: Vec<Attribute> },
    Text(String),
}

/// Stable-handle DOM tree used while one script runs.
///
/// Nodes occupy reusable slots in a vector; element handles are host-generated
/// ids mapped to live slots, so handles survive sibling insertions/removals
/// and become stale only when their node is destroyed.
struct HostTree {
    slots: Vec<Option<HostNode>>,
    free: Vec<usize>,
    roots: Vec<usize>,
    handles: HashMap<ElementId, usize>,
    next_handle: u64,
    live_nodes: usize,
    limits: HtmlLimits,
}

impl HostTree {
    fn from_dom(roots: Vec<Node>, limits: HtmlLimits) -> Self {
        let mut tree = Self {
            slots: Vec::new(),
            free: Vec::new(),
            roots: Vec::new(),
            handles: HashMap::new(),
            next_handle: 0,
            live_nodes: 0,
            limits,
        };
        let mut stack: Vec<(Node, Option<usize>)> = roots
            .into_iter()
            .rev()
            .map(|node| (node, None))
            .collect();
        while let Some((node, parent)) = stack.pop() {
            match node {
                Node::Text(text) => {
                    let id = tree.alloc_slot(HostNode {
                        data: HostNodeData::Text(text),
                        parent,
                        children: Vec::new(),
                        handle: None,
                    });
                    tree.attach_root_or_parent(id, parent);
                }
                Node::Element {
                    tag,
                    attrs,
                    children,
                } => {
                    let id = tree.alloc_slot(HostNode {
                        data: HostNodeData::Element { tag, attrs },
                        parent,
                        children: Vec::new(),
                        handle: None,
                    });
                    tree.assign_handle(id);
                    tree.attach_root_or_parent(id, parent);
                    for child in children.into_iter().rev() {
                        stack.push((child, Some(id)));
                    }
                }
            }
        }
        tree
    }

    fn into_dom(mut self) -> Vec<Node> {
        let mut built: Vec<Option<Node>> = (0..self.slots.len()).map(|_| None).collect();
        let mut output = Vec::new();
        for root in std::mem::take(&mut self.roots) {
            let mut stack = vec![(root, false)];
            while let Some((id, expanded)) = stack.pop() {
                if expanded {
                    let Some(node) = self.slots.get_mut(id).and_then(Option::take) else {
                        continue;
                    };
                    let children: Vec<Node> = node
                        .children
                        .iter()
                        .filter_map(|&child| built.get_mut(child).and_then(Option::take))
                        .collect();
                    let dom_node = match node.data {
                        HostNodeData::Element { tag, attrs } => Node::Element {
                            tag,
                            attrs,
                            children,
                        },
                        HostNodeData::Text(text) => Node::Text(text),
                    };
                    built[id] = Some(dom_node);
                } else if let Some(Some(node)) = self.slots.get(id) {
                    stack.push((id, true));
                    for &child in node.children.iter().rev() {
                        stack.push((child, false));
                    }
                }
            }
            if let Some(node) = built.get_mut(root).and_then(Option::take) {
                output.push(node);
            }
        }
        output
    }

    fn alloc_slot(&mut self, node: HostNode) -> usize {
        let id = if let Some(id) = self.free.pop() {
            self.slots[id] = Some(node);
            id
        } else {
            let id = self.slots.len();
            self.slots.push(Some(node));
            id
        };
        self.live_nodes += 1;
        id
    }

    fn assign_handle(&mut self, id: usize) -> ElementId {
        let handle = ElementId(self.next_handle);
        self.next_handle = self.next_handle.saturating_add(1);
        self.handles.insert(handle, id);
        if let Some(Some(node)) = self.slots.get_mut(id) {
            node.handle = Some(handle);
        }
        handle
    }

    fn attach_root_or_parent(&mut self, id: usize, parent: Option<usize>) {
        match parent {
            Some(parent) => {
                if let Some(Some(node)) = self.slots.get_mut(parent) {
                    node.children.push(id);
                }
            }
            None => self.roots.push(id),
        }
    }

    fn resolve(&self, element: ElementId) -> Option<usize> {
        self.handles.get(&element).copied()
    }

    fn is_element(&self, id: usize) -> bool {
        matches!(
            self.slots
                .get(id)
                .and_then(|slot| slot.as_ref())
                .map(|node| &node.data),
            Some(HostNodeData::Element { .. })
        )
    }

    fn depth_of(&self, id: usize) -> usize {
        let mut depth = 1usize;
        let mut current = self
            .slots
            .get(id)
            .and_then(|slot| slot.as_ref())
            .and_then(|node| node.parent);
        let mut guard = self.slots.len().saturating_add(1);
        while let Some(parent) = current {
            depth += 1;
            guard = guard.saturating_sub(1);
            if guard == 0 {
                return self.limits.max_depth.saturating_add(1);
            }
            current = self
                .slots
                .get(parent)
                .and_then(|slot| slot.as_ref())
                .and_then(|node| node.parent);
        }
        depth
    }

    fn subtree_height(&self, root: usize) -> usize {
        let mut deepest = 0usize;
        let mut stack = vec![(root, 1usize)];
        while let Some((id, depth)) = stack.pop() {
            if depth > deepest {
                deepest = depth;
            }
            if let Some(Some(node)) = self.slots.get(id) {
                for &child in &node.children {
                    stack.push((child, depth.saturating_add(1)));
                }
            }
        }
        deepest
    }

    fn subtree_size(&self, root: usize) -> usize {
        let mut count = 0usize;
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            if let Some(Some(node)) = self.slots.get(id) {
                count += 1;
                for &child in &node.children {
                    stack.push(child);
                }
            }
        }
        count
    }

    fn is_ancestor_or_self(&self, ancestor: usize, node: usize) -> bool {
        let mut current = Some(node);
        let mut guard = self.slots.len().saturating_add(1);
        while let Some(id) = current {
            if id == ancestor {
                return true;
            }
            guard = guard.saturating_sub(1);
            if guard == 0 {
                return true;
            }
            current = self
                .slots
                .get(id)
                .and_then(|slot| slot.as_ref())
                .and_then(|node| node.parent);
        }
        false
    }

    fn free_subtree(&mut self, root: usize) {
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            let Some(node) = self.slots.get_mut(id).and_then(Option::take) else {
                continue;
            };
            for &child in &node.children {
                stack.push(child);
            }
            if let Some(handle) = node.handle {
                self.handles.remove(&handle);
            }
            self.free.push(id);
            self.live_nodes = self.live_nodes.saturating_sub(1);
        }
    }

    fn text_content_of(&self, root: usize) -> String {
        let mut out = String::new();
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            let Some(node) = self.slots.get(id).and_then(|slot| slot.as_ref()) else {
                continue;
            };
            match &node.data {
                HostNodeData::Text(text) => out.push_str(text),
                HostNodeData::Element { .. } => {
                    for &child in node.children.iter().rev() {
                        stack.push(child);
                    }
                }
            }
        }
        out
    }

    fn get_element_by_id(&self, id: &str) -> Option<ElementId> {
        let mut stack: Vec<usize> = self.roots.iter().rev().copied().collect();
        while let Some(slot_id) = stack.pop() {
            let Some(node) = self.slots.get(slot_id).and_then(|slot| slot.as_ref()) else {
                continue;
            };
            if let HostNodeData::Element { attrs, .. } = &node.data {
                if attrs.iter().any(|attr| attr.name == "id" && attr.value == id) {
                    if let Some(handle) = node.handle {
                        return Some(handle);
                    }
                }
            }
            for &child in node.children.iter().rev() {
                stack.push(child);
            }
        }
        None
    }

    fn create_element(&mut self, tag: &str) -> Option<ElementId> {
        let tag = tag.to_ascii_lowercase();
        if !valid_tag_name(&tag) || self.live_nodes >= self.limits.max_nodes {
            return None;
        }
        let id = self.alloc_slot(HostNode {
            data: HostNodeData::Element {
                tag,
                attrs: Vec::new(),
            },
            parent: None,
            children: Vec::new(),
            handle: None,
        });
        Some(self.assign_handle(id))
    }

    fn append_child(&mut self, parent_handle: ElementId, child_handle: ElementId) -> bool {
        let Some(parent) = self.resolve(parent_handle) else {
            return false;
        };
        let Some(child) = self.resolve(child_handle) else {
            return false;
        };
        if !self.is_element(parent) || !self.is_element(child) {
            return false;
        }
        if self.is_ancestor_or_self(child, parent) {
            return false;
        }
        let parent_depth = self.depth_of(parent);
        let child_height = self.subtree_height(child);
        if parent_depth.saturating_add(child_height) > self.limits.max_depth {
            return false;
        }
        if let Some(old_parent) = self
            .slots
            .get(child)
            .and_then(|slot| slot.as_ref())
            .and_then(|node| node.parent)
        {
            if let Some(Some(old)) = self.slots.get_mut(old_parent) {
                old.children.retain(|&id| id != child);
            }
        }
        if let Some(Some(node)) = self.slots.get_mut(child) {
            node.parent = Some(parent);
        }
        if let Some(Some(parent_node)) = self.slots.get_mut(parent) {
            parent_node.children.push(child);
        }
        true
    }

    fn remove_child(&mut self, parent_handle: ElementId, child_handle: ElementId) -> bool {
        let Some(parent) = self.resolve(parent_handle) else {
            return false;
        };
        let Some(child) = self.resolve(child_handle) else {
            return false;
        };
        let Some(child_node) = self.slots.get(child).and_then(|slot| slot.as_ref()) else {
            return false;
        };
        if child_node.parent != Some(parent) {
            return false;
        }
        let removed = if let Some(Some(parent_node)) = self.slots.get_mut(parent) {
            if let Some(position) = parent_node.children.iter().position(|&id| id == child) {
                parent_node.children.remove(position);
                true
            } else {
                false
            }
        } else {
            false
        };
        if !removed {
            return false;
        }
        if let Some(Some(child_node)) = self.slots.get_mut(child) {
            child_node.parent = None;
        }
        true
    }

    fn get_text(&self, element: ElementId) -> Option<String> {
        let id = self.resolve(element)?;
        let node = self.slots.get(id).and_then(|slot| slot.as_ref())?;
        if matches!(&node.data, HostNodeData::Element { .. }) {
            Some(self.text_content_of(id))
        } else {
            None
        }
    }

    fn set_text(&mut self, element: ElementId, text: &str) -> bool {
        let Some(id) = self.resolve(element) else {
            return false;
        };
        if text.len() > self.limits.max_text_len {
            return false;
        }
        let Some(old_children) = self
            .slots
            .get(id)
            .and_then(|slot| slot.as_ref())
            .and_then(|node| match &node.data {
                HostNodeData::Element { .. } => Some(node.children.clone()),
                HostNodeData::Text(_) => None,
            })
        else {
            return false;
        };
        let removed: usize = old_children
            .iter()
            .map(|&child| self.subtree_size(child))
            .sum();
        let added = usize::from(!text.is_empty());
        let remaining = self.live_nodes.saturating_sub(removed);
        if remaining.saturating_add(added) > self.limits.max_nodes {
            return false;
        }
        if let Some(Some(node)) = self.slots.get_mut(id) {
            node.children.clear();
        }
        for child in old_children {
            self.free_subtree(child);
        }
        if !text.is_empty() {
            let text_id = self.alloc_slot(HostNode {
                data: HostNodeData::Text(text.to_string()),
                parent: Some(id),
                children: Vec::new(),
                handle: None,
            });
            if let Some(Some(node)) = self.slots.get_mut(id) {
                node.children.push(text_id);
            }
        }
        true
    }

    fn get_attribute(&self, element: ElementId, name: &str) -> Option<String> {
        let id = self.resolve(element)?;
        let node = self.slots.get(id).and_then(|slot| slot.as_ref())?;
        let HostNodeData::Element { attrs, .. } = &node.data else {
            return None;
        };
        let name = name.to_ascii_lowercase();
        attrs
            .iter()
            .find(|attr| attr.name == name)
            .map(|attr| attr.value.clone())
    }

    fn set_attribute(&mut self, element: ElementId, name: &str, value: &str) -> bool {
        let Some(id) = self.resolve(element) else {
            return false;
        };
        let name = name.to_ascii_lowercase();
        if !valid_attribute_name(&name)
            || name.len() > self.limits.max_attr_len
            || value.len() > self.limits.max_attr_len
        {
            return false;
        }
        let Some(Some(node)) = self.slots.get_mut(id) else {
            return false;
        };
        let HostNodeData::Element { attrs, .. } = &mut node.data else {
            return false;
        };
        if let Some(slot) = attrs.iter_mut().find(|attr| attr.name == name) {
            slot.value = value.to_string();
            return true;
        }
        if attrs.len() >= MAX_ATTRS_PER_ELEMENT {
            return false;
        }
        attrs.push(Attribute {
            name,
            value: value.to_string(),
        });
        true
    }
}

#[cfg(test)]
mod tests;
