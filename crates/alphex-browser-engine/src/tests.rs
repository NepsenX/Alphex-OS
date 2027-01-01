use super::*;
use alphex_layout::BoxKind;
use alphex_render::{Color, Command, Rect};

fn limits() -> EngineLimits {
    EngineLimits::default()
}

fn render(html: &str, css: &str) -> RenderedPage {
    render_page(html, css, &limits()).expect("render should succeed")
}

fn render_vp(html: &str, css: &str, width: u32, height: u32) -> RenderedPage {
    let l = EngineLimits {
        layout: LayoutLimits {
            viewport_width: width,
            viewport_height: height,
            ..LayoutLimits::default()
        },
        ..EngineLimits::default()
    };
    render_page(html, css, &l).expect("render should succeed")
}

fn collect_text_boxes(root: &LayoutBox) -> Vec<&LayoutBox> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(b) = stack.pop() {
        if b.kind == BoxKind::Text {
            out.push(b);
        }
        for child in b.children.iter().rev() {
            stack.push(child);
        }
    }
    out
}

fn find_box_by_tag<'a>(root: &'a LayoutBox, tag: &str) -> Option<&'a LayoutBox> {
    let mut stack = vec![root];
    while let Some(b) = stack.pop() {
        if b.tag.as_deref() == Some(tag) {
            return Some(b);
        }
        for child in b.children.iter().rev() {
            stack.push(child);
        }
    }
    None
}

fn joined_text(page: &RenderedPage) -> String {
    collect_text_boxes(&page.layout)
        .into_iter()
        .map(|b| b.text.as_str())
        .collect::<String>()
}

fn non_white_pixels(fb: &Framebuffer) -> usize {
    fb.pixels().iter().filter(|p| **p != Color::WHITE).count()
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

// 1
#[test]
fn empty_document_renders_blank_white_viewport() {
    let page = render("", "");
    assert_eq!(page.framebuffer.width, 800);
    assert_eq!(page.framebuffer.height, 600);
    assert_eq!(page.framebuffer.pixels().len(), 800 * 600);
    assert!(page.framebuffer.pixels().iter().all(|p| *p == Color::WHITE));
    assert!(collect_text_boxes(&page.layout).is_empty());
    // Background fill + clip push/pop only.
    assert_eq!(page.display_list.len(), 3);
}

// 2
#[test]
fn plain_text_is_rendered_as_non_white_pixels() {
    let page = render("Hello", "");
    let boxes = collect_text_boxes(&page.layout);
    assert_eq!(boxes.len(), 1);
    assert_eq!(boxes[0].text, "Hello");
    assert_eq!((boxes[0].content_x, boxes[0].content_y), (0, 0));
    assert!(non_white_pixels(&page.framebuffer) > 0);
    assert!(joined_text(&page).contains("Hello"));
}

// 3
#[test]
fn heading_and_paragraph_stack_vertically() {
    let page = render("<h1>Title</h1><p>Body</p>", "");
    let boxes = collect_text_boxes(&page.layout);
    assert_eq!(boxes.len(), 2);
    assert_eq!(boxes[0].text, "Title");
    assert_eq!(boxes[1].text, "Body");
    // h1 line-height is 1.25 * 32 = 40px.
    assert_eq!(boxes[0].content_y, 0);
    assert_eq!(boxes[1].content_y, 40);
    assert_eq!(boxes[0].height, 40);
    assert_eq!(boxes[1].height, 20);
}

// 4
#[test]
fn inline_span_stays_on_the_same_line() {
    let page = render("<p>Hello <span>world</span> again</p>", "");
    let boxes = collect_text_boxes(&page.layout);
    assert!(!boxes.is_empty());
    let first_y = boxes[0].content_y;
    assert!(boxes.iter().all(|b| b.content_y == first_y));
    assert_eq!(joined_text(&page), "Hello world again");
    assert!(boxes.iter().any(|b| b.text == "world"));
}

// 5
#[test]
fn ua_heading_font_sizes_and_line_heights() {
    let page = render(
        "<h1>A</h1><h2>A</h2><h3>A</h3><h4>A</h4><h5>A</h5><h6>A</h6>",
        "",
    );
    let boxes = collect_text_boxes(&page.layout);
    assert_eq!(boxes.len(), 6);
    // Advance is font_size / 2; one-character text box width equals advance.
    let widths: Vec<i32> = boxes.iter().map(|b| b.width).collect();
    assert_eq!(widths, vec![16, 12, 9, 8, 6, 5]);
    let heights: Vec<i32> = boxes.iter().map(|b| b.height).collect();
    assert_eq!(heights, vec![40, 30, 24, 20, 16, 14]);
}

// 6
#[test]
fn class_selector_overrides_ua_heading_default() {
    let page = render("<h1 class=\"big\">A</h1>", ".big { font-size: 40px; }");
    let boxes = collect_text_boxes(&page.layout);
    assert_eq!(boxes.len(), 1);
    assert_eq!(boxes[0].width, 20);
    assert_eq!(boxes[0].height, 50);
}

// 7
#[test]
fn tag_class_and_id_specificity_order_in_engine() {
    let page = render(
        "<h1 id=\"hero\" class=\"big\">A</h1>",
        "h1 { font-size: 20px } .big { font-size: 30px } #hero { font-size: 48px }",
    );
    let boxes = collect_text_boxes(&page.layout);
    assert_eq!(boxes[0].width, 24);
    assert_eq!(boxes[0].height, 60);

    let page = render("<h2>A</h2>", "h2 { font-size: 16px }");
    let boxes = collect_text_boxes(&page.layout);
    assert_eq!(boxes[0].width, 8);
    assert_eq!(boxes[0].height, 20);
}

// 8
#[test]
fn display_none_hides_subtree() {
    let page = render(
        "<div>Visible</div><div class=\"hidden\"><p>Secret</p></div>",
        ".hidden { display: none; }",
    );
    let text = joined_text(&page);
    assert!(text.contains("Visible"));
    assert!(!text.contains("Secret"));
    let boxes = collect_text_boxes(&page.layout);
    assert_eq!(boxes.len(), 1);
    assert_eq!(boxes[0].text, "Visible");
}

// 9
#[test]
fn width_height_margin_padding_border_px() {
    let page = render(
        "<div id=\"box\">x</div>",
        "#box { width: 100px; height: 50px; margin: 10px; padding: 5px; border: 2px solid black; }",
    );
    let b = find_box_by_tag(&page.layout, "div").expect("div box");
    assert_eq!((b.x, b.y), (10, 10));
    assert_eq!((b.width, b.height), (114, 64));
    assert_eq!((b.content_x, b.content_y), (17, 17));
    assert_eq!((b.content_width, b.content_height), (100, 50));
}

// 10
#[test]
fn percentage_width_and_height_resolve_against_viewport() {
    let page = render_vp(
        "<div id=\"b\">x</div>",
        "#b { width: 50%; height: 25%; }",
        800,
        600,
    );
    let b = find_box_by_tag(&page.layout, "div").expect("div box");
    assert_eq!((b.content_width, b.content_height), (400, 150));
    assert_eq!((b.width, b.height), (400, 150));
}

// 11
#[test]
fn text_align_left_center_right() {
    let left = render("<div class=\"a\">Hi</div>", ".a { text-align: left; }");
    let center = render("<div class=\"a\">Hi</div>", ".a { text-align: center; }");
    let right = render("<div class=\"a\">Hi</div>", ".a { text-align: right; }");
    let lx = collect_text_boxes(&left.layout)[0].content_x;
    let cx = collect_text_boxes(&center.layout)[0].content_x;
    let rx = collect_text_boxes(&right.layout)[0].content_x;
    assert_eq!(lx, 0);
    assert_eq!(cx, (800 - 16) / 2);
    assert_eq!(rx, 800 - 16);
    assert!(lx < cx && cx < rx);
}

// 12
#[test]
fn white_space_pre_preserves_newlines() {
    let pre = render("<pre>a\nb</pre>", "");
    let boxes = collect_text_boxes(&pre.layout);
    assert_eq!(boxes.len(), 2);
    assert_eq!(boxes[0].text, "a");
    assert_eq!(boxes[1].text, "b");
    assert_eq!(boxes[0].content_y, 0);
    assert_eq!(boxes[1].content_y, 20);

    let normal = render("<p>a\nb</p>", "");
    let normal_boxes = collect_text_boxes(&normal.layout);
    assert!(normal_boxes.iter().all(|b| b.content_y == 0));
    assert_eq!(joined_text(&normal), "a b");
}

// 13
#[test]
fn font_size_affects_text_width_and_line_height() {
    let page = render(
        "<p class=\"small\">AAAA</p><p class=\"large\">AAAA</p>",
        ".small { font-size: 8px } .large { font-size: 32px }",
    );
    let boxes = collect_text_boxes(&page.layout);
    assert_eq!(boxes.len(), 2);
    assert_eq!(boxes[0].width, 16);
    assert_eq!(boxes[0].height, 10);
    assert_eq!(boxes[1].width, 64);
    assert_eq!(boxes[1].height, 40);
    assert_eq!(boxes[1].content_y, 10);
}

// 14
#[test]
fn deep_tree_hits_layout_depth_limit() {
    let l = EngineLimits {
        layout: LayoutLimits {
            max_depth: 4,
            ..LayoutLimits::default()
        },
        ..EngineLimits::default()
    };
    let html = "<div><div><div><div><div><div>x</div></div></div></div></div></div>";
    let err = render_page(html, "", &l).unwrap_err();
    assert_eq!(err, EngineError::Layout(LayoutError::DepthLimit { limit: 4 }));
    assert!(err.to_string().contains("layout error"));
}

// 15
#[test]
fn layout_node_limit_is_reported() {
    let l = EngineLimits {
        layout: LayoutLimits {
            max_nodes: 3,
            ..LayoutLimits::default()
        },
        ..EngineLimits::default()
    };
    let html = "<div><p>a</p><p>b</p></div>";
    let err = render_page(html, "", &l).unwrap_err();
    assert_eq!(err, EngineError::Layout(LayoutError::NodeLimit { limit: 3 }));
}

// 16
#[test]
fn malformed_html_recovers_leniently() {
    let page = render("<div><p>Hello <b>world</div> tail", "");
    let text = joined_text(&page);
    assert!(text.contains("Hello"));
    assert!(text.contains("world"));
    assert!(text.contains("tail"));
}

// 17
#[test]
fn malformed_css_returns_css_error() {
    let err = render_page("<p>x</p>", "p { color: red", &limits()).unwrap_err();
    assert_eq!(err, EngineError::Css(CssError::InvalidRule));
    assert!(matches!(err, EngineError::Css(_)));
    assert!(err.to_string().contains("CSS error"));
    let err = render_page("<p>x</p>", "p:hover { color: red }", &limits()).unwrap_err();
    assert_eq!(err, EngineError::Css(CssError::InvalidSelector));
}

// 18
#[test]
fn html_limit_violation_returns_html_error() {
    let l = EngineLimits {
        html: HtmlLimits {
            max_input_bytes: 4,
            ..HtmlLimits::default()
        },
        ..EngineLimits::default()
    };
    let err = render_page("<p>x</p>", "", &l).unwrap_err();
    assert_eq!(err, EngineError::Html(HtmlError::InputTooLarge));
    assert!(err.to_string().contains("HTML error"));
}

// 19
#[test]
fn framebuffer_matches_viewport_and_ppm_header_is_correct() {
    let page = render_vp("<p>PPM</p>", "", 320, 200);
    assert_eq!((page.framebuffer.width, page.framebuffer.height), (320, 200));
    assert_eq!(page.framebuffer.pixels().len(), 320 * 200);
    let header = b"P6\n320 200\n255\n";
    assert!(page.ppm.starts_with(header));
    assert_eq!(page.ppm.len(), header.len() + 320 * 200 * 3);
    // Bottom-right corner pixel is background white in the PPM.
    let last = &page.ppm[page.ppm.len() - 3..];
    assert_eq!(last, &[255, 255, 255]);
    assert_eq!(page.framebuffer.get_pixel(319, 199), Some(Color::WHITE));
}

// 20
#[test]
fn output_is_deterministic() {
    let html = "<html><body><h1>Hello</h1><p class=\"note\">World <span>again</span></p></body></html>";
    let css = "body { margin: 8px } h1 { font-size: 28px } .note { text-align: center }";
    let a = render_page(html, css, &limits()).unwrap();
    let b = render_page(html, css, &limits()).unwrap();
    assert_eq!(a, b);
    assert_eq!(a.ppm, b.ppm);
    assert_eq!(fnv1a_64(&a.ppm), fnv1a_64(&b.ppm));
    assert!(fnv1a_64(&a.ppm) != 0);
}

// 21
#[test]
fn tiny_viewport_one_by_one_does_not_panic() {
    let page = render_vp("<h1>Hello</h1><p>world</p>", "", 1, 1);
    assert_eq!((page.framebuffer.width, page.framebuffer.height), (1, 1));
    assert_eq!(page.framebuffer.pixels().len(), 1);
    assert_eq!(page.ppm.len(), b"P6\n1 1\n255\n".len() + 3);
    assert!(page.ppm.starts_with(b"P6\n1 1\n255\n"));
}

// 22
#[test]
fn zero_and_oversized_viewports_return_framebuffer_errors() {
    let l = EngineLimits {
        layout: LayoutLimits {
            viewport_width: 0,
            viewport_height: 0,
            ..LayoutLimits::default()
        },
        ..EngineLimits::default()
    };
    let err = render_page("<p>x</p>", "", &l).unwrap_err();
    assert_eq!(err, EngineError::Framebuffer(FramebufferError::ZeroDimension));

    let l = EngineLimits {
        layout: LayoutLimits {
            viewport_width: 9000,
            viewport_height: 10,
            ..LayoutLimits::default()
        },
        ..EngineLimits::default()
    };
    let err = render_page("<p>x</p>", "", &l).unwrap_err();
    assert_eq!(
        err,
        EngineError::Framebuffer(FramebufferError::DimensionTooLarge)
    );
}

// 23
#[test]
fn comments_doctype_script_and_style_are_not_rendered() {
    let html = "<!DOCTYPE html><!-- hidden comment --><html><head><title>Hidden Title</title><style>p { color: red; }</style></head><body><script>alert(1)</script><p>Visible</p></body></html>";
    let page = render(html, "");
    let text = joined_text(&page);
    assert_eq!(text, "Visible");
    for forbidden in ["hidden comment", "Hidden Title", "alert", "color"] {
        assert!(!text.contains(forbidden), "unexpected text {forbidden:?}");
    }
    assert_eq!(collect_text_boxes(&page.layout).len(), 1);
}

// 24
#[test]
fn unknown_css_properties_and_invalid_values_are_ignored() {
    let page = render(
        "<p>Hi</p>",
        "p { color: red; background: blue; mystery-prop: 12px; font-size: banana; \
         width: huge; display: flex; margin: 1px 2px 3px 4px 5px; text-align: justify }",
    );
    let boxes = collect_text_boxes(&page.layout);
    assert_eq!(boxes.len(), 1);
    assert_eq!(boxes[0].text, "Hi");
    // Default 16px font -> 8px advance per character, line-height 20.
    assert_eq!(boxes[0].width, 16);
    assert_eq!(boxes[0].height, 20);
    // The invalid margin shorthand was ignored, so the p box stays at 0,0.
    assert_eq!((boxes[0].content_x, boxes[0].content_y), (0, 0));
    let b = find_box_by_tag(&page.layout, "p").expect("p box");
    assert_eq!((b.x, b.width), (0, 800));
}

// 25
#[test]
fn border_shorthand_widths_and_keywords() {
    let cases: [(&str, i32); 6] = [
        ("border: thin solid black;", 1),
        ("border: medium solid black;", 3),
        ("border: thick solid black;", 5),
        ("border: 4px solid red;", 4),
        ("border: 0 solid red;", 0),
        ("border: none;", 0),
    ];
    for (css, expected) in cases {
        let page = render(
            "<div id=\"b\">x</div>",
            &format!("#b {{ width: 50px; height: 20px; {css} }}"),
        );
        let b = find_box_by_tag(&page.layout, "div").expect("div box");
        assert_eq!(
            (b.width, b.height),
            (50 + 2 * expected, 20 + 2 * expected),
            "css {css:?}"
        );
        assert_eq!((b.content_x, b.content_y), (expected, expected), "css {css:?}");
    }

    let page = render(
        "<div id=\"b\">x</div>",
        "#b { width: 50px; height: 20px; border: 4px solid red; border-left-width: 10px; }",
    );
    let b = find_box_by_tag(&page.layout, "div").expect("div box");
    assert_eq!((b.width, b.height), (50 + 10 + 4, 20 + 4 + 4));
    assert_eq!((b.content_x, b.content_y), (10, 4));
}

// 26
#[test]
fn margin_and_padding_shorthands_expand_four_ways() {
    let page = render(
        "<div id=\"b\">x</div>",
        "#b { width: 100px; height: 40px; margin: 1px 2px 3px; padding: 4px 5px 6px 7px; border: 1px solid; }",
    );
    let b = find_box_by_tag(&page.layout, "div").expect("div box");
    assert_eq!((b.x, b.y), (2, 1));
    assert_eq!((b.width, b.height), (114, 52));
    assert_eq!((b.content_x, b.content_y), (10, 6));
    assert_eq!((b.content_width, b.content_height), (100, 40));
}

// 27
#[test]
fn inherited_font_size_align_and_white_space() {
    let page = render(
        "<div class=\"outer\"><p>AB</p></div>",
        ".outer { font-size: 20px; }",
    );
    let boxes = collect_text_boxes(&page.layout);
    assert_eq!(boxes[0].width, 20);
    assert_eq!(boxes[0].height, 25);

    let page = render(
        "<div class=\"wrap\"><p>AB</p></div>",
        ".wrap { text-align: center; }",
    );
    let boxes = collect_text_boxes(&page.layout);
    assert_eq!(boxes[0].content_x, (800 - 16) / 2);

    let page = render("<pre><span>a\nb</span></pre>", "");
    let boxes = collect_text_boxes(&page.layout);
    assert_eq!(boxes.len(), 2);
    assert_eq!(boxes[0].content_y, 0);
    assert_eq!(boxes[1].content_y, 20);

    // An inherited fixed px line-height stays fixed when font size changes.
    let page = render(
        "<div class=\"parent\"><p>AB</p></div>",
        ".parent { font-size: 10px; line-height: 30px; } p { font-size: 20px; }",
    );
    let boxes = collect_text_boxes(&page.layout);
    assert_eq!(boxes[0].width, 20);
    assert_eq!(boxes[0].height, 30);
}

// 28
#[test]
fn author_css_overrides_ua_body_margin() {
    let default_page = render("<html><body><p>X</p></body></html>", "");
    let body = find_box_by_tag(&default_page.layout, "body").expect("body box");
    assert_eq!((body.x, body.y), (8, 8));
    assert_eq!(body.width, 784);
    let text = collect_text_boxes(&default_page.layout)[0];
    assert_eq!((text.content_x, text.content_y), (8, 8));

    let page = render(
        "<html><body><p>X</p></body></html>",
        "body { margin: 0; }",
    );
    let body = find_box_by_tag(&page.layout, "body").expect("body box");
    assert_eq!((body.x, body.y), (0, 0));
    assert_eq!(body.width, 800);
    let text = collect_text_boxes(&page.layout)[0];
    assert_eq!((text.content_x, text.content_y), (0, 0));
}

// 29
#[test]
fn min_and_max_width_clamp_content_size() {
    let page_a = render(
        "<div id=\"a\">a</div>",
        "#a { width: 200px; max-width: 100px }",
    );
    let a = find_box_by_tag(&page_a.layout, "div").unwrap();
    assert_eq!(a.width, 100);
    let page_b = render("<div id=\"b\">b</div>", "#b { width: 50px; min-width: 150px }");
    let b = find_box_by_tag(&page_b.layout, "div").unwrap();
    assert_eq!(b.width, 150);
    let page_c = render(
        "<div id=\"c\">c</div>",
        "#c { width: 10px; min-width: 120px; max-width: 80px }",
    );
    let c = find_box_by_tag(&page_c.layout, "div").unwrap();
    assert_eq!(c.width, 120);
    let page_h = render(
        "<div id=\"h\">h</div>",
        "#h { height: 100px; max-height: 40px }",
    );
    let h = find_box_by_tag(&page_h.layout, "div").unwrap();
    assert_eq!(h.height, 40);
}

// 30
#[test]
fn line_height_unitless_px_and_percent() {
    let unitless = render("<p id=\"a\">AB</p>", "#a { font-size: 20px; line-height: 2; }");
    let boxes = collect_text_boxes(&unitless.layout);
    assert_eq!((boxes[0].width, boxes[0].height), (20, 40));

    let px = render("<p id=\"b\">AB</p>", "#b { font-size: 20px; line-height: 30px; }");
    let boxes = collect_text_boxes(&px.layout);
    assert_eq!((boxes[0].width, boxes[0].height), (20, 30));

    let percent = render("<p id=\"c\">AB</p>", "#c { font-size: 20px; line-height: 150%; }");
    let boxes = collect_text_boxes(&percent.layout);
    assert_eq!((boxes[0].width, boxes[0].height), (20, 30));

    let normal = render("<p id=\"d\">AB</p>", "#d { font-size: 20px; line-height: normal; }");
    let boxes = collect_text_boxes(&normal.layout);
    assert_eq!(boxes[0].height, 25);
}

// 31
#[test]
fn head_metadata_elements_are_hidden() {
    let page = render(
        "<html><head><title>Hidden title</title><meta charset=\"utf-8\"><link rel=\"stylesheet\" href=\"x.css\"><base href=\"/\"></head><body>Shown</body></html>",
        "",
    );
    assert_eq!(joined_text(&page), "Shown");
    assert_eq!(collect_text_boxes(&page.layout).len(), 1);
}

// 32
#[test]
fn font_size_relative_units_and_keywords() {
    let page = render(
        "<p class=\"em\">A</p><p class=\"pct\">A</p><p class=\"kw\">A</p>",
        ".em { font-size: 2em } .pct { font-size: 200% } .kw { font-size: large }",
    );
    let boxes = collect_text_boxes(&page.layout);
    assert_eq!(boxes.len(), 3);
    assert_eq!(boxes[0].width, 16);
    assert_eq!(boxes[0].height, 40);
    assert_eq!(boxes[1].width, 16);
    assert_eq!(boxes[2].width, 9);
    assert_eq!(boxes[2].height, 23);
}

// 33
#[test]
fn important_beats_higher_specificity_in_engine() {
    let page = render(
        "<p id=\"x\">A</p>",
        "p { font-size: 10px } p { font-size: 30px !important } #x { font-size: 40px }",
    );
    let boxes = collect_text_boxes(&page.layout);
    assert_eq!(boxes[0].width, 15);
    assert_eq!(boxes[0].height, 38);
}

// 34
#[test]
fn display_list_clips_to_viewport_and_draws_text() {
    let page = render_vp("<p>Clip</p>", "", 64, 32);
    let commands = page.display_list.commands();
    assert_eq!(
        commands[0],
        Command::FillRect {
            rect: Rect::new(0, 0, 64, 32),
            color: Color::WHITE
        }
    );
    assert_eq!(
        commands[1],
        Command::PushClip {
            rect: Rect::new(0, 0, 64, 32)
        }
    );
    assert!(commands.iter().any(|c| matches!(
        c,
        Command::DrawText { text, color, scale, .. }
            if text == "Clip" && *color == Color::BLACK && *scale == 1
    )));
    assert_eq!(commands.last(), Some(&Command::PopClip));
    assert!(non_white_pixels(&page.framebuffer) > 0);
}

// 35
#[test]
fn engine_error_display_and_source_chain() {
    let err = EngineError::Css(CssError::UnterminatedComment);
    assert!(err.to_string().contains("unterminated comment"));
    let _: &dyn std::error::Error = &err;
    let source = std::error::Error::source(&err);
    assert!(source.is_some());
    let converted: EngineError = HtmlError::TooDeep.into();
    assert_eq!(converted, EngineError::Html(HtmlError::TooDeep));
    let converted: EngineError = LayoutError::DepthLimit { limit: 1 }.into();
    assert_eq!(
        converted,
        EngineError::Layout(LayoutError::DepthLimit { limit: 1 })
    );
    let converted: EngineError = FramebufferError::ZeroDimension.into();
    assert_eq!(
        converted,
        EngineError::Framebuffer(FramebufferError::ZeroDimension)
    );
}

// 36
#[test]
fn multi_root_fragment_is_wrapped_and_rendered_in_order() {
    let page = render("lead<div>one</div>mid<p>two</p>tail", "");
    let text = joined_text(&page);
    for part in ["lead", "one", "mid", "two", "tail"] {
        assert!(text.contains(part), "missing {part:?} in {text:?}");
    }
    assert!(find_box_by_tag(&page.layout, "html").is_some());
}

// 37
#[test]
fn empty_hidden_element_produces_no_text() {
    let page = render("<p></p><div><span></span></div><script>var x = 1;</script>", "");
    assert!(collect_text_boxes(&page.layout).is_empty());
    assert_eq!(non_white_pixels(&page.framebuffer), 0);
}

// 38
#[test]
fn text_color_named_hex_rgb_and_inheritance() {
    let page = render_vp(
        "<div id=\"a\"><p>A</p><span id=\"b\">B</span></div>",
        "#a { color: red } #b { color: rgb(0, 0, 255) }",
        120,
        60,
    );
    let commands = page.display_list.commands();
    assert!(commands.iter().any(|c| matches!(
        c,
        Command::DrawText { text, color, .. }
            if text == "A" && *color == Color::rgb(255, 0, 0)
    )));
    assert!(commands.iter().any(|c| matches!(
        c,
        Command::DrawText { text, color, .. }
            if text == "B" && *color == Color::rgb(0, 0, 255)
    )));
    // Framebuffer contains pure red and pure blue glyph pixels, no black.
    let pixels = page.framebuffer.pixels();
    assert!(pixels.iter().any(|p| *p == Color::rgb(255, 0, 0)));
    assert!(pixels.iter().any(|p| *p == Color::rgb(0, 0, 255)));
    assert!(!pixels.iter().any(|p| *p == Color::BLACK));
}

// 39
#[test]
fn background_color_and_shorthand_paint_box() {
    let page = render_vp(
        "<div id=\"a\">x</div><div id=\"b\">y</div>",
        "#a { width: 20px; height: 10px; background-color: #00ff00; } \
         #b { width: 20px; height: 10px; background: rgb(0, 0, 255) no-repeat; }",
        80,
        60,
    );
    let a = find_box_by_tag(&page.layout, "div").expect("div");
    assert_eq!(page.framebuffer.get_pixel(a.x + 1, a.y + 1), Some(Color::rgb(0, 255, 0)));
    let commands = page.display_list.commands();
    assert!(commands.iter().any(|c| matches!(
        c,
        Command::FillRect { color, .. } if *color == Color::rgb(0, 0, 255)
    )));
    // Body background remains white behind the boxes.
    assert_eq!(page.framebuffer.get_pixel(79, 59), Some(Color::WHITE));
    // `background: none` resets to transparent.
    let none = render_vp("<div id=\"c\">z</div>", "#c { width: 20px; height: 10px; background: red; background: none; }", 40, 30);
    assert_eq!(none.framebuffer.get_pixel(0, 0), Some(Color::WHITE));
}

// 40
#[test]
fn rgba_background_blends_over_white() {
    let page = render_vp(
        "<div id=\"a\">x</div>",
        "#a { width: 10px; height: 10px; background-color: rgba(0, 0, 0, 0.5); }",
        40,
        30,
    );
    let a = find_box_by_tag(&page.layout, "div").expect("div");
    let expected = Color::rgba(0, 0, 0, 128).blend_over(Color::WHITE);
    assert_eq!(page.framebuffer.get_pixel(a.x + 1, a.y + 1), Some(expected));
    assert_ne!(expected, Color::WHITE);
    assert_ne!(expected, Color::BLACK);
}

// 41
#[test]
fn border_paints_four_sides_and_colors() {
    let page = render_vp(
        "<div id=\"a\">x</div>",
        "#a { width: 20px; height: 10px; color: red; border: 2px solid; }",
        80,
        60,
    );
    let a = find_box_by_tag(&page.layout, "div").expect("div");
    assert_eq!((a.border_top, a.border_right, a.border_bottom, a.border_left), (2, 2, 2, 2));
    // border-color defaults to currentColor (red).
    assert_eq!(page.framebuffer.get_pixel(a.x + 1, a.y), Some(Color::rgb(255, 0, 0)));
    assert_eq!(page.framebuffer.get_pixel(a.x, a.y + 1), Some(Color::rgb(255, 0, 0)));
    assert_eq!(
        page.framebuffer.get_pixel(a.x + a.width - 1, a.y + 1),
        Some(Color::rgb(255, 0, 0))
    );
    assert_eq!(
        page.framebuffer.get_pixel(a.x + 1, a.y + a.height - 1),
        Some(Color::rgb(255, 0, 0))
    );
    // Content area is painted after borders; interior corner pixel is white.
    assert_eq!(page.framebuffer.get_pixel(a.x + 2, a.y + 2), Some(Color::WHITE));

    // A box carries a single resolved border color: the last specified side
    // color wins for all four sides.
    let blue = render_vp(
        "<div id=\"a\">x</div>",
        "#a { width: 20px; height: 10px; border: 2px solid red; border-left-color: blue; }",
        80,
        60,
    );
    let a = find_box_by_tag(&blue.layout, "div").expect("div");
    assert_eq!(blue.framebuffer.get_pixel(a.x + 1, a.y), Some(Color::rgb(0, 0, 255)));
    assert_eq!(blue.framebuffer.get_pixel(a.x, a.y + 1), Some(Color::rgb(0, 0, 255)));
}

// 42
#[test]
fn border_style_none_suppresses_border_even_with_width() {
    let page = render(
        "<div id=\"b\">x</div>",
        "#b { width: 20px; height: 10px; border-width: 4px; border-style: none; }",
    );
    let b = find_box_by_tag(&page.layout, "div").expect("div");
    assert_eq!((b.border_top, b.border_right, b.border_bottom, b.border_left), (0, 0, 0, 0));
    assert_eq!((b.width, b.height), (20, 10));

    let shown = render(
        "<div id=\"b\">x</div>",
        "#b { width: 20px; height: 10px; border-style: solid; border-width: 4px; border-color: #123456; }",
    );
    let b = find_box_by_tag(&shown.layout, "div").expect("div");
    assert_eq!((b.width, b.height), (28, 18));
    assert_eq!(b.border_top, 4);
    let commands = shown.display_list.commands();
    let border_fills = commands
        .iter()
        .filter(|c| matches!(
            c,
            Command::FillRect { color, .. } if *color == Color::rgb(0x12, 0x34, 0x56)
        ))
        .count();
    assert_eq!(border_fills, 4);
}

// 43
#[test]
fn border_style_box_expands_and_dashed_paints_solid() {
    let page = render(
        "<div id=\"b\">x</div>",
        "#b { width: 10px; height: 10px; border-style: solid none; border-width: 2px 3px 4px 5px; border-color: red; }",
    );
    let b = find_box_by_tag(&page.layout, "div").expect("div");
    // solid none -> top/bottom solid, right/left none.
    assert_eq!((b.border_top, b.border_right, b.border_bottom, b.border_left), (2, 0, 4, 0));
    let dashed = render(
        "<div id=\"b\">x</div>",
        "#b { width: 10px; height: 10px; border: 1px dashed red; }",
    );
    let b = find_box_by_tag(&dashed.layout, "div").expect("div");
    assert_eq!(b.border_top, 1);
    assert!(dashed.display_list.commands().iter().any(|c| matches!(
        c,
        Command::FillRect { color, .. } if *color == Color::rgb(255, 0, 0)
    )));
}

// 44
#[test]
fn invalid_colors_and_unknown_color_syntax_are_ignored() {
    let page = render(
        "<p>x</p>",
        "p { color: banana; background-color: #12345; border-color: hsl(0, 100%, 50%); }",
    );
    let commands = page.display_list.commands();
    assert!(commands.iter().any(|c| matches!(
        c,
        Command::DrawText { color, .. } if *color == Color::BLACK
    )));
    // Only viewport fill, clip push/pop and text: no background/border fills.
    assert_eq!(commands.len(), 4);
}

// 45
#[test]
fn color_hex_rgb_rgba_and_current_color_variants() {
    let cases: [(&str, Color); 10] = [
        ("#f00", Color::rgb(255, 0, 0)),
        ("#0f08", Color::rgba(0, 255, 0, 0x88)),
        ("#112233", Color::rgb(0x11, 0x22, 0x33)),
        ("#11223344", Color::rgba(0x11, 0x22, 0x33, 0x44)),
        ("rgb(1, 2, 3)", Color::rgb(1, 2, 3)),
        ("rgba(1, 2, 3, 0.5)", Color::rgba(1, 2, 3, 128)),
        ("rgb(100%, 0%, 0%)", Color::rgb(255, 0, 0)),
        ("rgb(255 0 0 / 50%)", Color::rgba(255, 0, 0, 128)),
        ("currentColor", Color::rgb(7, 8, 9)),
        ("transparent", Color::rgba(0, 0, 0, 0)),
    ];
    for (value, expected) in cases {
        let page = render(
            "<p>x</p>",
            &format!("p {{ width: 5px; height: 5px; color: rgb(7, 8, 9); background-color: {value}; }}"),
        );
        if value == "currentColor" {
            let commands = page.display_list.commands();
            assert!(
                commands.iter().any(|c| matches!(
                    c,
                    Command::FillRect { color, .. } if *color == expected
                )),
                "currentColor background -> {expected:?}"
            );
        } else {
            let commands = page.display_list.commands();
            let found = commands.iter().any(|c| matches!(
                c,
                Command::FillRect { color, .. } if *color == expected
            ));
            // Fully transparent background emits no fill command.
            assert_eq!(found, expected.a != 0, "background-color: {value}");
        }
    }
}

// 46
#[test]
fn font_scale_follows_resolved_font_size() {
    for (size, scale) in [(10, 1u32), (16, 1), (24, 2), (32, 3), (48, 4), (200, 8)] {
        let page = render("<p>x</p>", &format!("p {{ font-size: {size}px; }}"));
        let commands = page.display_list.commands();
        assert!(
            commands.iter().any(|c| matches!(
                c,
                Command::DrawText { text, scale: s, .. } if text == "x" && *s == scale
            )),
            "font-size {size}px expected scale {scale}"
        );
    }
}

// 47
#[test]
fn inherited_color_reaches_deeply_nested_text() {
    let page = render(
        "<div><section><p>Deep</p></section></div>",
        "div { color: #00ff00; }",
    );
    let commands = page.display_list.commands();
    assert!(commands.iter().any(|c| matches!(
        c,
        Command::DrawText { text, color, .. }
            if text == "Deep" && *color == Color::rgb(0, 255, 0)
    )));
    assert!(non_white_pixels(&page.framebuffer) > 0);
}

// 48
#[test]
fn utf8_text_renders_and_measures_by_scalar_count() {
    let page = render("<p>café</p>", "");
    let boxes = collect_text_boxes(&page.layout);
    assert_eq!(boxes.len(), 1);
    assert_eq!(boxes[0].text, "café");
    // 4 characters (c, a, f, é), 8px advance at 16px font.
    assert_eq!(boxes[0].width, 32);
    assert!(page.display_list.commands().iter().any(|c| matches!(
        c,
        Command::DrawText { text, .. } if text == "café"
    )));
    assert!(non_white_pixels(&page.framebuffer) > 0);

    // An unsupported character still consumes a cell and renders the box.
    let emoji = render("<p>café😀</p>", "");
    let boxes = collect_text_boxes(&emoji.layout);
    assert_eq!(boxes[0].width, 40, "5 scalars including the emoji");
    assert!(non_white_pixels(&emoji.framebuffer) > 0);
}

// 49
#[test]
fn background_is_clipped_to_viewport() {
    let page = render_vp(
        "<div id=\"a\"></div>",
        "html, body { margin: 0; padding: 0; } #a { width: 500px; height: 500px; background-color: rgb(10, 20, 30); }",
        16,
        12,
    );
    for y in 0..12 {
        for x in 0..16 {
            assert_eq!(
                page.framebuffer.get_pixel(x, y),
                Some(Color::rgb(10, 20, 30)),
                "pixel ({x},{y})"
            );
        }
    }
    assert_eq!(page.framebuffer.width, 16);
    assert_eq!(page.framebuffer.height, 12);
}

// 50
#[test]
fn paint_order_is_background_then_border_then_text() {
    let page = render(
        "<div id=\"a\">x</div>",
        "#a { width: 30px; height: 20px; padding: 4px; background-color: rgb(1, 1, 1); border: 2px solid rgb(2, 2, 2); color: rgb(3, 3, 3); }",
    );
    let commands = page.display_list.commands();
    let pos = |pred: &dyn Fn(&Command) -> bool| commands.iter().position(pred).expect("command");
    let bg = pos(&|c| matches!(c, Command::FillRect { color, .. } if *color == Color::rgb(1, 1, 1)));
    let border = pos(&|c| matches!(c, Command::FillRect { color, .. } if *color == Color::rgb(2, 2, 2)));
    let text = pos(&|c| matches!(c, Command::DrawText { color, .. } if *color == Color::rgb(3, 3, 3)));
    assert!(bg < border && border < text, "bg={bg} border={border} text={text}");
}

// 51
#[test]
fn inline_element_background_and_color_paint() {
    let page = render_vp(
        "<p>a<span class=\"hl\">b</span>c</p>",
        "p { color: red; } .hl { color: blue; background-color: yellow; }",
        120,
        60,
    );
    let commands = page.display_list.commands();
    assert!(commands.iter().any(|c| matches!(
        c,
        Command::DrawText { text, color, .. } if text.contains('a') && *color == Color::rgb(255, 0, 0)
    )));
    assert!(commands.iter().any(|c| matches!(
        c,
        Command::DrawText { text, color, .. } if text.contains('b') && *color == Color::rgb(0, 0, 255)
    )));
    assert!(commands.iter().any(|c| matches!(
        c,
        Command::FillRect { color, .. } if *color == Color::rgb(255, 255, 0)
    )));
}

// 52
#[test]
fn painting_output_is_deterministic() {
    let html = "<div id=\"a\"><h1>Title</h1><p>Body <span>é</span></p></div>";
    let css = "#a { background-color: rgba(10, 20, 30, 0.4); border: 2px solid #ff0000; } p { color: #00aa00; }";
    let a = render_vp(html, css, 200, 120);
    let b = render_vp(html, css, 200, 120);
    assert_eq!(fnv1a_64(&a.ppm), fnv1a_64(&b.ppm));
    assert!(a.ppm.starts_with(b"P6\n200 120\n255\n"));
}

// ---------------------------------------------------------------------------
// Scripted rendering + DOM integration tests
// ---------------------------------------------------------------------------

fn render_scripted(html: &str, css: &str) -> ScriptedPage {
    render_page_scripted(html, css, &limits(), &ScriptLimits::default())
        .expect("scripted render should succeed")
}

fn joined_scripted_text(page: &ScriptedPage) -> String {
    collect_text_boxes(&page.layout)
        .into_iter()
        .map(|b| b.text.as_str())
        .collect::<String>()
}

// 53
#[test]
fn script_text_content_mutates_rendered_text_and_pixels() {
    let html = "<p id=\"out\">before</p><script>document.getElementById('out').textContent = 'AFTER';</script>";
    let original = render(html, "");
    assert!(joined_text(&original).contains("before"));

    let page = render_scripted(html, "");
    assert_eq!(joined_scripted_text(&page), "AFTER");
    assert!(!joined_scripted_text(&page).contains("before"));
    assert!(!joined_scripted_text(&page).contains("document"));
    assert_eq!(page.scripts_executed, 1);
    assert!(page.script_errors.is_empty());
    assert!(page.script_logs.is_empty());
    assert!(page.display_list.commands().iter().any(|c| matches!(
        c,
        Command::DrawText { text, .. } if text == "AFTER"
    )));
    assert!(non_white_pixels(&page.framebuffer) > 0);
    assert_eq!(page.ppm, page.framebuffer.to_ppm());
    assert_ne!(page.ppm, original.ppm);
}

// 54
#[test]
fn script_attribute_and_class_mutation_drives_css_selectors() {
    let html = "<p id=\"msg\" class=\"small\" data-tag=\"js\">original</p>\
                <script>\
                  const el = document.getElementById('msg');\
                  el.innerText = el.getAttribute('data-tag').toUpperCase();\
                  el.setAttribute('id', 'renamed');\
                  el.className = 'large';\
                </script>";
    let css = "p { font-size: 10px; color: black; } \
               #renamed { font-size: 40px; } \
               .large { color: red; }";
    let page = render_scripted(html, css);
    assert_eq!(joined_scripted_text(&page), "JS");
    let boxes = collect_text_boxes(&page.layout);
    assert_eq!(boxes.len(), 1);
    // 40px font -> 20px advance per character; line-height 1.25 * 40 = 50.
    assert_eq!((boxes[0].width, boxes[0].height), (40, 50));
    assert!(page.display_list.commands().iter().any(|c| matches!(
        c,
        Command::DrawText { text, color, .. }
            if text == "JS" && *color == Color::rgb(255, 0, 0)
    )));
    assert!(non_white_pixels(&page.framebuffer) > 0);
}

// 55
#[test]
fn nested_scripts_run_in_order_share_dom_but_not_globals() {
    let html = "<div><section><p id=\"a\">one</p>\
                <script>\
                  var shared = 41;\
                  document.getElementById('a').textContent = 'two';\
                  console.log('first', 1);\
                </script></section></div>\
                <p id=\"b\">x</p>\
                <script>\
                  print('second');\
                  const el = document.getElementById('b');\
                  el.innerText = document.getElementById('a').textContent + ':' + typeof shared;\
                </script>";
    let page = render_scripted(html, "");
    assert_eq!(page.scripts_executed, 2);
    assert_eq!(joined_scripted_text(&page), "twotwo:undefined");
    assert_eq!(page.script_logs, vec!["first 1".to_string(), "second".to_string()]);
    assert!(!joined_scripted_text(&page).contains("console"));
    assert!(!joined_scripted_text(&page).contains("shared"));
}

// 56
#[test]
fn scripted_and_unscripted_rendering_match_without_inline_scripts() {
    let html = "<html><body><h1>Title</h1><p class=\"note\">Body <span>text</span></p></body></html>";
    let css = "h1 { font-size: 28px } .note { color: #226622; text-align: center }";
    let plain = render_page(html, css, &limits()).expect("plain render ok");
    let scripted = render_scripted(html, css);
    assert_eq!(scripted.layout, plain.layout);
    assert_eq!(scripted.display_list, plain.display_list);
    assert_eq!(scripted.framebuffer, plain.framebuffer);
    assert_eq!(scripted.ppm, plain.ppm);
    assert_eq!(scripted.scripts_executed, 0);
    assert!(scripted.script_errors.is_empty());
    assert!(scripted.script_logs.is_empty());
}

// 57
#[test]
fn external_script_src_elements_are_skipped() {
    let html = "<p id=\"p\">original</p>\
                <script src=\"external.js\">document.getElementById('p').textContent = 'hacked';</script>";
    let page = render_scripted(html, "");
    assert_eq!(joined_scripted_text(&page), "original");
    assert_eq!(page.scripts_executed, 0);
    assert!(page.script_errors.is_empty());
    assert!(page.script_logs.is_empty());
    // Raw script source stays hidden.
    assert!(!joined_scripted_text(&page).contains("hacked"));
}

// 58
#[test]
fn infinite_loop_script_is_bounded_by_step_limit() {
    let html = "<p id=\"out\">x</p>\
                <script>const el = document.getElementById('out'); while (true) { el.textContent = 'loop'; }</script>";
    let script_limits = ScriptLimits {
        js: JsLimits {
            max_steps: 1500,
            ..JsLimits::default()
        },
        ..ScriptLimits::default()
    };
    let err = render_page_scripted(html, "", &limits(), &script_limits)
        .expect_err("infinite loop must be bounded");
    match &err {
        ScriptRenderError::Script { index, error } => {
            assert_eq!(*index, 0);
            match error {
                JsError::StepLimit { limit } => assert_eq!(*limit, 1500),
                other => panic!("expected StepLimit, got {other:?}"),
            }
        }
        other => panic!("expected Script error, got {other:?}"),
    }
    assert!(err.to_string().contains("script error in inline script #0"));
    assert!(std::error::Error::source(&err).is_some());
}

// 59
#[test]
fn script_syntax_runtime_and_dom_rejections_fail_closed() {
    let syntax = render_page_scripted(
        "<p>x</p><script>let = 1;</script>",
        "",
        &limits(),
        &ScriptLimits::default(),
    )
    .expect_err("syntax error must fail");
    match syntax {
        ScriptRenderError::Script { index: 0, error: JsError::Syntax { .. } } => {}
        other => panic!("expected syntax script error, got {other:?}"),
    }

    let runtime = render_page_scripted(
        "<p>x</p><script>missing;</script>",
        "",
        &limits(),
        &ScriptLimits::default(),
    )
    .expect_err("runtime error must fail");
    match runtime {
        ScriptRenderError::Script { index: 0, error: JsError::Reference(_) } => {}
        other => panic!("expected reference script error, got {other:?}"),
    }

    let engine_limits = EngineLimits {
        html: HtmlLimits {
            max_text_len: 200,
            ..HtmlLimits::default()
        },
        ..EngineLimits::default()
    };
    let rejected = render_page_scripted(
        "<p id=\"p\">old</p><script>document.getElementById('p').textContent = 'x'.repeat(500);</script>",
        "",
        &engine_limits,
        &ScriptLimits::default(),
    )
    .expect_err("host rejection must fail closed");
    match rejected {
        ScriptRenderError::Script { index: 0, error: JsError::Host(message) } => {
            assert!(message.contains("rejected"));
        }
        other => panic!("expected host script error, got {other:?}"),
    }

    // Non-script errors reuse the matching enum variants.
    match render_page_scripted("<p>x</p>", "p { color: red", &limits(), &ScriptLimits::default())
        .expect_err("css error")
    {
        ScriptRenderError::Css(CssError::InvalidRule) => {}
        other => panic!("expected Css error, got {other:?}"),
    }
    let bad_html_limits = EngineLimits {
        html: HtmlLimits {
            max_input_bytes: 4,
            ..HtmlLimits::default()
        },
        ..EngineLimits::default()
    };
    assert!(matches!(
        render_page_scripted("<p>x</p>", "", &bad_html_limits, &ScriptLimits::default()),
        Err(ScriptRenderError::Html(HtmlError::InputTooLarge))
    ));
}

// 60
#[test]
fn total_script_budget_and_script_count_limits_enforced() {
    let html = "<p id=\"a\">x</p>\
                <script>var seed = 1;</script>\
                <script>const el = document.getElementById('a'); for (let i = 0; i < 100000; i++) { el.textContent = 'loop'; }</script>";
    let budget_limits = ScriptLimits {
        js: JsLimits {
            max_steps: 10_000,
            ..JsLimits::default()
        },
        max_total_steps: 200,
        max_scripts: DEFAULT_MAX_SCRIPTS,
    };
    match render_page_scripted(html, "", &limits(), &budget_limits)
        .expect_err("total script budget must be enforced")
    {
        ScriptRenderError::ScriptBudgetExceeded { limit } => assert_eq!(limit, 200),
        other => panic!("expected ScriptBudgetExceeded, got {other:?}"),
    }

    let too_many = ScriptLimits {
        max_scripts: 1,
        ..ScriptLimits::default()
    };
    match render_page_scripted("<script>1;</script><script>2;</script>", "", &limits(), &too_many)
        .expect_err("script count limit must be enforced")
    {
        ScriptRenderError::TooManyScripts { found, limit } => {
            assert_eq!((found, limit), (2, 1));
        }
        other => panic!("expected TooManyScripts, got {other:?}"),
    }
}

// 61
#[test]
fn script_created_and_appended_element_enters_layout_and_paint() {
    let html = "<div id=\"root\">start</div>\
                <script>\
                  const root = document.getElementById('root');\
                  const p = document.createElement('p');\
                  p.className = 'added';\
                  p.textContent = 'created';\
                  root.appendChild(p);\
                </script>";
    let css = ".added { color: #0000ff; font-size: 32px; }";
    let plain = render("<div id=\"root\">start</div>", css);
    assert!(!joined_text(&plain).contains("created"));

    let page = render_scripted(html, css);
    assert_eq!(joined_scripted_text(&page), "startcreated");
    assert!(find_box_by_tag(&page.layout, "p").is_some());
    assert!(page.display_list.commands().iter().any(|c| matches!(
        c,
        Command::DrawText { text, color, .. }
            if text == "created" && *color == Color::rgb(0, 0, 255)
    )));
    assert!(non_white_pixels(&page.framebuffer) > 0);
    assert_ne!(page.ppm, plain.ppm);
}

// 62
#[test]
fn script_remove_child_removes_element_from_layout_and_paint() {
    let html = "<div id=\"root\"><p id=\"gone\">GONE</p><p id=\"keep\">KEEP</p></div>\
                <script>\
                  const root = document.getElementById('root');\
                  const gone = document.getElementById('gone');\
                  const removed = root.removeChild(gone);\
                  print(removed === gone, document.getElementById('gone') === null);\
                </script>";
    let plain = render(html, "");
    assert!(joined_text(&plain).contains("GONE"));

    let page = render_scripted(html, "");
    assert_eq!(page.script_logs, vec!["true true".to_string()]);
    assert_eq!(joined_scripted_text(&page), "KEEP");
    assert!(!page.display_list.commands().iter().any(|c| matches!(
        c,
        Command::DrawText { text, .. } if text.contains("GONE")
    )));
    assert!(find_box_by_tag(&page.layout, "p").is_some());
    assert_ne!(page.ppm, plain.ppm);
}

// 63
#[test]
fn script_removed_child_handle_survives_and_can_be_reappended() {
    let html = "<div id=\"root\"></div>\
                <script>\
                  const root = document.getElementById('root');\
                  const box = document.createElement('section');\
                  box.id = 'box';\
                  box.textContent = 'reborn';\
                  print(document.getElementById('box') === null);\
                  root.appendChild(box);\
                  print(document.getElementById('box') === box);\
                  root.removeChild(box);\
                  print(document.getElementById('box') === null);\
                  root.appendChild(box);\
                  print(box.textContent);\
                </script>";
    let page = render_scripted(html, "");
    assert_eq!(
        page.script_logs,
        vec![
            "true".to_string(),
            "true".to_string(),
            "true".to_string(),
            "reborn".to_string(),
        ]
    );
    assert_eq!(joined_scripted_text(&page), "reborn");
    assert!(find_box_by_tag(&page.layout, "section").is_some());
}

// 64
#[test]
fn script_append_child_moves_existing_child_to_end() {
    let html = "<div id=\"root\"><span id=\"a\">A</span><span id=\"b\">B</span></div>\
                <script>\
                  const root = document.getElementById('root');\
                  const a = document.getElementById('a');\
                  print(root.appendChild(a) === a);\
                </script>";
    let page = render_scripted(html, "");
    assert_eq!(page.script_logs, vec!["true".to_string()]);
    assert_eq!(joined_scripted_text(&page), "BA");
}

// 65
#[test]
fn script_document_title_reads_title_element_and_updates_page_metadata() {
    let html = "<html><head><title>Seed Title</title></head><body>\
                <p>x</p>\
                <script>\
                  print(document.title);\
                  document.title = 'Updated ' + 1;\
                  print(document.title);\
                </script>\
                <script>document.title = document.title + '!';</script>\
                </body></html>";
    let page = render_scripted(html, "");
    assert_eq!(page.title, "Updated 1!");
    assert_eq!(
        page.script_logs,
        vec!["Seed Title".to_string(), "Updated 1".to_string()]
    );
    assert_eq!(joined_scripted_text(&page), "x");
    assert!(!joined_scripted_text(&page).contains("Seed"));
    assert!(!joined_scripted_text(&page).contains("Updated"));
    assert_eq!(render_scripted("<p>y</p>", "").title, "");
}

// 66
#[test]
fn script_title_text_and_attribute_bounds_fail_closed() {
    let engine_limits = EngineLimits {
        html: HtmlLimits {
            max_text_len: 128,
            max_attr_len: 16,
            ..HtmlLimits::default()
        },
        ..EngineLimits::default()
    };
    let title_html = "<title>ok</title><p>x</p>\
                      <script>document.title = 'x'.repeat(200);</script>";
    match render_page_scripted(title_html, "", &engine_limits, &ScriptLimits::default())
        .expect_err("oversized title must be rejected")
    {
        ScriptRenderError::Script {
            index: 0,
            error: JsError::Host(message),
        } => assert!(message.contains("title"), "{message}"),
        other => panic!("expected title host error, got {other:?}"),
    }

    let text_html = "<p id=\"p\">x</p>\
                     <script>const e = document.createElement('p'); e.textContent = 'y'.repeat(200);</script>";
    match render_page_scripted(text_html, "", &engine_limits, &ScriptLimits::default())
        .expect_err("oversized created text must be rejected")
    {
        ScriptRenderError::Script {
            index: 0,
            error: JsError::Host(message),
        } => assert!(message.contains("text"), "{message}"),
        other => panic!("expected text host error, got {other:?}"),
    }

    let attr_html = "<p id=\"p\">x</p>\
                     <script>const e = document.createElement('p'); e.setAttribute('data-x', 'z'.repeat(40));</script>";
    match render_page_scripted(attr_html, "", &engine_limits, &ScriptLimits::default())
        .expect_err("oversized created attribute must be rejected")
    {
        ScriptRenderError::Script {
            index: 0,
            error: JsError::Host(message),
        } => assert!(message.contains("attribute"), "{message}"),
        other => panic!("expected attribute host error, got {other:?}"),
    }
}

// 67
#[test]
fn script_created_element_count_is_bounded_by_max_nodes() {
    let engine_limits = EngineLimits {
        html: HtmlLimits {
            max_nodes: 3,
            ..HtmlLimits::default()
        },
        ..EngineLimits::default()
    };
    let html = "<div id=\"root\"></div>\
                <script>\
                  const root = document.getElementById('root');\
                  for (let i = 0; i < 5; i++) {\
                    root.appendChild(document.createElement('span'));\
                  }\
                </script>";
    match render_page_scripted(html, "", &engine_limits, &ScriptLimits::default())
        .expect_err("node limit must be enforced for created elements")
    {
        ScriptRenderError::Script {
            index: 0,
            error: JsError::Host(message),
        } => assert!(message.contains("creation"), "{message}"),
        other => panic!("expected node limit host error, got {other:?}"),
    }
}

// 68
#[test]
fn script_append_child_cycles_are_rejected_fail_closed() {
    let self_html = "<div id=\"root\"></div>\
                     <script>const root = document.getElementById('root'); root.appendChild(root);</script>";
    match render_page_scripted(self_html, "", &limits(), &ScriptLimits::default())
        .expect_err("self append must be rejected")
    {
        ScriptRenderError::Script {
            index: 0,
            error: JsError::Host(message),
        } => assert!(message.contains("appendChild"), "{message}"),
        other => panic!("expected append cycle host error, got {other:?}"),
    }

    let cycle_html = "<div id=\"root\"><div id=\"child\"></div></div>\
                      <script>\
                        const root = document.getElementById('root');\
                        const child = document.getElementById('child');\
                        child.appendChild(root);\
                      </script>";
    match render_page_scripted(cycle_html, "", &limits(), &ScriptLimits::default())
        .expect_err("ancestor cycle must be rejected")
    {
        ScriptRenderError::Script {
            index: 0,
            error: JsError::Host(message),
        } => assert!(message.contains("appendChild"), "{message}"),
        other => panic!("expected ancestor cycle host error, got {other:?}"),
    }
}

// 69
#[test]
fn script_remove_child_requires_direct_child() {
    let html = "<div id=\"root\"><div id=\"child\"></div></div>\
                <script>\
                  const root = document.getElementById('root');\
                  const orphan = document.createElement('div');\
                  root.removeChild(orphan);\
                </script>";
    match render_page_scripted(html, "", &limits(), &ScriptLimits::default())
        .expect_err("removing a non-child must be rejected")
    {
        ScriptRenderError::Script {
            index: 0,
            error: JsError::Host(message),
        } => assert!(message.contains("removeChild"), "{message}"),
        other => panic!("expected removeChild host error, got {other:?}"),
    }

    let parent_html = "<div id=\"root\"></div><p id=\"other\"></p>\
                       <script>\
                         const root = document.getElementById('root');\
                         root.removeChild(document.getElementById('other'));\
                       </script>";
    match render_page_scripted(parent_html, "", &limits(), &ScriptLimits::default())
        .expect_err("removing from a non-parent must be rejected")
    {
        ScriptRenderError::Script {
            index: 0,
            error: JsError::Host(_),
        } => {}
        other => panic!("expected removeChild host error, got {other:?}"),
    }
}

// 70
#[test]
fn script_create_element_invalid_tag_is_a_script_error() {
    for source in [
        "document.createElement('')",
        "document.createElement('bad tag')",
        "document.createElement('a/b')",
        "document.createElement('1tag')",
        "document.createElement('a'.repeat(65))",
    ] {
        let html = format!("<p>x</p><script>{source};</script>");
        match render_page_scripted(&html, "", &limits(), &ScriptLimits::default())
            .expect_err("invalid tag must fail closed")
        {
            ScriptRenderError::Script {
                index: 0,
                error: JsError::Type(message),
            } => assert!(message.contains("invalid element tag name"), "{source}: {message}"),
            other => panic!("expected invalid tag TypeError for {source}, got {other:?}"),
        }
    }
}

// 71
#[test]
fn script_created_element_depth_is_bounded_by_max_depth() {
    let engine_limits = EngineLimits {
        html: HtmlLimits {
            max_depth: 3,
            ..HtmlLimits::default()
        },
        ..EngineLimits::default()
    };
    let html = "<div id=\"root\"></div>\
                <script>\
                  let current = document.getElementById('root');\
                  for (let i = 0; i < 5; i++) {\
                    const next = document.createElement('div');\
                    current.appendChild(next);\
                    current = next;\
                  }\
                </script>";
    match render_page_scripted(html, "", &engine_limits, &ScriptLimits::default())
        .expect_err("depth limit must be enforced for created elements")
    {
        ScriptRenderError::Script {
            index: 0,
            error: JsError::Host(message),
        } => assert!(message.contains("appendChild"), "{message}"),
        other => panic!("expected depth limit host error, got {other:?}"),
    }
}

// 72
#[test]
fn script_created_script_element_is_inert_and_hidden() {
    let html = r#"<p id="out">safe</p>
<script>
  const s = document.createElement('script');
  s.textContent = "document.getElementById('out').textContent = 'PWNED'";
  document.getElementById('out').appendChild(s);
</script>"#;
    let page = render_scripted(html, "");
    assert_eq!(page.scripts_executed, 1);
    assert_eq!(joined_scripted_text(&page), "safe");
    assert!(!joined_scripted_text(&page).contains("PWNED"));
    assert!(!page.display_list.commands().iter().any(|c| matches!(
        c,
        Command::DrawText { text, .. } if text.contains("PWNED")
    )));
}

// 73
#[test]
fn script_dom_creation_loop_is_still_bounded_by_step_limit() {
    let html = "<div id=\"root\"></div>\
                <script>\
                  const root = document.getElementById('root');\
                  while (true) { root.appendChild(document.createElement('span')); }\
                </script>";
    let script_limits = ScriptLimits::with_max_steps(600);
    match render_page_scripted(html, "", &limits(), &script_limits)
        .expect_err("creation loop must hit the step limit")
    {
        ScriptRenderError::Script {
            index: 0,
            error: JsError::StepLimit { limit },
        } => assert_eq!(limit, 600),
        other => panic!("expected step limit error, got {other:?}"),
    }
}
