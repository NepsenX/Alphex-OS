use crate::*;

fn lim(w: u32, h: u32) -> LayoutLimits {
    LayoutLimits {
        viewport_width: w,
        viewport_height: h,
        ..LayoutLimits::default()
    }
}

fn el(tag: &str, style: Style, children: Vec<LayoutNode>) -> LayoutNode {
    LayoutNode::Element {
        tag: tag.to_string(),
        style,
        children,
    }
}

fn txt(s: &str, style: Style) -> LayoutNode {
    LayoutNode::Text {
        text: s.to_string(),
        style,
    }
}

fn t(s: &str) -> LayoutNode {
    txt(s, Style::default())
}

fn pre_node(s: &str) -> LayoutNode {
    let mut st = Style::default();
    st.white_space = WhiteSpace::Pre;
    txt(s, st)
}

fn inline_el(tag: &str, mut style: Style, children: Vec<LayoutNode>) -> LayoutNode {
    style.display = Display::Inline;
    el(tag, style, children)
}

fn run(root: &LayoutNode, l: &LayoutLimits) -> LayoutBox {
    layout(root, l).expect("layout should succeed")
}

/// Horizontal extent covered by the boxes on a left-aligned line.
fn ink_width(line: &LayoutBox) -> i32 {
    match (line.children.first(), line.children.last()) {
        (Some(a), Some(b)) => b.x + b.width - a.x,
        _ => 0,
    }
}

#[test]
fn default_style_and_limits() {
    let s = Style::default();
    assert_eq!(s.display, Display::Block);
    assert_eq!(s.width, Dimension::Auto);
    assert_eq!(s.height, Dimension::Auto);
    assert_eq!(s.min_width, None);
    assert_eq!(s.max_width, None);
    assert_eq!(s.min_height, None);
    assert_eq!(s.max_height, None);
    assert_eq!(
        (
            s.margin_top,
            s.margin_right,
            s.margin_bottom,
            s.margin_left
        ),
        (0, 0, 0, 0)
    );
    assert_eq!(
        (
            s.padding_top,
            s.padding_right,
            s.padding_bottom,
            s.padding_left
        ),
        (0, 0, 0, 0)
    );
    assert_eq!(
        (s.border_top, s.border_right, s.border_bottom, s.border_left),
        (0, 0, 0, 0)
    );
    assert_eq!(s.font_size, 16);
    assert_eq!(s.line_height, 20);
    assert_eq!(s.text_align, TextAlign::Left);
    assert_eq!(s.white_space, WhiteSpace::Normal);
    assert_eq!(Style::new(), s);

    let built = Style::new().with_margin(3).with_padding(4).with_border(1);
    assert_eq!(
        (
            built.margin_top,
            built.margin_right,
            built.margin_bottom,
            built.margin_left
        ),
        (3, 3, 3, 3)
    );
    assert_eq!(
        (
            built.padding_top,
            built.padding_right,
            built.padding_bottom,
            built.padding_left
        ),
        (4, 4, 4, 4)
    );
    assert_eq!(
        (
            built.border_top,
            built.border_right,
            built.border_bottom,
            built.border_left
        ),
        (1, 1, 1, 1)
    );
    assert_eq!(built.font_size, 16);
    assert_eq!(built.line_height, 20);

    let d = LayoutLimits::default();
    assert_eq!((d.viewport_width, d.viewport_height), (800, 600));
    assert_eq!(d.max_nodes, 10_000);
    assert_eq!(d.max_depth, 256);
}

#[test]
fn content_box_math_padding_border_margin() {
    let mut st = Style::default();
    st.width = Dimension::Px(100);
    st.height = Dimension::Px(50);
    st.padding_top = 10;
    st.padding_right = 10;
    st.padding_bottom = 10;
    st.padding_left = 10;
    st.border_top = 2;
    st.border_right = 2;
    st.border_bottom = 2;
    st.border_left = 2;
    st.margin_top = 5;
    st.margin_right = 5;
    st.margin_bottom = 5;
    st.margin_left = 5;
    let root = run(&el("div", st, vec![]), &lim(800, 600));
    assert_eq!((root.x, root.y), (5, 5));
    assert_eq!((root.width, root.height), (124, 74));
    assert_eq!((root.content_x, root.content_y), (17, 17));
    assert_eq!((root.content_width, root.content_height), (100, 50));
    assert_eq!((root.x + root.width, root.content_x + root.content_width + 12), (129, 129));
}

#[test]
fn auto_width_fills_containing_width() {
    let mut st = Style::default();
    st.padding_left = 10;
    st.padding_right = 10;
    st.border_left = 2;
    st.border_right = 2;
    st.margin_left = 5;
    st.margin_right = 5;
    let root = run(&el("div", st, vec![]), &lim(800, 600));
    // 800 - margins 10 - borders 4 - padding 20 = 766 content width.
    assert_eq!(root.content_width, 766);
    assert_eq!(root.width, 790);
    assert_eq!(root.x, 5);
    assert_eq!(root.content_x, 17);
    assert_eq!(root.height, 0);
}

#[test]
fn explicit_px_width_and_height() {
    let mut st = Style::default();
    st.width = Dimension::Px(200);
    st.height = Dimension::Px(80);
    let root = run(&el("div", st, vec![]), &lim(500, 400));
    assert_eq!((root.x, root.y, root.width, root.height), (0, 0, 200, 80));
    assert_eq!(
        (root.content_width, root.content_height),
        (200, 80)
    );
}

#[test]
fn percentage_width_and_height() {
    let mut inner = Style::default();
    inner.width = Dimension::Percent(10.0);
    inner.height = Dimension::Percent(50.0);
    let mut st = Style::default();
    st.width = Dimension::Percent(50.0);
    st.height = Dimension::Percent(50.0);
    let root = run(
        &el("div", st, vec![el("div", inner, vec![])]),
        &lim(400, 300),
    );
    assert_eq!((root.width, root.height), (200, 150));
    let child = &root.children[0];
    assert_eq!(child.width, 20);
    assert_eq!(child.height, 75);
    assert_eq!(child.x, 0);
    assert_eq!(child.y, 0);
}

#[test]
fn percentage_height_against_auto_parent_is_auto() {
    let mut inner = Style::default();
    inner.height = Dimension::Percent(50.0);
    let mut grand = Style::default();
    grand.height = Dimension::Px(30);
    let root = run(
        &el("div", Style::default(), vec![el("div", inner, vec![el("div", grand, vec![])])]),
        &lim(400, 300),
    );
    assert_eq!(root.content_height, 30);
    let child = &root.children[0];
    assert_eq!(child.height, 30);
    assert_eq!(child.width, 400);
}

#[test]
fn min_max_width_clamping() {
    let mut st = Style::default();
    st.max_width = Some(300);
    let r1 = run(&el("div", st, vec![]), &lim(800, 600));
    assert_eq!(r1.content_width, 300);

    let mut st2 = Style::default();
    st2.width = Dimension::Px(50);
    st2.min_width = Some(100);
    let r2 = run(&el("div", st2, vec![]), &lim(800, 600));
    assert_eq!(r2.content_width, 100);

    let mut st3 = Style::default();
    st3.width = Dimension::Px(250);
    st3.min_width = Some(150);
    st3.max_width = Some(200);
    let r3 = run(&el("div", st3, vec![]), &lim(800, 600));
    assert_eq!(r3.content_width, 200);

    let mut st4 = Style::default();
    st4.width = Dimension::Px(50);
    st4.min_width = Some(150);
    st4.max_width = Some(100);
    let r4 = run(&el("div", st4, vec![]), &lim(800, 600));
    assert_eq!(r4.content_width, 150);

    let mut st5 = Style::default();
    st5.width = Dimension::Px(50);
    st5.max_width = Some(-10);
    let r5 = run(&el("div", st5, vec![]), &lim(800, 600));
    assert_eq!(r5.content_width, 0);
}

#[test]
fn min_max_height_clamping() {
    let mut a = Style::default();
    a.height = Dimension::Px(20);
    a.min_height = Some(40);
    assert_eq!(run(&el("div", a, vec![]), &lim(800, 600)).height, 40);

    let mut b = Style::default();
    b.min_height = Some(100);
    assert_eq!(run(&el("div", b, vec![]), &lim(800, 600)).height, 100);

    let mut c = Style::default();
    c.height = Dimension::Px(500);
    c.max_height = Some(300);
    assert_eq!(run(&el("div", c, vec![]), &lim(800, 600)).height, 300);

    let mut child = Style::default();
    child.height = Dimension::Px(80);
    let mut d = Style::default();
    d.max_height = Some(50);
    let rd = run(&el("div", d, vec![el("div", child, vec![])]), &lim(800, 600));
    assert_eq!(rd.content_height, 50);
    assert_eq!(rd.height, 50);
    assert_eq!(rd.children[0].height, 80);
}

#[test]
fn nested_blocks_position_and_width() {
    let mut child = Style::default();
    child.width = Dimension::Px(200);
    child.margin_left = 10;
    child.margin_right = 20;
    let mut root_style = Style::default();
    root_style.width = Dimension::Px(400);
    let root = run(
        &el(
            "div",
            root_style,
            vec![el("div", child, vec![el("div", Style::default(), vec![])])],
        ),
        &lim(800, 600),
    );
    let c = &root.children[0];
    assert_eq!((c.x, c.y, c.width), (10, 0, 200));
    let g = &c.children[0];
    assert_eq!((g.x, g.y, g.width), (10, 0, 200));
    assert_eq!(root.height, 0);
}

#[test]
fn sibling_vertical_margins_collapse() {
    let mut c1 = Style::default();
    c1.height = Dimension::Px(20);
    c1.margin_bottom = 10;
    let mut c2 = Style::default();
    c2.height = Dimension::Px(30);
    c2.margin_top = 25;
    c2.margin_bottom = 5;
    let mut c3 = Style::default();
    c3.height = Dimension::Px(40);
    c3.margin_top = 12;
    let mut root_style = Style::default();
    root_style.width = Dimension::Px(400);
    let root = run(
        &el(
            "div",
            root_style,
            vec![el("a", c1, vec![]), el("b", c2, vec![]), el("c", c3, vec![])],
        ),
        &lim(800, 600),
    );
    assert_eq!(root.children[0].y, 0);
    assert_eq!(root.children[1].y, 45);
    assert_eq!(root.children[2].y, 87);
    assert_eq!(root.height, 127);
    assert_eq!(root.content_height, 127);
}

#[test]
fn parent_child_margins_do_not_collapse() {
    let mut child = Style::default();
    child.height = Dimension::Px(20);
    child.margin_top = 10;
    child.margin_bottom = 15;
    let mut root_style = Style::default();
    root_style.width = Dimension::Px(400);
    let root = run(
        &el("div", root_style, vec![el("child", child, vec![])]),
        &lim(800, 600),
    );
    assert_eq!(root.children[0].y, 10);
    assert_eq!(root.height, 45);
}

#[test]
fn container_padding_and_collapsed_margins() {
    let mut c1 = Style::default();
    c1.height = Dimension::Px(10);
    c1.margin_bottom = 20;
    let mut c2 = Style::default();
    c2.height = Dimension::Px(10);
    c2.margin_top = 8;
    let mut root_style = Style::default();
    root_style.padding_top = 5;
    root_style.padding_bottom = 5;
    let root = run(
        &el(
            "div",
            root_style,
            vec![el("a", c1, vec![]), el("b", c2, vec![])],
        ),
        &lim(800, 600),
    );
    assert_eq!(root.children[0].y, 5);
    assert_eq!(root.children[1].y, 35);
    assert_eq!(root.content_height, 40);
    assert_eq!(root.height, 50);
}

#[test]
fn auto_height_empty_and_content_driven() {
    let root = run(&el("div", Style::default(), vec![]), &lim(800, 600));
    assert_eq!((root.height, root.content_height), (0, 0));

    let empty_child = run(
        &el("div", Style::default(), vec![el("div", Style::default(), vec![])]),
        &lim(800, 600),
    );
    assert_eq!(empty_child.height, 0);
    assert_eq!(empty_child.children.len(), 1);
    assert_eq!(empty_child.children[0].height, 0);
}

#[test]
fn display_none_excludes_subtree() {
    let mut hidden = Style::default();
    hidden.display = Display::None;
    hidden.height = Dimension::Px(999);
    hidden.margin_top = 50;
    let hidden_for_root = hidden.clone();
    let hidden_node = el(
        "div",
        hidden,
        vec![
            el("p", Style::default(), vec![t("hidden text")]),
            el("p", Style::default(), vec![el("span", Style::default(), vec![])]),
        ],
    );
    let mut visible = Style::default();
    visible.height = Dimension::Px(10);
    let root = run(
        &el(
            "div",
            Style::default(),
            vec![hidden_node, el("div", visible, vec![])],
        ),
        &lim(800, 600),
    );
    assert_eq!(root.children.len(), 1);
    assert_eq!(root.height, 10);
    assert_eq!(root.children[0].tag.as_deref(), Some("div"));

    let hidden_root = run(&el("div", hidden_for_root, vec![t("x")]), &lim(800, 600));
    assert_eq!(hidden_root.kind, BoxKind::Block);
    assert_eq!(hidden_root.tag.as_deref(), Some("div"));
    assert_eq!(
        (hidden_root.x, hidden_root.y, hidden_root.width, hidden_root.height),
        (0, 0, 0, 0)
    );
    assert!(hidden_root.children.is_empty());
}

#[test]
fn display_none_text_does_not_break_inline_group() {
    let mut hidden = Style::default();
    hidden.display = Display::None;
    let root = run(
        &el(
            "div",
            Style::default(),
            vec![t("a"), txt("zzz", hidden), t("b")],
        ),
        &lim(800, 600),
    );
    assert_eq!(root.children.len(), 1);
    let anon = &root.children[0];
    assert_eq!(anon.children.len(), 1);
    assert_eq!(anon.children[0].text, "ab");
}

#[test]
fn inline_flow_basic() {
    let mut root_style = Style::default();
    root_style.width = Dimension::Px(400);
    let root = run(
        &el("div", root_style, vec![t("Hi")]),
        &lim(800, 600),
    );
    assert_eq!(root.height, 20);
    assert_eq!(root.children.len(), 1);
    let anon = &root.children[0];
    assert_eq!(anon.kind, BoxKind::AnonymousBlock);
    assert_eq!(anon.tag, None);
    assert_eq!((anon.x, anon.y, anon.width, anon.height), (0, 0, 400, 20));
    let line = &anon.children[0];
    assert_eq!(line.kind, BoxKind::Line);
    assert_eq!(line.text, "Hi");
    assert_eq!((line.x, line.y, line.width, line.height), (0, 0, 400, 20));
    let tb = &line.children[0];
    assert_eq!(tb.kind, BoxKind::Text);
    assert_eq!(tb.text, "Hi");
    assert_eq!((tb.x, tb.y, tb.width, tb.height), (0, 0, 16, 20));
    assert_eq!((tb.content_width, tb.content_height), (16, 20));
}

#[test]
fn text_advance_formula() {
    let mut st = Style::default();
    st.font_size = 10;
    let r = run(&el("div", Style::default(), vec![txt("abcd", st)]), &lim(800, 600));
    assert_eq!(r.children[0].children[0].children[0].width, 20);

    let mut st2 = Style::default();
    st2.font_size = 1;
    let r2 = run(&el("div", Style::default(), vec![txt("abc", st2)]), &lim(800, 600));
    assert_eq!(r2.children[0].children[0].children[0].width, 3);

    let mut st3 = Style::default();
    st3.font_size = 17;
    let r3 = run(&el("div", Style::default(), vec![txt("ab", st3)]), &lim(800, 600));
    assert_eq!(r3.children[0].children[0].children[0].width, 16);

    let mut st4 = Style::default();
    st4.font_size = 0;
    let r4 = run(&el("div", Style::default(), vec![txt("aé", st4)]), &lim(800, 600));
    assert_eq!(r4.children[0].children[0].children[0].width, 2);
}

#[test]
fn text_wraps_at_spaces() {
    let mut root_style = Style::default();
    root_style.width = Dimension::Px(50);
    let root = run(&el("div", root_style.clone(), vec![t("hello world")]), &lim(800, 600));
    let anon = &root.children[0];
    assert_eq!(anon.height, 40);
    assert_eq!(anon.children.len(), 2);
    assert_eq!(anon.children[0].text, "hello");
    assert_eq!(ink_width(&anon.children[0]), 40);
    assert_eq!(anon.children[1].text, "world");
    assert_eq!(anon.children[1].y, 20);
    assert_eq!(ink_width(&anon.children[1]), 40);
    assert_eq!(anon.children[1].children[0].x, 0);

    let root2 = run(
        &el("div", root_style, vec![t("  aa   bb  cc ")]),
        &lim(800, 600),
    );
    let anon2 = &root2.children[0];
    assert_eq!(anon2.children.len(), 2);
    assert_eq!(anon2.children[0].text, "aa bb");
    assert_eq!(anon2.children[1].text, "cc");
}

#[test]
fn long_word_breaks_by_character() {
    let mut root_style = Style::default();
    root_style.width = Dimension::Px(50);
    let root = run(
        &el("div", root_style, vec![t("abcdefghij")]),
        &lim(800, 600),
    );
    let anon = &root.children[0];
    assert_eq!(anon.height, 40);
    assert_eq!(anon.children.len(), 2);
    assert_eq!(anon.children[0].text, "abcdef");
    assert_eq!(ink_width(&anon.children[0]), 48);
    assert_eq!(anon.children[1].text, "ghij");
    assert_eq!(ink_width(&anon.children[1]), 32);
}

#[test]
fn normal_whitespace_collapses_runs_and_newlines() {
    let root = run(
        &el("div", Style::default(), vec![t("  a \n\t b   c  ")]),
        &lim(800, 600),
    );
    let anon = &root.children[0];
    assert_eq!(anon.children.len(), 1);
    assert_eq!(anon.children[0].text, "a b c");
    let line = &anon.children[0];
    assert_eq!(line.children.len(), 5);
    assert_eq!(
        line.children.iter().map(|b| b.text.as_str()).collect::<Vec<_>>(),
        vec!["a", " ", "b", " ", "c"]
    );
    assert_eq!(ink_width(line), 40);
    assert_eq!(root.height, 20);
}

#[test]
fn whitespace_only_and_empty_text_produce_no_box() {
    let root = run(
        &el("div", Style::default(), vec![t("   \n\t "), t("")]),
        &lim(800, 600),
    );
    assert!(root.children.is_empty());
    assert_eq!(root.height, 0);

    let root2 = run(&el("div", Style::default(), vec![t("")]), &lim(800, 600));
    assert!(root2.children.is_empty());
}

#[test]
fn pre_preserves_spaces_and_newlines() {
    let root = run(
        &el("div", Style::default(), vec![pre_node("a  b\nc")]),
        &lim(800, 600),
    );
    let anon = &root.children[0];
    assert_eq!(anon.height, 40);
    assert_eq!(anon.children.len(), 2);
    assert_eq!(anon.children[0].text, "a  b");
    assert_eq!(ink_width(&anon.children[0]), 32);
    assert_eq!(anon.children[1].text, "c");
    assert_eq!(ink_width(&anon.children[1]), 8);
    assert_eq!(anon.children[1].y, 20);
}

#[test]
fn pre_trailing_and_consecutive_newlines() {
    let root = run(&el("div", Style::default(), vec![pre_node("x\n")]), &lim(800, 600));
    let anon = &root.children[0];
    assert_eq!(anon.children.len(), 2);
    assert_eq!(anon.children[0].text, "x");
    assert_eq!(anon.children[1].text, "");
    assert_eq!(anon.children[1].height, 20);
    assert_eq!(anon.height, 40);

    let root2 = run(&el("div", Style::default(), vec![pre_node("\n")]), &lim(800, 600));
    let anon2 = &root2.children[0];
    assert_eq!(anon2.children.len(), 2);
    assert_eq!(anon2.children[0].text, "");
    assert_eq!(anon2.children[1].text, "");
    assert_eq!(anon2.height, 40);

    let root3 = run(&el("div", Style::default(), vec![pre_node("")]), &lim(800, 600));
    assert!(root3.children.is_empty());
}

#[test]
fn pre_long_line_breaks_by_character() {
    let mut root_style = Style::default();
    root_style.width = Dimension::Px(50);
    let root = run(
        &el("div", root_style, vec![pre_node("abcdefgh")]),
        &lim(800, 600),
    );
    let anon = &root.children[0];
    assert_eq!(anon.children.len(), 2);
    assert_eq!(anon.children[0].text, "abcdef");
    assert_eq!(ink_width(&anon.children[0]), 48);
    assert_eq!(anon.children[1].text, "gh");
    assert_eq!(ink_width(&anon.children[1]), 16);
    assert_eq!(anon.height, 40);
}

#[test]
fn text_align_left_center_right() {
    let mut base = Style::default();
    base.width = Dimension::Px(100);
    let text = t("ab"); // 16px wide

    let make = |align: TextAlign| {
        let mut st = base.clone();
        st.text_align = align;
        let root = run(&el("div", st, vec![text.clone()]), &lim(800, 600));
        let line = &root.children[0].children[0];
        (line.children[0].x, line.children[0].y)
    };
    assert_eq!(make(TextAlign::Left), (0, 0));
    assert_eq!(make(TextAlign::Center), (42, 0));
    assert_eq!(make(TextAlign::Right), (84, 0));
}

#[test]
fn text_align_respects_padding_border_and_content_width() {
    let mut st = Style::default();
    st.width = Dimension::Px(160);
    st.padding_left = 10;
    st.padding_right = 20;
    st.border_left = 5;
    st.border_right = 5;
    st.text_align = TextAlign::Right;
    let root = run(&el("div", st, vec![t("ab")]), &lim(800, 600));
    // border box 160 + 30 + 10 = 200; content_x = 5 + 10 = 15.
    assert_eq!((root.x, root.width, root.content_x, root.content_width), (0, 200, 15, 160));
    let text_box = &root.children[0].children[0].children[0];
    assert_eq!(text_box.x, 159); // 15 + (160 - 16)
    assert_eq!(text_box.x + text_box.width, 175);
    assert_eq!(root.content_x + root.content_width, 175);
}

#[test]
fn inline_element_horizontal_spacing() {
    let mut span_style = Style::default();
    span_style.margin_left = 4;
    span_style.margin_right = 6;
    span_style.padding_left = 2;
    span_style.padding_right = 2;
    span_style.border_left = 1;
    span_style.border_right = 1;
    let span = inline_el("span", span_style, vec![t("b")]);
    let mut root_style = Style::default();
    root_style.width = Dimension::Px(400);
    let root = run(
        &el("div", root_style, vec![t("a"), span, t("c")]),
        &lim(800, 600),
    );
    assert_eq!(root.children.len(), 1);
    let anon = &root.children[0];
    assert_eq!(anon.children.len(), 1);
    let line = &anon.children[0];
    assert_eq!(line.text, "ac");
    assert_eq!(line.children.len(), 3);
    let a = &line.children[0];
    let s = &line.children[1];
    let c = &line.children[2];
    assert_eq!((a.kind, a.x, a.width), (BoxKind::Text, 0, 8));
    assert_eq!(s.kind, BoxKind::Inline);
    assert_eq!(s.tag.as_deref(), Some("span"));
    assert_eq!((s.x, s.y, s.width, s.height), (12, 0, 14, 20));
    assert_eq!((s.content_x, s.content_width), (15, 8));
    // Inner line box is shrunk to the inline element's content width.
    assert_eq!(s.children[0].width, 8);
    assert_eq!(s.children[0].children[0].text, "b");
    assert_eq!(s.children[0].children[0].x, 15);
    assert_eq!((c.x, c.width), (32, 8));
    // Content width of the line: 8 + (4+14+6) + 8 = 40.
    assert_eq!(line.children.last().unwrap().x + c.width, 40);
    assert_eq!(root.height, 20);
}

#[test]
fn inline_element_vertical_padding_border_and_ignored_margin() {
    let mut span_style = Style::default();
    span_style.padding_top = 3;
    span_style.padding_bottom = 4;
    span_style.border_top = 1;
    span_style.border_bottom = 2;
    span_style.margin_top = 10;
    span_style.margin_bottom = 10;
    let span = inline_el("span", span_style, vec![t("b")]);
    let root = run(
        &el("div", Style::default(), vec![span]),
        &lim(800, 600),
    );
    let line = &root.children[0].children[0];
    let s = &line.children[0];
    assert_eq!(s.kind, BoxKind::Inline);
    assert_eq!(s.height, 30); // 20 content + 7 padding + 3 border
    assert_eq!(s.content_y, 4); // border_top 1 + padding_top 3
    assert_eq!(s.y, 0); // vertical margin ignored
    assert_eq!(line.height, 30); // max(line_height 20, border box 30)
    assert_eq!(root.height, 30);
}

#[test]
fn inline_element_wraps_atomically() {
    let span = inline_el("span", Style::default(), vec![t("bbbb")]);
    let mut root_style = Style::default();
    root_style.width = Dimension::Px(50);
    let root = run(
        &el("div", root_style, vec![t("aaaa"), span]),
        &lim(800, 600),
    );
    let anon = &root.children[0];
    assert_eq!(anon.children.len(), 2);
    assert_eq!(anon.children[0].text, "aaaa");
    assert_eq!(ink_width(&anon.children[0]), 32);
    let line2 = &anon.children[1];
    assert_eq!(line2.y, 20);
    let s = &line2.children[0];
    assert_eq!(s.kind, BoxKind::Inline);
    assert_eq!((s.x, s.y, s.width), (0, 20, 32));
    assert_eq!(root.height, 40);
}

#[test]
fn nested_inline_elements_flow_inline() {
    let inner = inline_el("em", {
        let mut s = Style::default();
        s.margin_left = 4;
        s
    }, vec![t("!")]);
    let outer = inline_el("span", Style::default(), vec![t("hi"), inner]);
    let root = run(&el("div", Style::default(), vec![outer]), &lim(800, 600));
    let s = &root.children[0].children[0].children[0];
    assert_eq!(s.kind, BoxKind::Inline);
    assert_eq!(s.tag.as_deref(), Some("span"));
    // "hi" (16) + inner margin 4 + "!" (8) = 28
    assert_eq!(s.width, 28);
    let inner_line = &s.children[0];
    assert_eq!(inner_line.text, "hi");
    assert_eq!(inner_line.children.len(), 2);
    let em = &inner_line.children[1];
    assert_eq!(em.kind, BoxKind::Inline);
    assert_eq!((em.x, em.width), (20, 8));
    assert_eq!(root.height, 20);
}

#[test]
fn mixed_block_and_inline_children() {
    let mut block_style = Style::default();
    block_style.height = Dimension::Px(10);
    let mut root_style = Style::default();
    root_style.width = Dimension::Px(300);
    let root = run(
        &el(
            "div",
            root_style,
            vec![
                t("a"),
                el("div", block_style, vec![]),
                t("b"),
                t("c"),
            ],
        ),
        &lim(800, 600),
    );
    assert_eq!(root.content_height, 50);
    assert_eq!(root.children.len(), 3);
    assert_eq!(root.children[0].kind, BoxKind::AnonymousBlock);
    assert_eq!((root.children[0].y, root.children[0].height), (0, 20));
    assert_eq!(root.children[0].children[0].text, "a");
    assert_eq!(root.children[1].kind, BoxKind::Block);
    assert_eq!((root.children[1].y, root.children[1].height), (20, 10));
    assert_eq!(root.children[2].kind, BoxKind::AnonymousBlock);
    assert_eq!((root.children[2].y, root.children[2].height), (30, 20));
    assert_eq!(root.children[2].children[0].text, "bc");
    assert_eq!(ink_width(&root.children[2].children[0]), 16);
}

#[test]
fn empty_text_does_not_break_inline_group() {
    let root = run(
        &el("div", Style::default(), vec![t("a"), t(""), t("b")]),
        &lim(800, 600),
    );
    assert_eq!(root.children.len(), 1);
    let anon = &root.children[0];
    assert_eq!(anon.children.len(), 1);
    assert_eq!(anon.children[0].text, "ab");
}

#[test]
fn root_text_node_and_viewport_edge() {
    let root = run(&t("hi"), &lim(100, 50));
    assert_eq!(root.kind, BoxKind::AnonymousBlock);
    assert_eq!((root.x, root.y, root.width, root.height), (0, 0, 100, 20));
    assert_eq!(root.children[0].text, "hi");
    assert_eq!(root.children[0].width, 100);

    let empty = run(&t(""), &lim(100, 50));
    assert_eq!(empty.kind, BoxKind::AnonymousBlock);
    assert_eq!((empty.width, empty.height), (0, 0));
    assert!(empty.children.is_empty());
}

#[test]
fn empty_document_and_zero_viewport() {
    let root = run(&el("div", Style::default(), vec![]), &lim(800, 600));
    assert_eq!(root.kind, BoxKind::Block);
    assert_eq!((root.x, root.y, root.width, root.height), (0, 0, 800, 0));
    assert_eq!((root.content_width, root.content_height), (800, 0));

    let zero = run(&el("div", Style::default(), vec![t("a")]), &lim(0, 0));
    assert_eq!(zero.width, 0);
    assert_eq!(zero.children[0].width, 0);
}

#[test]
fn zero_width_lines_overflow_one_character_per_line() {
    let root = run(
        &el("div", Style::default(), vec![t("abc")]),
        &lim(0, 100),
    );
    let anon = &root.children[0];
    assert_eq!(anon.width, 0);
    assert_eq!(anon.height, 60);
    assert_eq!(anon.children.len(), 3);
    let texts: Vec<&str> = anon
        .children
        .iter()
        .map(|l| l.children[0].text.as_str())
        .collect();
    assert_eq!(texts, vec!["a", "b", "c"]);
    assert_eq!(anon.children[0].children[0].width, 8);
    assert_eq!(anon.children[1].y, 20);
    assert_eq!(anon.children[2].y, 40);
}

#[test]
fn negative_style_values_are_sanitized() {
    let mut st = Style::default();
    st.width = Dimension::Px(-50);
    st.height = Dimension::Px(-10);
    st.margin_top = -5;
    st.margin_right = -5;
    st.margin_bottom = -5;
    st.margin_left = -5;
    st.padding_top = -10;
    st.padding_right = -10;
    st.padding_bottom = -10;
    st.padding_left = -10;
    st.border_top = -3;
    st.border_right = -3;
    st.border_bottom = -3;
    st.border_left = -3;
    st.min_width = Some(-20);
    st.max_width = Some(-30);
    st.min_height = Some(-5);
    st.max_height = Some(-7);
    let mut text_style = Style::default();
    text_style.font_size = -10;
    text_style.line_height = -5;
    let mut child = Style::default();
    child.height = Dimension::Px(-5);
    let root = run(
        &el(
            "div",
            st,
            vec![txt("abc", text_style), el("div", child, vec![])],
        ),
        &lim(800, 600),
    );
    assert_eq!((root.x, root.y, root.width, root.height), (0, 0, 0, 0));
    assert_eq!(
        (root.content_x, root.content_y, root.content_width, root.content_height),
        (0, 0, 0, 0)
    );
    // Text advance clamps to 1px per char, line height clamps to 0.
    // Content width is 0, so each character lands on its own zero-height line.
    let anon = &root.children[0];
    assert_eq!(anon.height, 0);
    assert_eq!(anon.children.len(), 3);
    assert_eq!(anon.children[0].height, 0);
    assert_eq!(anon.children[0].text, "a");
    assert_eq!(anon.children[0].children[0].width, 1);
    assert_eq!(root.children[1].height, 0);
}

#[test]
fn huge_and_invalid_percentages_are_clamped() {
    let mut st = Style::default();
    st.width = Dimension::Percent(1e30);
    st.height = Dimension::Percent(f32::INFINITY);
    let root = run(&el("div", st, vec![]), &lim(800, 600));
    assert_eq!(root.width, MAX_COORD);
    assert_eq!(root.height, 0);

    let mut child_style = Style::default();
    child_style.width = Dimension::Percent(1e30);
    child_style.height = Dimension::Percent(f32::NAN);
    let mut root_style = Style::default();
    root_style.height = Dimension::Px(10);
    let root2 = run(
        &el("div", root_style, vec![el("div", child_style, vec![])]),
        &lim(800, 600),
    );
    let c = &root2.children[0];
    assert_eq!(c.width, MAX_COORD);
    assert_eq!(c.height, 0); // NaN percent -> auto, empty -> 0

    let mut neg = Style::default();
    neg.width = Dimension::Percent(-50.0);
    let r3 = run(&el("div", neg, vec![]), &lim(800, 600));
    assert_eq!(r3.width, 0);

    let mut zero = Style::default();
    zero.width = Dimension::Percent(0.0);
    let r4 = run(&el("div", zero, vec![]), &lim(800, 600));
    assert_eq!(r4.width, 0);
}

#[test]
fn depth_limit_enforced() {
    let chain = |levels: usize| {
        let mut node = el("div", Style::default(), vec![]);
        for _ in 1..levels {
            node = el("div", Style::default(), vec![node]);
        }
        node
    };
    let mut l = lim(800, 600);
    l.max_depth = 3;
    assert!(layout(&chain(3), &l).is_ok());
    assert_eq!(
        layout(&chain(4), &l),
        Err(LayoutError::DepthLimit { limit: 3 })
    );

    let mut l0 = lim(800, 600);
    l0.max_depth = 0;
    assert_eq!(
        layout(&el("div", Style::default(), vec![]), &l0),
        Err(LayoutError::DepthLimit { limit: 0 })
    );
}

#[test]
fn node_limit_enforced() {
    let tree = el(
        "div",
        Style::default(),
        vec![el("p", Style::default(), vec![]), t("hello")],
    );
    // 3 visited nodes: root, p, text.
    let mut l = lim(800, 600);
    l.max_nodes = 3;
    assert!(layout(&tree, &l).is_ok());
    l.max_nodes = 2;
    assert_eq!(layout(&tree, &l), Err(LayoutError::NodeLimit { limit: 2 }));
    l.max_nodes = 0;
    assert_eq!(layout(&tree, &l), Err(LayoutError::NodeLimit { limit: 0 }));

    // Hidden subtrees are not visited beyond the hidden node itself.
    let mut hidden_style = Style::default();
    hidden_style.display = Display::None;
    let mut hidden_children = Vec::new();
    for _ in 0..100 {
        hidden_children.push(el("div", Style::default(), vec![]));
    }
    let with_hidden = el(
        "div",
        Style::default(),
        vec![
            el("div", hidden_style, hidden_children),
            el("div", Style::default(), vec![]),
        ],
    );
    let mut l2 = lim(800, 600);
    l2.max_nodes = 3;
    assert!(layout(&with_hidden, &l2).is_ok());
    l2.max_nodes = 2;
    assert_eq!(
        layout(&with_hidden, &l2),
        Err(LayoutError::NodeLimit { limit: 2 })
    );
}

#[test]
fn layout_is_deterministic() {
    let mut root_style = Style::default();
    root_style.width = Dimension::Percent(60.0);
    root_style.padding_left = 7;
    root_style.padding_right = 3;
    root_style.border_top = 1;
    root_style.min_height = Some(80);
    root_style.text_align = TextAlign::Center;
    let mut p_style = Style::default();
    p_style.margin_top = 6;
    p_style.margin_bottom = 12;
    let span_style = {
        let mut s = Style::default();
        s.margin_left = 2;
        s.padding_right = 5;
        s
    };
    let tree = el(
        "div",
        root_style,
        vec![
            el(
                "p",
                p_style,
                vec![
                    t("The quick brown fox jumps over the lazy dog"),
                    inline_el("span", span_style, vec![t("inline")]),
                    pre_node(" pre\nformatted "),
                ],
            ),
            el("hr", Style::default(), vec![]),
        ],
    );
    let limits = lim(320, 240);
    let a = layout(&tree, &limits).unwrap();
    let b = layout(&tree, &limits).unwrap();
    assert_eq!(a, b);
    let c = layout(&tree, &limits).unwrap();
    assert_eq!(a, c);
}

#[test]
fn deep_tree_under_limit_is_safe() {
    let mut node = {
        let mut s = Style::default();
        s.height = Dimension::Px(10);
        el("leaf", s, vec![])
    };
    for _ in 0..119 {
        let mut s = Style::default();
        s.padding_top = 1;
        s.padding_bottom = 1;
        node = el("div", s, vec![node]);
    }
    let limits = LayoutLimits {
        viewport_width: 400,
        viewport_height: 300,
        max_nodes: 1000,
        max_depth: 200,
    };
    let root = layout(&node, &limits).unwrap();
    assert_eq!(root.width, 400);
    assert_eq!(root.height, 10 + 2 * 119);
    let mut depth = 1;
    let mut cur = &root;
    while let Some(child) = cur.children.first() {
        depth += 1;
        cur = child;
    }
    assert_eq!(depth, 120);
    assert_eq!(cur.tag.as_deref(), Some("leaf"));
    assert_eq!(cur.height, 10);
}

#[test]
fn inline_block_child_is_atomic() {
    let mut block_style = Style::default();
    block_style.height = Dimension::Px(12);
    block_style.margin_top = 2;
    block_style.margin_bottom = 3;
    let span = inline_el("span", Style::default(), vec![el("div", block_style, vec![])]);
    let root = run(&el("div", Style::default(), vec![span]), &lim(800, 600));
    let s = &root.children[0].children[0].children[0];
    assert_eq!(s.kind, BoxKind::Inline);
    let inner_line = &s.children[0];
    assert_eq!(inner_line.kind, BoxKind::Line);
    assert_eq!(inner_line.children[0].kind, BoxKind::Block);
    assert_eq!(inner_line.children[0].y, 2);
    // line contribution: max(line_height 20, 12 + 2 + 3)
    assert_eq!(root.children[0].children[0].height, 20);
    assert_eq!(root.height, 20);
}

#[test]
fn block_child_inside_inline_context_uses_full_available_width() {
    let mut block_style = Style::default();
    block_style.height = Dimension::Px(10);
    let span = inline_el("span", Style::default(), vec![el("div", block_style, vec![])]);
    let mut root_style = Style::default();
    root_style.width = Dimension::Px(300);
    let root = run(&el("div", root_style, vec![span]), &lim(800, 600));
    let s = &root.children[0].children[0].children[0];
    assert_eq!(s.width, 300);
    assert_eq!(s.children[0].width, 300);
}

#[test]
fn mixed_white_space_modes_on_one_line() {
    let combined = vec![t("a  "), pre_node(" b ")];
    let root = run(&el("div", Style::default(), combined), &lim(800, 600));
    let line = &root.children[0].children[0];
    // Normal trailing space is pending; pre space is preserved, so the
    // pending space is dropped before preserved whitespace.
    assert_eq!(line.text, "a b ");
    assert_eq!(ink_width(line), 32);
}

#[test]
fn very_long_text_and_many_children_do_not_panic() {
    let long = "word ".repeat(500);
    let mut children = vec![t(&long)];
    for _ in 0..300 {
        children.push(el("div", Style::default(), vec![t("x")]));
    }
    let mut root_style = Style::default();
    root_style.width = Dimension::Px(120);
    let limits = LayoutLimits {
        viewport_width: 320,
        viewport_height: 240,
        max_nodes: 2000,
        max_depth: 32,
    };
    let root = layout(&el("div", root_style, children), &limits).unwrap();
    for b in &root.children {
        assert!(b.x >= 0 && b.y >= 0);
        assert!(b.width <= MAX_COORD && b.height <= MAX_COORD);
        assert!(b.x + b.width <= MAX_COORD && b.y + b.height <= MAX_COORD);
    }
}

#[test]
fn percentages_truncate_toward_zero() {
    let mut st = Style::default();
    st.width = Dimension::Percent(33.3);
    let root = run(&el("div", st, vec![]), &lim(100, 100));
    // 100 * 33.3 / 100 = 33.3 -> 33
    assert_eq!(root.content_width, 33);
}

#[test]
fn root_margins_offset_box_and_auto_width() {
    let mut st = Style::default();
    st.margin_top = 7;
    st.margin_left = 9;
    st.margin_right = 11;
    let root = run(&el("div", st, vec![]), &lim(200, 100));
    assert_eq!((root.x, root.y), (9, 7));
    // 200 - (9 + 11) = 180
    assert_eq!(root.width, 180);
    assert_eq!(root.content_height, 0);
}

#[test]
fn empty_inline_element_still_produces_box() {
    let mut span_style = Style::default();
    span_style.padding_left = 3;
    span_style.padding_right = 2;
    span_style.border_left = 1;
    let span = inline_el("span", span_style, vec![]);
    let root = run(&el("div", Style::default(), vec![span]), &lim(800, 600));
    let line = &root.children[0].children[0];
    let s = &line.children[0];
    assert_eq!(s.kind, BoxKind::Inline);
    assert_eq!(s.width, 6);
    assert_eq!(s.height, 0);
    assert_eq!(line.height, 20); // max(line_height 20, height 0)
}

#[test]
fn line_height_zero_and_font_size_zero() {
    let mut st = Style::default();
    st.line_height = 0;
    st.font_size = 0;
    let root = run(&el("div", Style::default(), vec![txt("ab", st)]), &lim(800, 600));
    let anon = &root.children[0];
    assert_eq!(anon.height, 0);
    let line = &anon.children[0];
    assert_eq!(line.height, 0);
    assert_eq!(line.children[0].width, 2);
    assert_eq!(root.height, 0);
}
