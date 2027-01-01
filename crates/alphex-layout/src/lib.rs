//! # alphex-layout
//!
//! Deterministic, dependency-free box-model layout engine for Blood Browser.
//! It consumes a resolved [`LayoutNode`] tree (no CSS parsing happens here)
//! and produces a [`LayoutBox`] tree with absolute coordinates in a viewport
//! whose origin is the top-left corner.
//!
//! ## Model
//!
//! * [`Style`] is already resolved: dimensions are [`Dimension`] values and
//!   all spacing values are integer pixels. Negative spacing and negative
//!   sizes are sanitized to `0`; every coordinate and size is clamped to
//!   [`MAX_COORD`].
//! * Sizing is **content-box**: an explicit `width`/`height` sets the content
//!   size, while padding and border are added around it and margin is added
//!   outside. `Auto` block width fills the containing block content width
//!   minus horizontal margin, border and padding (never negative).
//!   `Percent` resolves against the containing block content width/height;
//!   a percentage height against an indefinite (auto) containing height
//!   behaves as `Auto`, and non-finite percentages behave as `Auto`.
//!   `min-width`/`max-width`/`min-height`/`max-height` clamp the content
//!   size, with the minimum winning when `min > max`. Percentages truncate
//!   toward zero after resolution.
//! * `display: none` produces no box and its entire subtree is skipped.
//!   A `display: none` root yields a zero-sized placeholder box with no
//!   children. The root element is always laid out as a block-level box.
//!   The root's containing block is the viewport (`viewport_width` by
//!   `viewport_height`); root margins offset the root box within the
//!   viewport, and the root height is content-driven, not stretched to the
//!   viewport.
//! * Block formatting: in-flow block children stack vertically. Adjacent
//!   sibling vertical margins collapse to `max(margin_bottom_prev,
//!   margin_top_next)`. Parent and child margins do **not** collapse: a
//!   parent's content height includes its first child's top margin and its
//!   last child's bottom margin. An auto-height block's content height is
//!   the sum of its block children, margins and in-flow line groups; an
//!   empty block has auto height `0`.
//! * Inline formatting: text nodes and `display: inline` elements form an
//!   inline formatting context. Consecutive inline-level children of a
//!   block are grouped into an anonymous block containing line boxes; block
//!   children stack normally between those groups.
//! * Text measurement: every non-whitespace character (Unicode scalar
//!   value) advances `max(1, font_size / 2)` pixels using integer division;
//!   spaces advance the same amount. Text is measured and broken with the
//!   exact same rule.
//! * `white-space: normal` collapses runs of ASCII whitespace (`' '`,
//!   `'\t'`, `'\n'`, `'\r'`, `'\x0c'`) across runs within an inline
//!   formatting context into a single space and trims line edges.
//!   `white-space: pre` preserves spaces and treats each `'\n'` as a hard
//!   line break (a trailing `'\n'` yields a final empty line; other control
//!   characters are treated as ordinary characters). Long unbreakable words
//!   break by character when wider than the available line width.
//!   An empty text node produces no box and no line.
//! * Line height comes from `style.line_height`; a line mixing runs uses
//!   the maximum line height among its runs. Lines are aligned within the
//!   containing content width according to the owning block's
//!   `text_align` (`left`, `center` floors the half-offset, `right`);
//!   negative alignment offsets clamp to `0`.
//! * Inline elements are atomic inline boxes: their own inline children are
//!   laid out with an available width equal to the outer available width
//!   minus their horizontal margin, border and padding. Their horizontal
//!   margin, border and padding contribute to the space they occupy on a
//!   line; vertical margin is ignored for line advance and their border-box
//!   height (content plus vertical padding and border) contributes to line
//!   height together with their `line_height`. Explicit width/height and
//!   min/max on an inline element are ignored. A block-level element inside
//!   an inline element is laid out as an atomic block box within that inline
//!   context.
//! * Resource limits: every visited node (including text nodes and hidden
//!   elements, but not the descendants of a hidden element) counts toward
//!   `max_nodes`; the root is at depth 1 and a node deeper than
//!   `max_depth` fails with [`LayoutError::DepthLimit`]. Exceeding a limit
//!   returns [`LayoutError::NodeLimit`] / [`LayoutError::DepthLimit`]
//!   respectively. Layout is purely functional: equal inputs always
//!   produce equal outputs.
//! * No panics: all arithmetic is saturating and clamped, so huge
//!   percentages, deeply nested or oversized styles cannot overflow.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod engine;
mod inline;
#[cfg(test)]
mod tests;

pub use engine::{BoxKind, LayoutBox, layout};

/// Upper bound (in pixels) for any coordinate or box dimension produced or
/// consumed by the engine. Larger values saturate to this bound.
pub const MAX_COORD: i32 = 1_000_000;

/// CSS `display` value supported by the layout engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Display {
    /// Block-level box; participates in block formatting.
    #[default]
    Block,
    /// Inline-level box; participates in inline formatting.
    Inline,
    /// No box is generated and the subtree is excluded from layout.
    None,
}

/// Resolved length value.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Dimension {
    /// Content-driven size (block width fills the containing block).
    #[default]
    Auto,
    /// Fixed size in pixels.
    Px(i32),
    /// Percentage of the containing block content size.
    Percent(f32),
}

/// Horizontal text alignment within a line box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextAlign {
    /// Lines start at the left content edge.
    #[default]
    Left,
    /// Lines are centered; odd remainders floor to the left.
    Center,
    /// Lines end at the right content edge.
    Right,
}

/// Whitespace handling mode for text runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WhiteSpace {
    /// Collapse ASCII whitespace runs to single spaces and trim line edges.
    #[default]
    Normal,
    /// Preserve spaces and hard line breaks (`'\n'`).
    Pre,
}

/// Resolved style for a [`LayoutNode`].
///
/// All spacing values are border-box-relative pixels. Negative values are
/// sanitized to zero during layout.
#[derive(Debug, Clone, PartialEq)]
pub struct Style {
    /// Display mode.
    pub display: Display,
    /// Content width.
    pub width: Dimension,
    /// Content height.
    pub height: Dimension,
    /// Minimum content width in pixels.
    pub min_width: Option<i32>,
    /// Maximum content width in pixels.
    pub max_width: Option<i32>,
    /// Minimum content height in pixels.
    pub min_height: Option<i32>,
    /// Maximum content height in pixels.
    pub max_height: Option<i32>,
    /// Top margin in pixels.
    pub margin_top: i32,
    /// Right margin in pixels.
    pub margin_right: i32,
    /// Bottom margin in pixels.
    pub margin_bottom: i32,
    /// Left margin in pixels.
    pub margin_left: i32,
    /// Top padding in pixels.
    pub padding_top: i32,
    /// Right padding in pixels.
    pub padding_right: i32,
    /// Bottom padding in pixels.
    pub padding_bottom: i32,
    /// Left padding in pixels.
    pub padding_left: i32,
    /// Top border width in pixels.
    pub border_top: i32,
    /// Right border width in pixels.
    pub border_right: i32,
    /// Bottom border width in pixels.
    pub border_bottom: i32,
    /// Left border width in pixels.
    pub border_left: i32,
    /// Font size in pixels used for text advance.
    pub font_size: i32,
    /// Line box height in pixels.
    pub line_height: i32,
    /// Horizontal alignment of line boxes.
    pub text_align: TextAlign,
    /// Whitespace handling mode.
    pub white_space: WhiteSpace,
    /// Resolved text color as RGBA8 (`[0, 0, 0, 255]` by default).
    pub color: [u8; 4],
    /// Resolved background color as RGBA8 (transparent by default).
    pub background_color: [u8; 4],
    /// Resolved border color as RGBA8 (opaque black by default).
    pub border_color: [u8; 4],
}

/// Resolved paint properties copied into a [`LayoutBox`] for the renderer.
///
/// Text color, background color, border color and font size travel with the
/// box tree so a display-list builder does not need to re-resolve CSS.
/// Text and line boxes carry the default paint style; renderers inherit the
/// paint of the nearest element ancestor for text drawing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaintStyle {
    /// Text color as RGBA8.
    pub color: [u8; 4],
    /// Background fill color as RGBA8 (alpha 0 means transparent).
    pub background_color: [u8; 4],
    /// Border color as RGBA8.
    pub border_color: [u8; 4],
    /// Font size in pixels.
    pub font_size: i32,
}

impl Default for PaintStyle {
    fn default() -> Self {
        Self {
            color: [0, 0, 0, 255],
            background_color: [0, 0, 0, 0],
            border_color: [0, 0, 0, 255],
            font_size: 16,
        }
    }
}

impl PaintStyle {
    /// Builds a paint style from the resolved fields of a [`Style`].
    #[must_use]
    pub const fn from_style(style: &Style) -> Self {
        Self {
            color: style.color,
            background_color: style.background_color,
            border_color: style.border_color,
            font_size: style.font_size,
        }
    }
}

impl Default for Style {
    fn default() -> Self {
        Self {
            display: Display::Block,
            width: Dimension::Auto,
            height: Dimension::Auto,
            min_width: None,
            max_width: None,
            min_height: None,
            max_height: None,
            margin_top: 0,
            margin_right: 0,
            margin_bottom: 0,
            margin_left: 0,
            padding_top: 0,
            padding_right: 0,
            padding_bottom: 0,
            padding_left: 0,
            border_top: 0,
            border_right: 0,
            border_bottom: 0,
            border_left: 0,
            font_size: 16,
            line_height: 20,
            text_align: TextAlign::Left,
            white_space: WhiteSpace::Normal,
            color: [0, 0, 0, 255],
            background_color: [0, 0, 0, 0],
            border_color: [0, 0, 0, 255],
        }
    }
}

impl Style {
    /// Returns the default style (block, auto dimensions, zero spacing,
    /// `font_size` 16, `line_height` 20, left aligned, normal whitespace).
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets every margin side to `value`.
    pub fn with_margin(mut self, value: i32) -> Self {
        self.margin_top = value;
        self.margin_right = value;
        self.margin_bottom = value;
        self.margin_left = value;
        self
    }

    /// Sets every padding side to `value`.
    pub fn with_padding(mut self, value: i32) -> Self {
        self.padding_top = value;
        self.padding_right = value;
        self.padding_bottom = value;
        self.padding_left = value;
        self
    }

    /// Sets every border side to `value`.
    pub fn with_border(mut self, value: i32) -> Self {
        self.border_top = value;
        self.border_right = value;
        self.border_bottom = value;
        self.border_left = value;
        self
    }
}

/// Input node for layout.
#[derive(Debug, Clone, PartialEq)]
pub enum LayoutNode {
    /// An element with a tag, style and child nodes.
    Element {
        /// Element tag name (for example `"div"`).
        tag: String,
        /// Resolved style.
        style: Style,
        /// Child nodes in document order.
        children: Vec<LayoutNode>,
    },
    /// A text node with its resolved style.
    Text {
        /// Text content.
        text: String,
        /// Resolved style.
        style: Style,
    },
}

/// Resource limits and viewport for a layout pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayoutLimits {
    /// Viewport width in pixels.
    pub viewport_width: u32,
    /// Viewport height in pixels.
    pub viewport_height: u32,
    /// Maximum number of visited input nodes.
    pub max_nodes: usize,
    /// Maximum nesting depth (root is depth 1).
    pub max_depth: usize,
}

impl Default for LayoutLimits {
    fn default() -> Self {
        Self {
            viewport_width: 800,
            viewport_height: 600,
            max_nodes: 10_000,
            max_depth: 256,
        }
    }
}

/// Error returned by [`layout`] when a resource limit is exceeded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutError {
    /// The node tree is deeper than `max_depth`.
    DepthLimit {
        /// The configured limit that was exceeded.
        limit: usize,
    },
    /// More nodes were visited than `max_nodes`.
    NodeLimit {
        /// The configured limit that was exceeded.
        limit: usize,
    },
}

impl core::fmt::Display for LayoutError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::DepthLimit { limit } => {
                write!(f, "layout depth limit exceeded (max_depth = {limit})")
            }
            Self::NodeLimit { limit } => {
                write!(f, "layout node limit exceeded (max_nodes = {limit})")
            }
        }
    }
}

impl std::error::Error for LayoutError {}
