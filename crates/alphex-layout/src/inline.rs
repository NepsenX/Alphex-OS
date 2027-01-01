//! Inline formatting: text measurement, line breaking and line boxes.

use crate::engine::{
    add, clamp_px, layout_block, max2, sub, BoxKind, Ctx, Edges, LayoutBox,
};
use crate::{Display, LayoutError, LayoutNode, PaintStyle, Style, TextAlign, WhiteSpace, MAX_COORD};

/// Result of laying out an inline formatting context.
pub(crate) struct InlineFlow {
    /// Anonymous block box wrapping the lines, or `None` when no line was
    /// produced (empty or whitespace-only collapsed content).
    pub(crate) anon: Option<LayoutBox>,
}

struct SpaceInfo {
    adv: i32,
    line_height: i32,
}

enum Atom {
    Word {
        text: String,
        adv: i32,
        line_height: i32,
    },
    Space {
        adv: i32,
        line_height: i32,
        preserve: bool,
    },
    Break {
        line_height: i32,
    },
    Atomic {
        layout: LayoutBox,
        outer_w: i32,
        offset_x: i32,
        offset_y: i32,
        line_height: i32,
    },
}

enum RawItem {
    Text {
        text: String,
        width: i32,
        line_height: i32,
        normal_space: bool,
    },
    Atomic {
        layout: LayoutBox,
        outer_w: i32,
        offset_x: i32,
        offset_y: i32,
        line_height: i32,
    },
}

struct RawLine {
    items: Vec<RawItem>,
    height: i32,
    text: String,
}

struct AtomBuilder {
    atoms: Vec<Atom>,
    pending: Option<SpaceInfo>,
}

impl AtomBuilder {
    fn new() -> Self {
        Self {
            atoms: Vec::new(),
            pending: None,
        }
    }

    fn take_pending(&mut self) -> Option<Atom> {
        self.pending.take().map(|p| Atom::Space {
            adv: p.adv,
            line_height: p.line_height,
            preserve: false,
        })
    }

    fn push_word(&mut self, text: String, adv: i32, line_height: i32) {
        if let Some(space) = self.take_pending() {
            self.atoms.push(space);
        }
        self.atoms.push(Atom::Word {
            text,
            adv,
            line_height,
        });
    }

    fn push_pre_word(&mut self, text: String, adv: i32, line_height: i32) {
        if let Some(space) = self.take_pending() {
            self.atoms.push(space);
        }
        self.atoms.push(Atom::Word {
            text,
            adv,
            line_height,
        });
    }

    fn push_pre_space(&mut self, adv: i32, line_height: i32) {
        // A pending collapsed space before preformatted whitespace is
        // dropped: the preserved whitespace already separates content.
        self.pending = None;
        self.atoms.push(Atom::Space {
            adv,
            line_height,
            preserve: true,
        });
    }

    fn push_break(&mut self, line_height: i32) {
        self.pending = None;
        self.atoms.push(Atom::Break { line_height });
    }

    fn push_atomic(
        &mut self,
        layout: LayoutBox,
        outer_w: i32,
        offset_x: i32,
        offset_y: i32,
        line_height: i32,
    ) {
        if let Some(space) = self.take_pending() {
            self.atoms.push(space);
        }
        self.atoms.push(Atom::Atomic {
            layout,
            outer_w,
            offset_x,
            offset_y,
            line_height,
        });
    }
}

fn is_ascii_ws(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c')
}

fn char_advance(font_size: i32) -> i32 {
    max2(1, clamp_px(font_size) / 2)
}

fn char_width(text: &str, adv: i32) -> i32 {
    let n = text.chars().count() as i64;
    let w = n.saturating_mul(adv.max(1) as i64);
    w.clamp(0, MAX_COORD as i64) as i32
}

fn add_text(builder: &mut AtomBuilder, style: &Style, text: &str) {
    let adv = char_advance(style.font_size);
    let lh = clamp_px(style.line_height);
    match style.white_space {
        WhiteSpace::Normal => {
            let mut word = String::new();
            for ch in text.chars() {
                if is_ascii_ws(ch) {
                    if !word.is_empty() {
                        let w = std::mem::take(&mut word);
                        builder.push_word(w, adv, lh);
                    }
                    builder.pending = Some(SpaceInfo {
                        adv,
                        line_height: lh,
                    });
                } else {
                    word.push(ch);
                }
            }
            if !word.is_empty() {
                builder.push_word(word, adv, lh);
            }
        }
        WhiteSpace::Pre => {
            let mut word = String::new();
            for ch in text.chars() {
                match ch {
                    '\n' => {
                        if !word.is_empty() {
                            let w = std::mem::take(&mut word);
                            builder.push_pre_word(w, adv, lh);
                        }
                        builder.push_break(lh);
                    }
                    ' ' => {
                        if !word.is_empty() {
                            let w = std::mem::take(&mut word);
                            builder.push_pre_word(w, adv, lh);
                        }
                        builder.push_pre_space(adv, lh);
                    }
                    _ => word.push(ch),
                }
            }
            if !word.is_empty() {
                builder.push_pre_word(word, adv, lh);
            }
        }
    }
}

/// Lay out an atomic inline element into a border box whose border-box origin
/// is `(0, 0)` (margin excluded; the caller positions it).
fn layout_inline_element(
    ctx: &mut Ctx<'_>,
    tag: &str,
    style: &Style,
    children: &[LayoutNode],
    avail_w: i32,
    depth: usize,
) -> Result<LayoutBox, LayoutError> {
    let e = Edges::from_style(style);
    let inner_horiz = e.horiz_inner();
    let outer_horiz = add(add(e.ml, e.mr), inner_horiz);
    let inner_avail = sub(avail_w, outer_horiz);
    let child_depth = depth.saturating_add(1);
    let refs: Vec<&LayoutNode> = children.iter().collect();
    let mut builder = AtomBuilder::new();
    build_atoms(ctx, &refs, inner_avail, child_depth, &mut builder)?;
    let raw = build_lines(&builder.atoms, inner_avail);
    let content_w = raw.iter().map(line_content_width).fold(0, max2);
    let content_x = add(e.bl, e.pl);
    let content_y = add(e.bt, e.pt);
    let (lines, content_h) = if raw.is_empty() {
        (Vec::new(), 0)
    } else {
        materialize_lines(&raw, content_x, content_y, content_w, style.text_align)
    };
    let border_w = add(content_w, inner_horiz);
    let border_h = add(content_h, e.vert_inner());
    Ok(LayoutBox {
        kind: BoxKind::Inline,
        tag: Some(tag.to_string()),
        text: String::new(),
        x: 0,
        y: 0,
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
        children: lines,
    })
}

fn build_atoms(
    ctx: &mut Ctx<'_>,
    nodes: &[&LayoutNode],
    avail_w: i32,
    depth: usize,
    builder: &mut AtomBuilder,
) -> Result<(), LayoutError> {
    for node in nodes {
        match node {
            LayoutNode::Text { text, style } => {
                ctx.enter(depth)?;
                if style.display == Display::None || text.is_empty() {
                    continue;
                }
                add_text(builder, style, text);
            }
            LayoutNode::Element {
                tag,
                style,
                children,
            } => {
                ctx.enter(depth)?;
                match style.display {
                    Display::None => continue,
                    Display::Inline => {
                        let layout =
                            layout_inline_element(ctx, tag, style, children, avail_w, depth)?;
                        let e = Edges::from_style(style);
                        let outer_w = add(add(e.ml, layout.width), e.mr);
                        let lh = max2(clamp_px(style.line_height), layout.height);
                        builder.push_atomic(layout, outer_w, e.ml, 0, lh);
                    }
                    Display::Block => {
                        let e = Edges::from_style(style);
                        // Block box nested in inline content: laid out as an
                        // atomic block box with its margins included in size.
                        let layout = layout_block(
                            ctx,
                            Some(tag.as_str()),
                            style,
                            children,
                            0,
                            avail_w,
                            None,
                            e.mt,
                            depth,
                        )?;
                        // `layout_block` already places the border box at
                        // `margin_left` / `margin_top`.
                        let outer_w = add(add(e.ml, layout.width), e.mr);
                        let lh = max2(
                            clamp_px(style.line_height),
                            add(add(layout.height, e.mt), e.mb),
                        );
                        builder.push_atomic(layout, outer_w, 0, 0, lh);
                    }
                }
            }
        }
    }
    Ok(())
}

fn item_width(item: &RawItem) -> i32 {
    match item {
        RawItem::Text { width, .. } => *width,
        RawItem::Atomic { outer_w, .. } => *outer_w,
    }
}

fn line_content_width(line: &RawLine) -> i32 {
    line.items.iter().fold(0, |acc, item| add(acc, item_width(item)))
}

fn flush_line(
    cur: &mut Vec<RawItem>,
    used: &mut i32,
    force_height: Option<i32>,
    lines: &mut Vec<RawLine>,
) {
    while matches!(
        cur.last(),
        Some(RawItem::Text {
            normal_space: true,
            ..
        })
    ) {
        cur.pop();
    }
    *used = 0;
    if cur.is_empty() {
        if let Some(height) = force_height {
            lines.push(RawLine {
                items: Vec::new(),
                height,
                text: String::new(),
            });
        }
        return;
    }
    let mut height = 0;
    let mut text = String::new();
    for item in cur.iter() {
        match item {
            RawItem::Text {
                text: t,
                line_height,
                ..
            } => {
                height = max2(height, *line_height);
                text.push_str(t);
            }
            RawItem::Atomic { line_height, .. } => {
                height = max2(height, *line_height);
            }
        }
    }
    let items = std::mem::take(cur);
    lines.push(RawLine {
        items,
        height,
        text,
    });
}

fn push_item(cur: &mut Vec<RawItem>, used: &mut i32, item: RawItem) {
    *used = add(*used, item_width(&item));
    cur.push(item);
}

fn build_lines(atoms: &[Atom], avail_w: i32) -> Vec<RawLine> {
    let avail = clamp_px(avail_w);
    let mut lines: Vec<RawLine> = Vec::new();
    let mut cur: Vec<RawItem> = Vec::new();
    let mut used: i32 = 0;
    let mut after_break: Option<i32> = None;

    for atom in atoms {
        match atom {
            Atom::Space {
                adv,
                line_height,
                preserve,
            } => {
                let width = max2(1, clamp_px(*adv));
                let lh = clamp_px(*line_height);
                if *preserve {
                    after_break = None;
                    push_item(
                        &mut cur,
                        &mut used,
                        RawItem::Text {
                            text: " ".to_string(),
                            width,
                            line_height: lh,
                            normal_space: false,
                        },
                    );
                } else if !cur.is_empty() {
                    push_item(
                        &mut cur,
                        &mut used,
                        RawItem::Text {
                            text: " ".to_string(),
                            width,
                            line_height: lh,
                            normal_space: true,
                        },
                    );
                }
            }
            Atom::Break { line_height } => {
                let lh = clamp_px(*line_height);
                flush_line(&mut cur, &mut used, Some(lh), &mut lines);
                after_break = Some(lh);
            }
            Atom::Word {
                text,
                adv,
                line_height,
            } => {
                after_break = None;
                let adv = max2(1, clamp_px(*adv));
                let lh = clamp_px(*line_height);
                let word_w = char_width(text, adv);
                if !cur.is_empty() && add(used, word_w) > avail {
                    flush_line(&mut cur, &mut used, None, &mut lines);
                }
                let mut rem: &str = text.as_str();
                while !rem.is_empty() {
                    let rem_w = char_width(rem, adv);
                    if add(used, rem_w) <= avail {
                        push_item(
                            &mut cur,
                            &mut used,
                            RawItem::Text {
                                text: rem.to_string(),
                                width: rem_w,
                                line_height: lh,
                                normal_space: false,
                            },
                        );
                        break;
                    }
                    let cap = sub(avail, used);
                    let count = rem.chars().count();
                    let mut n = if cap < adv { 0 } else { (cap / adv) as usize };
                    if n > count {
                        n = count;
                    }
                    if n == 0 {
                        if !cur.is_empty() {
                            flush_line(&mut cur, &mut used, None, &mut lines);
                            continue;
                        }
                        n = 1;
                    }
                    let split = rem
                        .char_indices()
                        .nth(n)
                        .map(|(idx, _)| idx)
                        .unwrap_or(rem.len());
                    let (head, tail) = rem.split_at(split);
                    let head_w = char_width(head, adv);
                    push_item(
                        &mut cur,
                        &mut used,
                        RawItem::Text {
                            text: head.to_string(),
                            width: head_w,
                            line_height: lh,
                            normal_space: false,
                        },
                    );
                    rem = tail;
                    if !rem.is_empty() {
                        flush_line(&mut cur, &mut used, None, &mut lines);
                    }
                }
            }
            Atom::Atomic {
                layout,
                outer_w,
                offset_x,
                offset_y,
                line_height,
            } => {
                after_break = None;
                let ow = clamp_px(*outer_w);
                if !cur.is_empty() && add(used, ow) > avail {
                    flush_line(&mut cur, &mut used, None, &mut lines);
                }
                push_item(
                    &mut cur,
                    &mut used,
                    RawItem::Atomic {
                        layout: layout.clone(),
                        outer_w: ow,
                        offset_x: *offset_x,
                        offset_y: *offset_y,
                        line_height: clamp_px(*line_height),
                    },
                );
            }
        }
    }

    if !cur.is_empty() {
        flush_line(&mut cur, &mut used, None, &mut lines);
    } else if let Some(height) = after_break {
        lines.push(RawLine {
            items: Vec::new(),
            height,
            text: String::new(),
        });
    }
    lines
}

fn materialize_lines(
    raw: &[RawLine],
    origin_x: i32,
    origin_y: i32,
    line_box_width: i32,
    align: TextAlign,
) -> (Vec<LayoutBox>, i32) {
    let mut out = Vec::with_capacity(raw.len());
    let mut y: i32 = 0;
    for line in raw {
        let content_w = line_content_width(line);
        let free = sub(line_box_width, content_w);
        let offset = match align {
            TextAlign::Left => 0,
            TextAlign::Center => free / 2,
            TextAlign::Right => free,
        };
        let mut ix: i32 = 0;
        let mut children = Vec::with_capacity(line.items.len());
        for item in &line.items {
            match item {
                RawItem::Text { text, width, .. } => {
                    let bx = add(origin_x, add(offset, ix));
                    let by = add(origin_y, y);
                    let w = clamp_px(*width);
                    let h = line.height;
                    children.push(LayoutBox {
                        kind: BoxKind::Text,
                        tag: None,
                        text: text.clone(),
                        x: bx,
                        y: by,
                        width: w,
                        height: h,
                        content_x: bx,
                        content_y: by,
                        content_width: w,
                        content_height: h,
                        border_top: 0,
                        border_right: 0,
                        border_bottom: 0,
                        border_left: 0,
                        paint: PaintStyle::default(),
                        children: Vec::new(),
                    });
                    ix = add(ix, w);
                }
                RawItem::Atomic {
                    layout,
                    outer_w,
                    offset_x,
                    offset_y,
                    ..
                } => {
                    let mut b = layout.clone();
                    b.translate(
                        add(add(origin_x, add(offset, ix)), *offset_x),
                        add(add(origin_y, y), *offset_y),
                    );
                    children.push(b);
                    ix = add(ix, *outer_w);
                }
            }
        }
        let line_box = LayoutBox {
            kind: BoxKind::Line,
            tag: None,
            text: line.text.clone(),
            x: origin_x,
            y: add(origin_y, y),
            width: clamp_px(line_box_width),
            height: line.height,
            content_x: origin_x,
            content_y: add(origin_y, y),
            content_width: clamp_px(line_box_width),
            content_height: line.height,
            border_top: 0,
            border_right: 0,
            border_bottom: 0,
            border_left: 0,
            paint: PaintStyle::default(),
            children,
        };
        out.push(line_box);
        y = add(y, line.height);
    }
    (out, y)
}

/// Lay out one inline formatting context (a run of inline-level children of
/// a block, or the inline children of a root text node).
pub(crate) fn layout_inline_group(
    ctx: &mut Ctx<'_>,
    nodes: &[&LayoutNode],
    origin_x: i32,
    origin_y: i32,
    avail_w: i32,
    align: TextAlign,
    depth: usize,
) -> Result<InlineFlow, LayoutError> {
    let avail = clamp_px(avail_w);
    let mut builder = AtomBuilder::new();
    build_atoms(ctx, nodes, avail, depth, &mut builder)?;
    let raw = build_lines(&builder.atoms, avail);
    if raw.is_empty() {
        return Ok(InlineFlow { anon: None });
    }
    let (lines, total_h) = materialize_lines(&raw, origin_x, origin_y, avail, align);
    let anon = LayoutBox {
        kind: BoxKind::AnonymousBlock,
        tag: None,
        text: String::new(),
        x: origin_x,
        y: origin_y,
        width: avail,
        height: total_h,
        content_x: origin_x,
        content_y: origin_y,
        content_width: avail,
        content_height: total_h,
        border_top: 0,
        border_right: 0,
        border_bottom: 0,
        border_left: 0,
        paint: PaintStyle::default(),
        children: lines,
    };
    Ok(InlineFlow { anon: Some(anon) })
}
