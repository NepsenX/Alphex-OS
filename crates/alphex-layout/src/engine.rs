//! Layout engine internals: box model math, block formatting and entry point.

use crate::inline::{self, InlineFlow};
use crate::{
    Dimension, Display, LayoutError, LayoutLimits, LayoutNode, PaintStyle, Style, TextAlign,
    MAX_COORD,
};

/// Which kind of box a [`LayoutBox`] represents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoxKind {
    /// A block-level element box.
    Block,
    /// An atomic inline-level element box.
    Inline,
    /// An anonymous block that groups consecutive inline-level children.
    AnonymousBlock,
    /// A single line box inside an inline formatting context.
    Line,
    /// A text run box inside a line box.
    Text,
}

/// A laid-out box with absolute coordinates.
///
/// `x`, `y`, `width` and `height` describe the border box. The `content_*`
/// fields describe the content box (border box inset by border and padding).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayoutBox {
    /// Kind of box.
    pub kind: BoxKind,
    /// Element tag for element boxes; `None` for anonymous, line and text boxes.
    pub tag: Option<String>,
    /// Text for text boxes and for line boxes (the concatenated text runs on
    /// the line, excluding atomic inline boxes); empty for element and
    /// anonymous boxes.
    pub text: String,
    /// Border-box left edge in viewport coordinates.
    pub x: i32,
    /// Border-box top edge in viewport coordinates.
    pub y: i32,
    /// Border-box width.
    pub width: i32,
    /// Border-box height.
    pub height: i32,
    /// Content-box left edge in viewport coordinates.
    pub content_x: i32,
    /// Content-box top edge in viewport coordinates.
    pub content_y: i32,
    /// Content-box width.
    pub content_width: i32,
    /// Content-box height.
    pub content_height: i32,
    /// Sanitized top border width in pixels (0 for non-element boxes).
    pub border_top: i32,
    /// Sanitized right border width in pixels.
    pub border_right: i32,
    /// Sanitized bottom border width in pixels.
    pub border_bottom: i32,
    /// Sanitized left border width in pixels.
    pub border_left: i32,
    /// Resolved paint properties for this box.
    pub paint: PaintStyle,
    /// Child boxes in document order.
    pub children: Vec<LayoutBox>,
}

impl LayoutBox {
    pub(crate) fn empty(kind: BoxKind, tag: Option<String>) -> Self {
        Self {
            kind,
            tag,
            text: String::new(),
            x: 0,
            y: 0,
            width: 0,
            height: 0,
            content_x: 0,
            content_y: 0,
            content_width: 0,
            content_height: 0,
            border_top: 0,
            border_right: 0,
            border_bottom: 0,
            border_left: 0,
            paint: PaintStyle::default(),
            children: Vec::new(),
        }
    }

    pub(crate) fn translate(&mut self, dx: i32, dy: i32) {
        self.x = add(self.x, dx);
        self.y = add(self.y, dy);
        self.content_x = add(self.content_x, dx);
        self.content_y = add(self.content_y, dy);
        for child in &mut self.children {
            child.translate(dx, dy);
        }
    }
}

/// Clamp a raw pixel value into `[0, MAX_COORD]`.
pub(crate) fn clamp_px(v: i32) -> i32 {
    v.clamp(0, MAX_COORD)
}

/// Saturating add clamped into `[0, MAX_COORD]`.
pub(crate) fn add(a: i32, b: i32) -> i32 {
    (a as i64 + b as i64).clamp(0, MAX_COORD as i64) as i32
}

/// Saturating subtract clamped into `[0, MAX_COORD]`.
pub(crate) fn sub(a: i32, b: i32) -> i32 {
    (a as i64 - b as i64).clamp(0, MAX_COORD as i64) as i32
}

/// Clamp two non-negative coordinates to the maximum.
pub(crate) fn max2(a: i32, b: i32) -> i32 {
    if a >= b { a } else { b }
}

fn clamp_u32(v: u32) -> i32 {
    if v > MAX_COORD as u32 {
        MAX_COORD
    } else {
        v as i32
    }
}

/// Sanitized margin, padding and border widths.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Edges {
    pub(crate) mt: i32,
    pub(crate) mr: i32,
    pub(crate) mb: i32,
    pub(crate) ml: i32,
    pub(crate) pt: i32,
    pub(crate) pr: i32,
    pub(crate) pb: i32,
    pub(crate) pl: i32,
    pub(crate) bt: i32,
    pub(crate) br: i32,
    pub(crate) bb: i32,
    pub(crate) bl: i32,
}

impl Edges {
    pub(crate) fn from_style(style: &Style) -> Self {
        Self {
            mt: clamp_px(style.margin_top),
            mr: clamp_px(style.margin_right),
            mb: clamp_px(style.margin_bottom),
            ml: clamp_px(style.margin_left),
            pt: clamp_px(style.padding_top),
            pr: clamp_px(style.padding_right),
            pb: clamp_px(style.padding_bottom),
            pl: clamp_px(style.padding_left),
            bt: clamp_px(style.border_top),
            br: clamp_px(style.border_right),
            bb: clamp_px(style.border_bottom),
            bl: clamp_px(style.border_left),
        }
    }

    pub(crate) fn horiz_inner(&self) -> i32 {
        add(add(self.bl, self.br), add(self.pl, self.pr))
    }

    pub(crate) fn vert_inner(&self) -> i32 {
        add(add(self.bt, self.bb), add(self.pt, self.pb))
    }
}

/// Resolve a dimension against an optional containing size.
///
/// Returns `None` for `Auto`, for non-finite percentages, and for
/// percentages against an indefinite (absent) containing size.
pub(crate) fn resolve_dim(dim: Dimension, available: Option<i32>) -> Option<i32> {
    match dim {
        Dimension::Auto => None,
        Dimension::Px(v) => Some(clamp_px(v)),
        Dimension::Percent(p) => {
            if !p.is_finite() {
                None
            } else if p <= 0.0 {
                Some(0)
            } else {
                let base = available? as f64;
                let raw = base * p as f64 / 100.0;
                if raw.is_nan() || raw <= 0.0 {
                    Some(0)
                } else if raw >= MAX_COORD as f64 {
                    Some(MAX_COORD)
                } else {
                    Some(raw.trunc() as i32)
                }
            }
        }
    }
}

/// Apply `max` first then `min` (so the minimum wins when `min > max`).
pub(crate) fn clamp_size(size: i32, min: Option<i32>, max: Option<i32>) -> i32 {
    let mut s = clamp_px(size);
    if let Some(m) = max {
        s = s.min(clamp_px(m));
    }
    if let Some(m) = min {
        s = s.max(clamp_px(m));
    }
    s
}

/// Mutable state for one layout pass.
pub(crate) struct Ctx<'a> {
    limits: &'a LayoutLimits,
    nodes: usize,
}

impl Ctx<'_> {
    /// Account for visiting one node at `depth` (root is depth 1).
    pub(crate) fn enter(&mut self, depth: usize) -> Result<(), LayoutError> {
        if depth > self.limits.max_depth {
            return Err(LayoutError::DepthLimit {
                limit: self.limits.max_depth,
            });
        }
        if self.nodes >= self.limits.max_nodes {
            return Err(LayoutError::NodeLimit {
                limit: self.limits.max_nodes,
            });
        }
        self.nodes += 1;
        Ok(())
    }
}

/// Lay out a tree into a box tree using the given viewport and resource limits.
///
/// See the crate-level documentation for the exact layout rules.
pub fn layout(root: &LayoutNode, limits: &LayoutLimits) -> Result<LayoutBox, LayoutError> {
    let mut ctx = Ctx { limits, nodes: 0 };
    let vw = clamp_u32(limits.viewport_width);
    let vh = clamp_u32(limits.viewport_height);
    match root {
        LayoutNode::Element {
            tag,
            style,
            children,
        } => {
            ctx.enter(1)?;
            if style.display == Display::None {
                return Ok(LayoutBox::empty(BoxKind::Block, Some(tag.clone())));
            }
            layout_block(
                &mut ctx,
                Some(tag.as_str()),
                style,
                children,
                0,
                vw,
                Some(vh),
                clamp_px(style.margin_top),
                1,
            )
        }
        LayoutNode::Text { style, .. } => {
            if style.display == Display::None {
                ctx.enter(1)?;
                return Ok(LayoutBox::empty(BoxKind::AnonymousBlock, None));
            }
            let nodes: [&LayoutNode; 1] = [root];
            let flow = inline::layout_inline_group(
                &mut ctx,
                &nodes,
                0,
                0,
                vw,
                TextAlign::Left,
                1,
            )?;
            Ok(flow
                .anon
                .unwrap_or_else(|| LayoutBox::empty(BoxKind::AnonymousBlock, None)))
        }
    }
}

/// Lay out a block-level box. The node itself has already been counted by
/// `ctx.enter` at `depth`.
///
/// `cb_x`/`cb_width`/`cb_height` describe the containing block content box;
/// `border_y` is the border-box top edge chosen by the caller.
#[allow(clippy::too_many_arguments)]
pub(crate) fn layout_block(
    ctx: &mut Ctx<'_>,
    tag: Option<&str>,
    style: &Style,
    children: &[LayoutNode],
    cb_x: i32,
    cb_width: i32,
    cb_height: Option<i32>,
    border_y: i32,
    depth: usize,
) -> Result<LayoutBox, LayoutError> {
    let e = Edges::from_style(style);
    let cb_width = clamp_px(cb_width);

    // Content width: explicit/percent or auto fill.
    let h_noncontent = add(add(e.ml, e.mr), e.horiz_inner());
    let raw_w = match resolve_dim(style.width, Some(cb_width)) {
        Some(w) => w,
        None => sub(cb_width, h_noncontent),
    };
    let content_w = clamp_size(raw_w, style.min_width, style.max_width);

    let explicit_h = resolve_dim(style.height, cb_height);
    let definite_h = explicit_h.map(|h| clamp_size(h, style.min_height, style.max_height));

    let border_x = add(cb_x, e.ml);
    let content_x = add(border_x, add(e.bl, e.pl));
    let content_y = add(border_y, add(e.bt, e.pt));

    let (child_boxes, flow_h) = layout_block_children(
        ctx,
        children,
        style,
        content_x,
        content_y,
        content_w,
        definite_h,
        depth,
    )?;

    let content_h = match definite_h {
        Some(h) => h,
        None => clamp_size(flow_h, style.min_height, style.max_height),
    };

    let border_w = add(content_w, e.horiz_inner());
    let border_h = add(content_h, e.vert_inner());

    Ok(LayoutBox {
        kind: BoxKind::Block,
        tag: tag.map(str::to_string),
        text: String::new(),
        x: border_x,
        y: border_y,
        width: border_w,
        height: border_h,
        content_x,
        content_y,
        content_width: content_w,
        content_height: content_h,
        border_top: e.bt,
        border_right: e.br,
        border_bottom: e.bb,
        border_left: e.bl,
        paint: PaintStyle::from_style(style),
        children: child_boxes,
    })
}

#[allow(clippy::too_many_arguments)]
fn layout_block_children(
    ctx: &mut Ctx<'_>,
    children: &[LayoutNode],
    style: &Style,
    content_x: i32,
    content_y: i32,
    content_w: i32,
    definite_h: Option<i32>,
    depth: usize,
) -> Result<(Vec<LayoutBox>, i32), LayoutError> {
    let mut boxes: Vec<LayoutBox> = Vec::new();
    let mut cursor: i32 = 0;
    let mut prev_mb: i32 = 0;
    let child_depth = depth.saturating_add(1);
    let mut i = 0;

    while i < children.len() {
        match &children[i] {
            LayoutNode::Element { style: s, .. } if s.display == Display::None => {
                ctx.enter(child_depth)?;
                i += 1;
            }
            LayoutNode::Text { style: s, .. } if s.display == Display::None => {
                ctx.enter(child_depth)?;
                i += 1;
            }
            LayoutNode::Element {
                tag,
                style: s,
                children: grand,
            } if s.display == Display::Block => {
                ctx.enter(child_depth)?;
                let ce = Edges::from_style(s);
                let gap = max2(prev_mb, ce.mt);
                cursor = add(cursor, gap);
                let border_y = add(content_y, cursor);
                let child = layout_block(
                    ctx,
                    Some(tag.as_str()),
                    s,
                    grand,
                    content_x,
                    content_w,
                    definite_h,
                    border_y,
                    child_depth,
                )?;
                cursor = add(cursor, child.height);
                prev_mb = ce.mb;
                boxes.push(child);
                i += 1;
            }
            _ => {
                // Gather a run of visible inline-level nodes; hidden nodes
                // inside the run are counted and skipped without breaking it.
                let mut group: Vec<&LayoutNode> = Vec::new();
                while i < children.len() {
                    match &children[i] {
                        LayoutNode::Element { style: s, .. } if s.display == Display::None => {
                            ctx.enter(child_depth)?;
                            i += 1;
                        }
                        LayoutNode::Text { style: s, .. } if s.display == Display::None => {
                            ctx.enter(child_depth)?;
                            i += 1;
                        }
                        LayoutNode::Element { style: s, .. } if s.display == Display::Block => break,
                        node => {
                            group.push(node);
                            i += 1;
                        }
                    }
                }
                let gap = prev_mb;
                let start_y = add(content_y, add(cursor, gap));
                let flow: InlineFlow = inline::layout_inline_group(
                    ctx,
                    &group,
                    content_x,
                    start_y,
                    content_w,
                    style.text_align,
                    child_depth,
                )?;
                if let Some(group_box) = flow.anon {
                    cursor = add(cursor, add(gap, group_box.height));
                    prev_mb = 0;
                    boxes.push(group_box);
                }
            }
        }
    }

    let flow_h = add(cursor, prev_mb);
    Ok((boxes, flow_h))
}
