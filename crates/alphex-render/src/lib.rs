//! # alphex-render
//!
//! Deterministic, dependency-free software renderer for the Blood Browser.
//!
//! The crate provides an RGBA8 color type with integer source-over alpha
//! blending, axis-aligned rectangles, a bounds-checked RGBA8 framebuffer with
//! P6 PPM export, a built-in 5x7 bitmap font for printable ASCII, and a
//! [`DisplayList`] command list with a clip stack.
//!
//! Safe Rust only: `#![forbid(unsafe_code)]`. All public drawing operations
//! clip to the framebuffer and use 64-bit intermediate coordinate arithmetic,
//! so hostile coordinates, huge rectangles, extreme scales and oversized
//! framebuffer requests cannot panic or trigger an unchecked allocation.
//!
//! ## Alpha model
//!
//! Framebuffers are treated as **opaque RGB**: every stored pixel has alpha
//! 255 (`fill`, `set_pixel` and normalized blend results all force alpha to
//! 255), and [`Framebuffer::to_ppm`] drops alpha entirely. Compositing a
//! source color over an opaque destination uses integer source-over per
//! channel when `0 < src.a < 255`:
//!
//! ```text
//! out = (src * src_a + dst * (255 - src_a) + 127) / 255
//! result.a = 255
//! ```
//!
//! `src.a == 255` writes the source RGB unchanged and `src.a == 0` leaves the
//! destination untouched. [`Color::blend_over`] exposes this exact rule and is
//! what rectangle fills and text drawing use.
//!
//! ## Font
//!
//! See [`font`] and [`GLYPHS`]: 95 printable ASCII glyphs (`0x20..=0x7E`),
//! Latin-1 Supplement letters and selected symbols (`0xA0..=0xFF`), and a
//! small set of common typographic Unicode code points. Each glyph is five
//! columns of seven bits, bit 0 = top row, bit 6 = bottom row. Unsupported
//! characters render as a hollow replacement box glyph. Glyph cells are 5x7
//! logical pixels with one logical pixel of horizontal spacing; `scale`
//! multiplies both glyph size and spacing by integer nearest-neighbor blocks.
//!
//! ## Example
//!
//! ```
//! use alphex_render::{Color, DisplayList, Framebuffer, Rect};
//!
//! let mut fb = Framebuffer::new(64, 32).unwrap();
//! let mut list = DisplayList::new();
//! list.fill_rect(Rect::new(0, 0, 64, 32), Color::BLACK);
//! list.draw_text(4, 4, "OK", Color::WHITE, 2);
//! list.render(&mut fb);
//! assert_eq!(fb.get_pixel(0, 0), Some(Color::BLACK));
//! ```

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod font;

pub use font::{
    FONT_FIRST, FONT_HEIGHT, FONT_LAST, FONT_SPACING, FONT_WIDTH, GLYPHS, REPLACEMENT_CHAR,
    char_width, draw_text, glyph_for, text_width,
};

use std::fmt;

/// Maximum width or height accepted by [`Framebuffer::new`].
pub const MAX_DIMENSION: u32 = 8192;
/// Maximum total pixel count accepted by [`Framebuffer::new`] (64 Mi pixels).
pub const MAX_PIXELS: u64 = 64 * 1024 * 1024;

/// An RGBA8 color.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Color {
    /// Red channel.
    pub r: u8,
    /// Green channel.
    pub g: u8,
    /// Blue channel.
    pub b: u8,
    /// Alpha channel (`0` transparent, `255` opaque).
    pub a: u8,
}

impl Color {
    /// Fully transparent black.
    pub const TRANSPARENT: Color = Color { r: 0, g: 0, b: 0, a: 0 };
    /// Opaque white.
    pub const WHITE: Color = Color { r: 255, g: 255, b: 255, a: 255 };
    /// Opaque black.
    pub const BLACK: Color = Color { r: 0, g: 0, b: 0, a: 255 };

    /// Creates an opaque color (`a = 255`) from RGB components.
    pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color { r, g, b, a: 255 }
    }

    /// Creates a color from RGBA components.
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color {
        Color { r, g, b, a }
    }

    /// Composites this source color over an opaque destination color.
    ///
    /// The destination is treated as opaque RGB and the returned color always
    /// has `a == 255`:
    ///
    /// - `self.a == 0`: returns the destination RGB unchanged.
    /// - `self.a == 255`: returns the source RGB.
    /// - otherwise: `out = (src * a + dst * (255 - a) + 127) / 255` per
    ///   channel.
    pub const fn blend_over(self, dst: Color) -> Color {
        if self.a == 0 {
            return Color { r: dst.r, g: dst.g, b: dst.b, a: 255 };
        }
        if self.a == 255 {
            return Color { r: self.r, g: self.g, b: self.b, a: 255 };
        }
        let a = self.a as u32;
        let inv = 255 - a;
        Color {
            r: blend_channel(self.r, dst.r, a, inv),
            g: blend_channel(self.g, dst.g, a, inv),
            b: blend_channel(self.b, dst.b, a, inv),
            a: 255,
        }
    }
}

/// Integer channel blend: `(src * a + dst * inv + 127) / 255`.
const fn blend_channel(src: u8, dst: u8, a: u32, inv: u32) -> u8 {
    ((src as u32 * a + dst as u32 * inv + 127) / 255) as u8
}

/// An axis-aligned rectangle in pixel coordinates.
///
/// The origin is the top-left corner; `x` grows right and `y` grows down.
/// A rectangle is empty when `width <= 0` or `height <= 0`. All helpers use
/// 64-bit intermediate arithmetic so extreme coordinates do not overflow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rect {
    /// Left edge.
    pub x: i32,
    /// Top edge.
    pub y: i32,
    /// Width in pixels; non-positive means empty.
    pub width: i32,
    /// Height in pixels; non-positive means empty.
    pub height: i32,
}

impl Rect {
    /// Creates a rectangle from position and size.
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Rect {
        Rect { x, y, width, height }
    }

    /// Returns `true` when the rectangle has no area (`width <= 0` or
    /// `height <= 0`).
    pub const fn is_empty(&self) -> bool {
        self.width <= 0 || self.height <= 0
    }

    /// Right edge (`x + width`), saturating at [`i32::MAX`].
    pub const fn right(&self) -> i32 {
        self.x.saturating_add(self.width)
    }

    /// Bottom edge (`y + height`), saturating at [`i32::MAX`].
    pub const fn bottom(&self) -> i32 {
        self.y.saturating_add(self.height)
    }

    /// Returns `true` when `(px, py)` lies inside the rectangle.
    ///
    /// Empty rectangles contain no points.
    pub const fn contains(&self, px: i32, py: i32) -> bool {
        if self.is_empty() {
            return false;
        }
        let x = px as i64;
        let y = py as i64;
        x >= self.x as i64
            && x < self.x as i64 + self.width as i64
            && y >= self.y as i64
            && y < self.y as i64 + self.height as i64
    }

    /// Returns the intersection of two rectangles, or `None` if empty.
    ///
    /// Empty inputs, disjoint rectangles, and touching edges produce `None`.
    pub fn intersection(&self, other: &Rect) -> Option<Rect> {
        if self.is_empty() || other.is_empty() {
            return None;
        }
        let left = (self.x as i64).max(other.x as i64);
        let top = (self.y as i64).max(other.y as i64);
        let right = (self.x as i64 + self.width as i64)
            .min(other.x as i64 + other.width as i64);
        let bottom = (self.y as i64 + self.height as i64)
            .min(other.y as i64 + other.height as i64);
        if right <= left || bottom <= top {
            None
        } else {
            Some(Rect {
                x: left as i32,
                y: top as i32,
                width: (right - left) as i32,
                height: (bottom - top) as i32,
            })
        }
    }
}

/// Error returned by [`Framebuffer::new`] when dimensions are rejected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FramebufferError {
    /// Width or height was zero.
    ZeroDimension,
    /// Width or height exceeded [`MAX_DIMENSION`].
    DimensionTooLarge,
    /// Width times height exceeded [`MAX_PIXELS`].
    PixelLimitExceeded,
    /// The host allocator could not reserve the pixel buffer.
    AllocationFailed,
}

impl fmt::Display for FramebufferError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let msg = match self {
            FramebufferError::ZeroDimension => "framebuffer dimensions must be non-zero",
            FramebufferError::DimensionTooLarge => "framebuffer dimension exceeds maximum",
            FramebufferError::PixelLimitExceeded => "framebuffer pixel count exceeds maximum",
            FramebufferError::AllocationFailed => "framebuffer allocation failed",
        };
        f.write_str(msg)
    }
}

impl std::error::Error for FramebufferError {}

/// An RGBA8 pixel buffer of `width * height` pixels.
///
/// Pixels are stored row-major starting at the top-left. Every pixel is kept
/// opaque (`a == 255`); alpha is only meaningful on source colors passed to
/// blending operations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Framebuffer {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Row-major pixel data (`width * height` entries).
    pub pixels: Vec<Color>,
}

impl Framebuffer {
    /// Creates a black framebuffer with the given dimensions.
    ///
    /// Dimensions must be non-zero, each at most [`MAX_DIMENSION`], and their
    /// product at most [`MAX_PIXELS`]. Invalid or hostile values return an
    /// error without allocating. Valid sizes are reserved fallibly so an
    /// allocation failure returns [`FramebufferError::AllocationFailed`].
    pub fn new(width: u32, height: u32) -> Result<Framebuffer, FramebufferError> {
        if width == 0 || height == 0 {
            return Err(FramebufferError::ZeroDimension);
        }
        if width > MAX_DIMENSION || height > MAX_DIMENSION {
            // Checked before multiplication so oversized values are rejected
            // deterministically even if the pixel cap is ever raised.
            return Err(FramebufferError::DimensionTooLarge);
        }
        let count = width as u64 * height as u64;
        if count > MAX_PIXELS {
            return Err(FramebufferError::PixelLimitExceeded);
        }
        let count = count as usize;
        let mut pixels: Vec<Color> = Vec::new();
        pixels
            .try_reserve_exact(count)
            .map_err(|_| FramebufferError::AllocationFailed)?;
        pixels.resize(count, Color::BLACK);
        Ok(Framebuffer { width, height, pixels })
    }

    /// Returns the width in pixels.
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Returns the height in pixels.
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Returns the pixel slice in row-major order.
    pub fn pixels(&self) -> &[Color] {
        &self.pixels
    }

    /// Fills the entire framebuffer with the RGB of `color`, alpha forced to
    /// 255. This is a clear operation, not a blend.
    pub fn fill(&mut self, color: Color) {
        let opaque = Color::rgb(color.r, color.g, color.b);
        self.pixels.fill(opaque);
    }

    /// Returns the pixel at `(x, y)`, or `None` if out of bounds.
    pub fn get_pixel(&self, x: i32, y: i32) -> Option<Color> {
        if x < 0 || y < 0 {
            return None;
        }
        let (x, y) = (x as u64, y as u64);
        if x >= self.width as u64 || y >= self.height as u64 {
            return None;
        }
        let index = (y as usize) * (self.width as usize) + (x as usize);
        self.pixels.get(index).copied()
    }

    /// Writes the opaque RGB of `color` to `(x, y)` (alpha forced to 255).
    ///
    /// Out-of-bounds coordinates are ignored. To composite with alpha, use
    /// [`Framebuffer::fill_rect`] or [`Framebuffer::blend_pixel`].
    pub fn set_pixel(&mut self, x: i32, y: i32, color: Color) {
        if x < 0 || y < 0 {
            return;
        }
        let (xu, yu) = (x as u64, y as u64);
        if xu >= self.width as u64 || yu >= self.height as u64 {
            return;
        }
        let index = (yu as usize) * (self.width as usize) + (xu as usize);
        if let Some(slot) = self.pixels.get_mut(index) {
            *slot = Color::rgb(color.r, color.g, color.b);
        }
    }

    /// Blends `color` source-over the pixel at `(x, y)` in 64-bit
    /// coordinates, ignoring out-of-bounds writes.
    pub(crate) fn blend_pixel(&mut self, x: i64, y: i64, color: Color) {
        if x < 0 || y < 0 || x >= self.width as i64 || y >= self.height as i64 {
            return;
        }
        if color.a == 0 {
            return;
        }
        let index = (y as usize) * (self.width as usize) + (x as usize);
        if let Some(slot) = self.pixels.get_mut(index) {
            *slot = color.blend_over(*slot);
        }
    }

    /// Fills `rect` with `color`, clipped to the framebuffer.
    ///
    /// Filling uses source-over alpha blending per [`Color::blend_over`].
    /// Fully transparent colors and empty rectangles are no-ops. Negative
    /// coordinates and rectangles extending beyond any edge are clipped
    /// without panicking; intermediate arithmetic is 64-bit.
    pub fn fill_rect(&mut self, rect: Rect, color: Color) {
        if color.a == 0 || rect.is_empty() {
            return;
        }
        let clip = (0i64, 0i64, self.width as i64, self.height as i64);
        fill_rect_clipped(self, rect, color, clip);
    }

    /// Exports the framebuffer as a binary P6 PPM (RGB, no alpha).
    ///
    /// Header: `P6\n{width} {height}\n255\n` followed by `width * height * 3`
    /// bytes in row-major RGB order. Total length is header length plus
    /// `width * height * 3`.
    pub fn to_ppm(&self) -> Vec<u8> {
        let header = format!("P6\n{} {}\n255\n", self.width, self.height);
        let pixel_bytes = self.pixels.len().saturating_mul(3);
        let mut out = Vec::with_capacity(header.len() + pixel_bytes);
        out.extend_from_slice(header.as_bytes());
        for pixel in &self.pixels {
            out.push(pixel.r);
            out.push(pixel.g);
            out.push(pixel.b);
        }
        out
    }
}

/// Fills the intersection of `rect` and `clip` with `color`, clipped again to
/// framebuffer bounds as a defensive measure.
fn fill_rect_clipped(
    fb: &mut Framebuffer,
    rect: Rect,
    color: Color,
    clip: (i64, i64, i64, i64),
) {
    if color.a == 0 || rect.is_empty() {
        return;
    }
    let rx0 = rect.x as i64;
    let ry0 = rect.y as i64;
    if rx0 >= fb.width as i64 || ry0 >= fb.height as i64 {
        return;
    }
    let x0 = rx0.max(clip.0).max(0);
    let y0 = ry0.max(clip.1).max(0);
    let x1 = (rx0 + rect.width as i64).min(clip.2).min(fb.width as i64);
    let y1 = (ry0 + rect.height as i64).min(clip.3).min(fb.height as i64);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    fill_span_i64(fb, x0, y0, x1, y1, color);
}

/// Fills an already intersection-computed region `[x0, x1) x [y0, y1)`.
///
/// Callers must clamp to framebuffer bounds. Coordinates are 64-bit.
fn fill_span_i64(fb: &mut Framebuffer, x0: i64, y0: i64, x1: i64, y1: i64, color: Color) {
    if color.a == 0 || x0 >= x1 || y0 >= y1 {
        return;
    }
    let stride = fb.width as usize;
    let opaque = Color::rgb(color.r, color.g, color.b);
    let x_start = x0 as usize;
    let x_end = x1 as usize;
    for y in y0 as usize..y1 as usize {
        let row_start = y * stride;
        for slot in &mut fb.pixels[row_start + x_start..row_start + x_end] {
            *slot = if color.a == 255 {
                opaque
            } else {
                color.blend_over(*slot)
            };
        }
    }
}

/// Fills the intersection of an internal `[x0, x1) x [y0, y1)` region with the
/// clip and framebuffer bounds using source-over blending. Region coordinates
/// are 64-bit so callers can pass unclamped rectangle edges.
fn fill_region_clipped(
    fb: &mut Framebuffer,
    x0: i64,
    y0: i64,
    x1: i64,
    y1: i64,
    color: Color,
    clip: (i64, i64, i64, i64),
) {
    let cx0 = x0.max(clip.0).max(0);
    let cy0 = y0.max(clip.1).max(0);
    let cx1 = x1.min(clip.2).min(fb.width as i64);
    let cy1 = y1.min(clip.3).min(fb.height as i64);
    fill_span_i64(fb, cx0, cy0, cx1, cy1, color);
}

/// One drawing command in a [`DisplayList`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Fill a rectangle with alpha-blended color.
    FillRect {
        /// Rectangle to fill.
        rect: Rect,
        /// Fill color.
        color: Color,
    },
    /// Stroke a rectangle border drawn entirely inside `rect`'s bounds.
    ///
    /// The border thickness is `width` pixels, clamped to the smaller of
    /// `rect.width` and `rect.height`. `width <= 0` draws nothing.
    StrokeRect {
        /// Outer rectangle bounds.
        rect: Rect,
        /// Border color.
        color: Color,
        /// Border thickness in pixels.
        width: i32,
    },
    /// Draw single-line text with the built-in 5x7 font.
    DrawText {
        /// Left edge of the first glyph cell.
        x: i32,
        /// Top edge of the glyph cells.
        y: i32,
        /// Text to draw.
        text: String,
        /// Text color (alpha blends source-over).
        color: Color,
        /// Integer nearest-neighbor scale; 0 draws nothing.
        scale: u32,
    },
    /// Intersect the current clip rectangle with `rect` and push the result.
    PushClip {
        /// Rectangle to intersect with the current clip.
        rect: Rect,
    },
    /// Restore the clip rectangle saved by the most recent unmatched
    /// [`Command::PushClip`]. Ignored when only the framebuffer-bounds clip
    /// remains.
    PopClip,
}

/// A sequence of drawing commands executed in order against a framebuffer.
///
/// [`DisplayList::render`] starts with a clip equal to the framebuffer bounds.
/// Each [`Command::PushClip`] pushes the intersection of the previous clip and
/// the command rectangle; an empty intersection pushes an empty clip that
/// draws nothing. [`Command::PopClip`] restores the previous clip, and pops
/// beyond the root clip are ignored. Commands render in order, so later
/// commands overwrite or blend over earlier output.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DisplayList {
    commands: Vec<Command>,
}

impl DisplayList {
    /// Creates an empty display list.
    pub const fn new() -> DisplayList {
        DisplayList { commands: Vec::new() }
    }

    /// Appends a command.
    pub fn push(&mut self, command: Command) {
        self.commands.push(command);
    }

    /// Appends a [`Command::FillRect`] and returns `&mut self` for chaining.
    pub fn fill_rect(&mut self, rect: Rect, color: Color) -> &mut Self {
        self.push(Command::FillRect { rect, color });
        self
    }

    /// Appends a [`Command::StrokeRect`] and returns `&mut self` for chaining.
    pub fn stroke_rect(&mut self, rect: Rect, color: Color, width: i32) -> &mut Self {
        self.push(Command::StrokeRect { rect, color, width });
        self
    }

    /// Appends a [`Command::DrawText`] and returns `&mut self` for chaining.
    pub fn draw_text(
        &mut self,
        x: i32,
        y: i32,
        text: &str,
        color: Color,
        scale: u32,
    ) -> &mut Self {
        self.push(Command::DrawText {
            x,
            y,
            text: text.to_string(),
            color,
            scale,
        });
        self
    }

    /// Appends a [`Command::PushClip`] and returns `&mut self` for chaining.
    pub fn push_clip(&mut self, rect: Rect) -> &mut Self {
        self.push(Command::PushClip { rect });
        self
    }

    /// Appends a [`Command::PopClip`] and returns `&mut self` for chaining.
    pub fn pop_clip(&mut self) -> &mut Self {
        self.push(Command::PopClip);
        self
    }

    /// Returns the recorded commands in order.
    pub fn commands(&self) -> &[Command] {
        &self.commands
    }

    /// Returns the number of recorded commands.
    pub fn len(&self) -> usize {
        self.commands.len()
    }

    /// Returns `true` when no commands are recorded.
    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
    }

    /// Removes all commands, keeping the allocation.
    pub fn clear(&mut self) {
        self.commands.clear();
    }

    /// Executes all commands in order against `fb` with a clip stack.
    ///
    /// Unmatched [`Command::PopClip`] commands are ignored. Rendering never
    /// panics for any coordinates, dimensions, text or scale.
    pub fn render(&self, fb: &mut Framebuffer) {
        let (fw, fh) = (fb.width as i64, fb.height as i64);
        let root_clip = if fw > 0 && fh > 0 {
            Some((0i64, 0i64, fw, fh))
        } else {
            None
        };
        let mut stack: Vec<Option<(i64, i64, i64, i64)>> = Vec::with_capacity(8);
        stack.push(root_clip);

        for command in &self.commands {
            match command {
                Command::FillRect { rect, color } => {
                    let clip = stack.last().copied().flatten();
                    if let Some(clip) = clip {
                        fill_rect_clipped(fb, *rect, *color, clip);
                    }
                }
                Command::StrokeRect { rect, color, width } => {
                    let clip = stack.last().copied().flatten();
                    if let Some(clip) = clip {
                        if *width > 0 && !rect.is_empty() {
                            let rx0 = rect.x as i64;
                            let ry0 = rect.y as i64;
                            let rx1 = rx0 + rect.width as i64;
                            let ry1 = ry0 + rect.height as i64;
                            let t = (*width as i64).min(rx1 - rx0).min(ry1 - ry0);
                            // Top and bottom span the full width; left and
                            // right occupy only the middle band. The bands are
                            // disjoint so semi-transparent borders blend each
                            // border pixel exactly once.
                            let top_end = ry0 + t;
                            let bottom_start = (ry1 - t).max(top_end);
                            fill_region_clipped(fb, rx0, ry0, rx1, top_end, *color, clip);
                            fill_region_clipped(fb, rx0, bottom_start, rx1, ry1, *color, clip);
                            if top_end < ry1 - t {
                                fill_region_clipped(fb, rx0, top_end, rx0 + t, ry1 - t, *color, clip);
                                fill_region_clipped(fb, rx1 - t, top_end, rx1, ry1 - t, *color, clip);
                            }
                        }
                    }
                }
                Command::DrawText { x, y, text, color, scale } => {
                    if let Some(clip) = stack.last().copied().flatten() {
                        font::draw_text_clipped(fb, *x, *y, text, *color, *scale, clip);
                    }
                }
                Command::PushClip { rect } => {
                    let current = stack.last().copied().flatten();
                    let next = match current {
                        Some(cur) => {
                            let cur_rect = Rect::new(
                                cur.0 as i32,
                                cur.1 as i32,
                                (cur.2 - cur.0) as i32,
                                (cur.3 - cur.1) as i32,
                            );
                            cur_rect.intersection(rect).map(|r| {
                                (
                                    r.x as i64,
                                    r.y as i64,
                                    r.x as i64 + r.width as i64,
                                    r.y as i64 + r.height as i64,
                                )
                            })
                        }
                        None => None,
                    };
                    stack.push(next);
                }
                Command::PopClip => {
                    if stack.len() > 1 {
                        stack.pop();
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
