use super::*;

fn fb(width: u32, height: u32) -> Framebuffer {
    Framebuffer::new(width, height).expect("valid test framebuffer")
}

fn count_color(fb: &Framebuffer, color: Color) -> usize {
    fb.pixels().iter().filter(|p| **p == color).count()
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

// ---------------------------------------------------------------------------
// Color and blending
// ---------------------------------------------------------------------------

#[test]
fn color_constructors_and_constants() {
    assert_eq!(Color::rgb(1, 2, 3), Color { r: 1, g: 2, b: 3, a: 255 });
    assert_eq!(Color::rgba(1, 2, 3, 4), Color { r: 1, g: 2, b: 3, a: 4 });
    assert_eq!(Color::TRANSPARENT, Color { r: 0, g: 0, b: 0, a: 0 });
    assert_eq!(Color::WHITE, Color { r: 255, g: 255, b: 255, a: 255 });
    assert_eq!(Color::BLACK, Color { r: 0, g: 0, b: 0, a: 255 });
    assert_eq!(Color::default(), Color::TRANSPARENT);
}

#[test]
fn blend_alpha_zero_is_noop_and_result_opaque() {
    let dst = Color::rgb(10, 20, 30);
    let src = Color::rgba(200, 100, 50, 0);
    assert_eq!(src.blend_over(dst), Color::rgb(10, 20, 30));
    // Destination alpha is not preserved; the framebuffer model is opaque RGB.
    let dst_with_alpha = Color::rgba(10, 20, 30, 7);
    assert_eq!(src.blend_over(dst_with_alpha), Color::rgb(10, 20, 30));
}

#[test]
fn blend_full_alpha_replaces_destination() {
    let src = Color::rgba(200, 100, 50, 255);
    assert_eq!(src.blend_over(Color::BLACK), Color::rgb(200, 100, 50));
    assert_eq!(src.blend_over(Color::WHITE), Color::rgb(200, 100, 50));
}

#[test]
fn blend_half_alpha_over_black_exact() {
    assert_eq!(
        Color::rgba(255, 255, 255, 128).blend_over(Color::BLACK),
        Color::rgb(128, 128, 128)
    );
    assert_eq!(
        Color::rgba(255, 0, 0, 128).blend_over(Color::BLACK),
        Color::rgb(128, 0, 0)
    );
    assert_eq!(
        Color::rgba(0, 255, 0, 128).blend_over(Color::BLACK),
        Color::rgb(0, 128, 0)
    );
}

#[test]
fn blend_half_alpha_over_white_exact() {
    assert_eq!(
        Color::rgba(0, 0, 0, 128).blend_over(Color::WHITE),
        Color::rgb(127, 127, 127)
    );
    assert_eq!(
        Color::rgba(255, 255, 255, 128).blend_over(Color::WHITE),
        Color::rgb(255, 255, 255)
    );
    assert_eq!(
        Color::rgba(255, 0, 0, 128).blend_over(Color::WHITE),
        Color::rgb(255, 127, 127)
    );
}

#[test]
fn blend_quarter_alpha_rounding_exact() {
    // (255*64 + 127) / 255 = 64; (255*191 + 127) / 255 = 191.
    assert_eq!(
        Color::rgba(255, 255, 255, 64).blend_over(Color::BLACK),
        Color::rgb(64, 64, 64)
    );
    assert_eq!(
        Color::rgba(0, 0, 0, 64).blend_over(Color::WHITE),
        Color::rgb(191, 191, 191)
    );
    // Arbitrary mid-tone exact arithmetic.
    // (100*200 + 50*55 + 127) / 255 = (20000 + 2750 + 127)/255 = 89.
    assert_eq!(
        Color::rgba(100, 100, 100, 200).blend_over(Color::rgb(50, 50, 50)),
        Color::rgb(89, 89, 89)
    );
}

#[test]
fn blend_alpha_one_mostly_destination() {
    // (255*1 + 0*254 + 127) / 255 = 1 (rounded up).
    assert_eq!(
        Color::rgba(255, 255, 255, 1).blend_over(Color::BLACK),
        Color::rgb(1, 1, 1)
    );
    // (0*1 + 255*254 + 127) / 255 = 254.
    assert_eq!(
        Color::rgba(0, 0, 0, 1).blend_over(Color::WHITE),
        Color::rgb(254, 254, 254)
    );
}

// ---------------------------------------------------------------------------
// Rect
// ---------------------------------------------------------------------------

#[test]
fn rect_empty_detection() {
    assert!(Rect::new(0, 0, 0, 10).is_empty());
    assert!(Rect::new(0, 0, 10, 0).is_empty());
    assert!(Rect::new(0, 0, -1, 10).is_empty());
    assert!(Rect::new(0, 0, 10, -5).is_empty());
    assert!(Rect::default().is_empty());
    assert!(!Rect::new(-5, -5, 1, 1).is_empty());
}

#[test]
fn rect_right_bottom_saturate() {
    let r = Rect::new(i32::MAX - 3, i32::MAX - 4, 100, 100);
    assert_eq!(r.right(), i32::MAX);
    assert_eq!(r.bottom(), i32::MAX);
    let normal = Rect::new(3, 4, 5, 6);
    assert_eq!(normal.right(), 8);
    assert_eq!(normal.bottom(), 10);
}

#[test]
fn rect_intersection_basic_and_touching() {
    let a = Rect::new(0, 0, 10, 10);
    let b = Rect::new(5, 5, 10, 10);
    assert_eq!(a.intersection(&b), Some(Rect::new(5, 5, 5, 5)));
    let c = Rect::new(10, 0, 5, 5);
    assert_eq!(a.intersection(&c), None, "touching edges are not overlapping");
    let d = Rect::new(-5, -5, 3, 3);
    assert_eq!(a.intersection(&d), None);
    let contained = Rect::new(2, 2, 3, 3);
    assert_eq!(a.intersection(&contained), Some(contained));
}

#[test]
fn rect_intersection_empty_inputs() {
    let a = Rect::new(0, 0, 10, 10);
    assert_eq!(a.intersection(&Rect::new(0, 0, 0, 5)), None);
    assert_eq!(Rect::new(0, 0, -3, 5).intersection(&a), None);
}

#[test]
fn rect_intersection_extreme_coordinates_no_overflow() {
    let a = Rect::new(i32::MIN, i32::MIN, i32::MAX, i32::MAX);
    let b = Rect::new(-5, -5, 10, 10);
    // `a` spans [i32::MIN, -1) on both axes, so the overlap is [-5, -1).
    assert_eq!(a.intersection(&b), Some(Rect::new(-5, -5, 4, 4)));
    let huge = Rect::new(-100, -100, i32::MAX, i32::MAX);
    let small = Rect::new(0, 0, 4, 4);
    assert_eq!(huge.intersection(&small), Some(small));
}

#[test]
fn rect_contains_points() {
    let r = Rect::new(2, 3, 4, 5);
    assert!(r.contains(2, 3));
    assert!(r.contains(5, 7));
    assert!(!r.contains(6, 7));
    assert!(!r.contains(5, 8));
    assert!(!r.contains(1, 3));
    assert!(!r.contains(2, 2));
    assert!(!Rect::new(0, 0, 0, 0).contains(0, 0));
    let wide = Rect::new(i32::MAX - 1, 0, 2, 1);
    assert!(wide.contains(i32::MAX, 0));
    assert!(!wide.contains(i32::MIN, 0));
}

// ---------------------------------------------------------------------------
// Framebuffer
// ---------------------------------------------------------------------------

#[test]
fn framebuffer_new_rejects_zero_and_negative_like_values() {
    assert_eq!(Framebuffer::new(0, 10).unwrap_err(), FramebufferError::ZeroDimension);
    assert_eq!(Framebuffer::new(10, 0).unwrap_err(), FramebufferError::ZeroDimension);
    assert_eq!(Framebuffer::new(0, 0).unwrap_err(), FramebufferError::ZeroDimension);
}

#[test]
fn framebuffer_new_rejects_oversized_dimensions_without_allocating() {
    assert_eq!(
        Framebuffer::new(8193, 1).unwrap_err(),
        FramebufferError::DimensionTooLarge
    );
    assert_eq!(
        Framebuffer::new(1, 8193).unwrap_err(),
        FramebufferError::DimensionTooLarge
    );
    assert_eq!(
        Framebuffer::new(u32::MAX, u32::MAX).unwrap_err(),
        FramebufferError::DimensionTooLarge
    );
    assert_eq!(
        Framebuffer::new(u32::MAX, 1).unwrap_err(),
        FramebufferError::DimensionTooLarge
    );
}

#[test]
fn framebuffer_error_messages_and_std_error() {
    let err = Framebuffer::new(0, 1).unwrap_err();
    assert!(!err.to_string().is_empty());
    let _: &dyn std::error::Error = &err;
    assert_ne!(err, FramebufferError::AllocationFailed);
}

#[test]
fn framebuffer_new_starts_black_and_dimensions() {
    let f = fb(3, 2);
    assert_eq!(f.width(), 3);
    assert_eq!(f.height(), 2);
    assert_eq!(f.pixels().len(), 6);
    assert!(f.pixels().iter().all(|p| *p == Color::BLACK));
}

#[test]
fn framebuffer_fill_normalizes_alpha_to_opaque() {
    let mut f = fb(2, 2);
    f.fill(Color::rgba(10, 20, 30, 0));
    assert!(f.pixels().iter().all(|p| *p == Color::rgb(10, 20, 30)));
    f.fill(Color::rgba(1, 2, 3, 128));
    assert!(f.pixels().iter().all(|p| *p == Color::rgb(1, 2, 3)));
}

#[test]
fn framebuffer_set_get_pixel_roundtrip_and_bounds() {
    let mut f = fb(4, 3);
    f.set_pixel(0, 0, Color::rgb(255, 0, 0));
    f.set_pixel(3, 2, Color::rgb(0, 255, 0));
    assert_eq!(f.get_pixel(0, 0), Some(Color::rgb(255, 0, 0)));
    assert_eq!(f.get_pixel(3, 2), Some(Color::rgb(0, 255, 0)));
    assert_eq!(f.get_pixel(4, 2), None);
    assert_eq!(f.get_pixel(0, 3), None);
    assert_eq!(f.get_pixel(-1, 0), None);
    assert_eq!(f.get_pixel(0, -1), None);
    assert_eq!(f.get_pixel(i32::MIN, i32::MIN), None);
    assert_eq!(f.get_pixel(i32::MAX, i32::MAX), None);
}

#[test]
fn framebuffer_out_of_bounds_writes_are_ignored() {
    let mut f = fb(2, 2);
    f.fill(Color::BLACK);
    for (x, y) in [(-1, 0), (0, -1), (2, 0), (0, 2), (100, 100), (i32::MIN, 0), (i32::MAX, 0)] {
        f.set_pixel(x, y, Color::WHITE);
    }
    assert!(f.pixels().iter().all(|p| *p == Color::BLACK));
}

#[test]
fn framebuffer_set_pixel_forces_opaque_alpha() {
    let mut f = fb(1, 1);
    f.set_pixel(0, 0, Color::rgba(9, 8, 7, 0));
    assert_eq!(f.get_pixel(0, 0), Some(Color::rgb(9, 8, 7)));
    f.set_pixel(0, 0, Color::rgba(9, 8, 7, 12));
    assert_eq!(f.get_pixel(0, 0), Some(Color::rgb(9, 8, 7)));
}

#[test]
fn framebuffer_fill_rect_basic_and_empty() {
    let mut f = fb(5, 5);
    f.fill_rect(Rect::new(1, 1, 3, 2), Color::rgb(10, 20, 30));
    assert_eq!(count_color(&f, Color::rgb(10, 20, 30)), 6);
    assert_eq!(f.get_pixel(1, 1), Some(Color::rgb(10, 20, 30)));
    assert_eq!(f.get_pixel(3, 2), Some(Color::rgb(10, 20, 30)));
    assert_eq!(f.get_pixel(0, 1), Some(Color::BLACK));
    assert_eq!(f.get_pixel(4, 2), Some(Color::BLACK));

    let before = f.clone();
    f.fill_rect(Rect::new(0, 0, 0, 5), Color::WHITE);
    f.fill_rect(Rect::new(0, 0, -2, 5), Color::WHITE);
    f.fill_rect(Rect::new(0, 0, 5, 0), Color::WHITE);
    assert_eq!(f, before);
}

#[test]
fn framebuffer_fill_rect_clips_on_all_edges_and_extremes() {
    let mut f = fb(4, 4);
    // Negative origin: rect spans [-3, 4), so all 16 framebuffer pixels lie
    // inside it.
    f.fill_rect(Rect::new(-3, -3, 7, 7), Color::WHITE);
    assert_eq!(count_color(&f, Color::WHITE), 16);
    assert_eq!(f.get_pixel(0, 0), Some(Color::WHITE));
    assert_eq!(f.get_pixel(3, 3), Some(Color::WHITE));

    // Completely outside rectangles.
    let mut g = fb(4, 4);
    g.fill_rect(Rect::new(-10, 0, 5, 4), Color::WHITE);
    g.fill_rect(Rect::new(4, 0, 5, 4), Color::WHITE);
    g.fill_rect(Rect::new(0, 4, 4, 5), Color::WHITE);
    g.fill_rect(Rect::new(0, -5, 4, 5), Color::WHITE);
    assert_eq!(count_color(&g, Color::WHITE), 0);

    // Huge rectangles with saturated edges are clipped safely.
    let mut h = fb(4, 4);
    h.fill_rect(Rect::new(-10, -10, i32::MAX, i32::MAX), Color::WHITE);
    assert_eq!(count_color(&h, Color::WHITE), 16);
    // [i32::MIN, i32::MIN + i32::MAX) ends at -1 on both axes, so it misses
    // the framebuffer entirely.
    let mut h2 = fb(4, 4);
    h2.fill_rect(Rect::new(i32::MIN, i32::MIN, i32::MAX, i32::MAX), Color::WHITE);
    assert_eq!(count_color(&h2, Color::WHITE), 0);
    let mut k = fb(4, 4);
    k.fill_rect(Rect::new(i32::MAX - 2, i32::MAX - 2, i32::MAX, i32::MAX), Color::WHITE);
    assert_eq!(count_color(&k, Color::WHITE), 0);
    let mut m = fb(4, 4);
    m.fill_rect(Rect::new(-2, -2, 3, 3), Color::WHITE);
    assert_eq!(m.get_pixel(0, 0), Some(Color::WHITE));
    assert_eq!(count_color(&m, Color::WHITE), 1);
}

#[test]
fn framebuffer_fill_rect_transparent_is_noop() {
    let mut f = fb(3, 3);
    f.fill_rect(Rect::new(0, 0, 3, 3), Color::WHITE);
    let before = f.clone();
    f.fill_rect(Rect::new(0, 0, 3, 3), Color::TRANSPARENT);
    f.fill_rect(Rect::new(1, 1, 1, 1), Color::rgba(255, 0, 0, 0));
    assert_eq!(f, before);
}

#[test]
fn framebuffer_fill_rect_blends_exact_values() {
    let mut f = fb(2, 1);
    f.fill(Color::BLACK);
    f.fill_rect(Rect::new(0, 0, 1, 1), Color::rgba(255, 255, 255, 128));
    f.fill_rect(Rect::new(1, 0, 1, 1), Color::rgba(255, 0, 0, 128));
    assert_eq!(f.get_pixel(0, 0), Some(Color::rgb(128, 128, 128)));
    assert_eq!(f.get_pixel(1, 0), Some(Color::rgb(128, 0, 0)));

    // Blend over a non-black destination and verify alpha result is 255.
    let mut g = fb(1, 1);
    g.fill(Color::WHITE);
    g.fill_rect(Rect::new(0, 0, 1, 1), Color::rgba(0, 0, 0, 128));
    let px = g.get_pixel(0, 0).unwrap();
    assert_eq!(px, Color::rgb(127, 127, 127));
    assert_eq!(px.a, 255);
}

#[test]
fn framebuffer_fill_rect_single_pixel_clipping() {
    let mut f = fb(4, 1);
    f.fill_rect(Rect::new(2, 0, 1, 1), Color::rgb(1, 2, 3));
    assert_eq!(f.get_pixel(0, 0), Some(Color::BLACK));
    assert_eq!(f.get_pixel(1, 0), Some(Color::BLACK));
    assert_eq!(f.get_pixel(2, 0), Some(Color::rgb(1, 2, 3)));
    assert_eq!(f.get_pixel(3, 0), Some(Color::BLACK));
}

// ---------------------------------------------------------------------------
// PPM
// ---------------------------------------------------------------------------

#[test]
fn ppm_header_and_length_for_black_image() {
    let f = fb(2, 3);
    let ppm = f.to_ppm();
    let header = b"P6\n2 3\n255\n";
    assert_eq!(&ppm[..header.len()], header);
    assert_eq!(ppm.len(), header.len() + 2 * 3 * 3);
    assert!(ppm[header.len()..].iter().all(|b| *b == 0));
}

#[test]
fn ppm_pixel_bytes_are_rgb_without_alpha() {
    let mut f = fb(2, 1);
    f.set_pixel(0, 0, Color::rgba(10, 20, 30, 7));
    f.set_pixel(1, 0, Color::rgb(255, 128, 0));
    let ppm = f.to_ppm();
    let header = b"P6\n2 1\n255\n";
    assert_eq!(&ppm[..header.len()], header);
    assert_eq!(&ppm[header.len()..], &[10, 20, 30, 255, 128, 0]);
}

#[test]
fn ppm_header_for_wide_image_and_byte_at_end() {
    let mut f = fb(17, 3);
    f.set_pixel(16, 2, Color::rgb(1, 2, 3));
    let ppm = f.to_ppm();
    let header = b"P6\n17 3\n255\n";
    assert_eq!(&ppm[..header.len()], header);
    assert_eq!(ppm.len(), header.len() + 17 * 3 * 3);
    let tail = &ppm[ppm.len() - 3..];
    assert_eq!(tail, &[1, 2, 3]);
}

// ---------------------------------------------------------------------------
// Font and text
// ---------------------------------------------------------------------------

#[test]
fn font_table_has_95_glyphs_and_known_patterns() {
    assert_eq!(GLYPHS.len(), 95);
    assert_eq!(FONT_FIRST, 0x20);
    assert_eq!(FONT_LAST, 0x7E);
    assert_eq!(FONT_WIDTH, 5);
    assert_eq!(FONT_HEIGHT, 7);
    assert_eq!(FONT_SPACING, 1);
    // Column-major, bit 0 = top row.
    assert_eq!(glyph_for('A'), &[0x7E, 0x11, 0x11, 0x11, 0x7E]);
    assert_eq!(glyph_for(' '), &[0x00, 0x00, 0x00, 0x00, 0x00]);
    assert_eq!(glyph_for('~'), &[0x10, 0x08, 0x08, 0x10, 0x08]);
    assert_eq!(glyph_for('!'), &[0x00, 0x00, 0x5F, 0x00, 0x00]);
}

#[test]
fn font_lookup_boundaries_and_replacement() {
    assert_eq!(glyph_for('\u{20}'), &GLYPHS[0]);
    assert_eq!(glyph_for('\u{7E}'), &GLYPHS[94]);
    assert_eq!(glyph_for('?'), &GLYPHS[0x3F - 0x20]);
    // Unsupported characters map to the hollow box replacement glyph.
    let box_glyph = glyph_for(REPLACEMENT_CHAR);
    assert_eq!(box_glyph, &[0x7F, 0x41, 0x41, 0x41, 0x7F]);
    for ch in ['\u{00}', '\n', '\u{1F}', '\u{7F}', 'Ω', '😀', '中'] {
        assert_eq!(glyph_for(ch), box_glyph, "char U+{:04X}", ch as u32);
    }
    // Latin-1 accented letters and selected symbols have dedicated glyphs.
    for ch in [
        'é', 'è', 'ê', 'ë', 'à', 'ç', 'ñ', 'ü', 'ß', '£', '¥', '©', '®', '°', '±', '×', '÷',
        '€', '—', '–', '“', '”', '‘', '’', '…', '•',
    ] {
        assert_ne!(glyph_for(ch), box_glyph, "char U+{:04X}", ch as u32);
    }
    assert_ne!(glyph_for('é'), glyph_for('e'));
    assert_ne!(glyph_for('ü'), glyph_for('u'));
    // Space-like Latin-1 no-break space still draws nothing.
    assert_eq!(glyph_for('\u{00A0}'), &[0, 0, 0, 0, 0]);
    assert_eq!(char_width('A', 1), 5);
    assert_eq!(char_width('é', 2), 10);
    assert_eq!(char_width('A', 0), 0);
    assert_eq!(char_width('A', u32::MAX), i32::MAX);
}

#[test]
fn text_width_formula_and_scale() {
    assert_eq!(text_width("", 1), 0);
    assert_eq!(text_width("", 100), 0);
    assert_eq!(text_width("A", 0), 0);
    assert_eq!(text_width("A", 1), 5);
    assert_eq!(text_width("AB", 1), 11);
    assert_eq!(text_width("ABC", 1), 17);
    assert_eq!(text_width("A", 2), 10);
    assert_eq!(text_width("AB", 3), 33);
    assert_eq!(text_width("hello", 1), 29);
}

#[test]
fn text_width_saturates_and_counts_unicode_scalars() {
    assert_eq!(text_width("A", u32::MAX), i32::MAX);
    assert_eq!(text_width("éé", 1), 11, "two Latin-1 glyph cells");
    assert_eq!(text_width("A😀B", 1), 17, "emoji is one scalar = one cell");
    let long = "A".repeat(10_000);
    assert_eq!(text_width(&long, 1), 59_999);
    assert_eq!(text_width(&long, u32::MAX), i32::MAX);
}

#[test]
fn draw_text_glyph_a_exact_pixels_scale_one() {
    let mut f = fb(5, 7);
    draw_text(&mut f, 0, 0, "A", Color::WHITE, 1);
    let a = [0x7Eu8, 0x11, 0x11, 0x11, 0x7E];
    for (col, bits) in a.iter().enumerate() {
        for row in 0..7 {
            let expected = if (bits >> row) & 1 != 0 { Color::WHITE } else { Color::BLACK };
            assert_eq!(
                f.get_pixel(col as i32, row as i32),
                Some(expected),
                "col {col} row {row}"
            );
        }
    }
    // Spot checks against the ASCII-art shape.
    assert_eq!(f.get_pixel(1, 0), Some(Color::WHITE)); // top bar
    assert_eq!(f.get_pixel(0, 0), Some(Color::BLACK));
    assert_eq!(f.get_pixel(0, 1), Some(Color::WHITE)); // left leg
    assert_eq!(f.get_pixel(4, 1), Some(Color::WHITE)); // right leg
    assert_eq!(f.get_pixel(2, 4), Some(Color::WHITE)); // crossbar
    assert_eq!(f.get_pixel(0, 6), Some(Color::WHITE)); // bottom of leg
}

#[test]
fn draw_text_space_draws_nothing() {
    let mut f = fb(10, 10);
    f.fill(Color::BLACK);
    draw_text(&mut f, 0, 0, " ", Color::WHITE, 1);
    draw_text(&mut f, 0, 0, "   ", Color::WHITE, 2);
    assert!(f.pixels().iter().all(|p| *p == Color::BLACK));
}

#[test]
fn draw_text_scale_two_nearest_neighbor() {
    let mut f = fb(10, 14);
    draw_text(&mut f, 0, 0, "A", Color::WHITE, 2);
    // Every logical glyph pixel becomes a 2x2 block.
    let a = [0x7Eu8, 0x11, 0x11, 0x11, 0x7E];
    for (col, bits) in a.iter().enumerate() {
        for row in 0..7 {
            let expected = if (bits >> row) & 1 != 0 { Color::WHITE } else { Color::BLACK };
            for dy in 0..2 {
                for dx in 0..2 {
                    let x = col as i32 * 2 + dx;
                    let y = row as i32 * 2 + dy;
                    assert_eq!(f.get_pixel(x, y), Some(expected), "x {x} y {y}");
                }
            }
        }
    }
    assert_eq!(count_color(&f, Color::WHITE), {
        let mut total = 0;
        for bits in a {
            total += bits.count_ones() * 4;
        }
        total as usize
    });
}

#[test]
fn draw_text_scale_zero_is_noop() {
    let mut f = fb(8, 8);
    draw_text(&mut f, 0, 0, "A", Color::WHITE, 0);
    draw_text(&mut f, -10, -10, "Hello, world!", Color::WHITE, 0);
    assert!(f.pixels().iter().all(|p| *p == Color::BLACK));
}

#[test]
fn draw_text_advances_by_six_scaled_pixels() {
    let mut f = fb(11, 7);
    draw_text(&mut f, 0, 0, "AA", Color::WHITE, 1);
    // First glyph occupies columns 0..5, column 5 is spacing, second glyph
    // starts at column 6.
    for row in 0..7 {
        assert_eq!(f.get_pixel(5, row), Some(Color::BLACK), "spacing column");
    }
    assert_eq!(f.get_pixel(6, 0), Some(Color::BLACK)); // glyph A col 0 row 0 off
    assert_eq!(f.get_pixel(7, 0), Some(Color::WHITE)); // second A col 1 row 0 on
    assert_eq!(f.get_pixel(10, 0), Some(Color::BLACK)); // second A col 4 row 0 off
    assert_eq!(f.get_pixel(6, 1), Some(Color::WHITE)); // second A col 0 row 1 on
    assert_eq!(f.get_pixel(10, 1), Some(Color::WHITE)); // second A col 4 row 1 on
}

#[test]
fn draw_text_clips_to_framebuffer_with_negative_origin() {
    let mut f = fb(8, 8);
    // 'A' drawn at (-1, -1): glyph pixel (gx, gy) appears at (gx-1, gy-1).
    draw_text(&mut f, -1, -1, "A", Color::WHITE, 1);
    let a = [0x7Eu8, 0x11, 0x11, 0x11, 0x7E];
    let mut g = fb(8, 8);
    draw_text(&mut g, -1, -1, "A", Color::WHITE, 1);
    for py in 0..8i32 {
        for px in 0..8i32 {
            let gx = px + 1;
            let gy = py + 1;
            let expected = if gx < 5 && gy < 7 && (a[gx as usize] >> gy) & 1 != 0 {
                Color::WHITE
            } else {
                Color::BLACK
            };
            assert_eq!(g.get_pixel(px, py), Some(expected), "px {px} py {py}");
        }
    }
    // Spot checks: (0,0) maps to glyph (1,1) = off; (3,0) maps to glyph
    // (4,1) = on (right leg); (4,0) maps to glyph column 5 = off.
    assert_eq!(f.get_pixel(0, 0), Some(Color::BLACK));
    assert_eq!(f.get_pixel(3, 0), Some(Color::WHITE));
    assert_eq!(f.get_pixel(4, 0), Some(Color::BLACK));
    // Bottom-right of the 8x8 framebuffer is well past the 5x7 glyph.
    assert_eq!(f.get_pixel(7, 7), Some(Color::BLACK));
}

#[test]
fn draw_text_clips_off_right_and_bottom_edges() {
    let mut f = fb(6, 5);
    draw_text(&mut f, 4, 3, "A", Color::WHITE, 1);
    // Only glyph columns 0..2 and rows 0..2 can land inside the framebuffer.
    // Glyph A: col0 row0 off, col1 row0 on, col0 row1 on.
    assert_eq!(f.get_pixel(4, 3), Some(Color::BLACK));
    assert_eq!(f.get_pixel(5, 3), Some(Color::WHITE));
    assert_eq!(f.get_pixel(4, 4), Some(Color::WHITE));
    assert_eq!(f.get_pixel(5, 4), Some(Color::BLACK)); // col1 row1 off
    assert_eq!(count_color(&f, Color::WHITE), 2);
}

#[test]
fn draw_text_non_ascii_renders_extended_and_replacement_glyphs() {
    // 'é' uses its own accented glyph, not the ASCII '?' glyph.
    let mut a = fb(5, 7);
    let mut b = fb(5, 7);
    draw_text(&mut a, 0, 0, "é", Color::WHITE, 1);
    draw_text(&mut b, 0, 0, "?", Color::WHITE, 1);
    assert_ne!(a, b);
    assert!(count_color(&a, Color::WHITE) > 0);

    // Unsupported characters render the hollow replacement box glyph.
    let mut boxed = fb(5, 7);
    draw_text(&mut boxed, 0, 0, "\u{FFFD}", Color::WHITE, 1);
    let mut omega = fb(5, 7);
    draw_text(&mut omega, 0, 0, "Ω", Color::WHITE, 1);
    assert_eq!(omega, boxed);
    assert_eq!(
        (0..5)
            .map(|col| {
                (0..7).fold(0u8, |bits, row| {
                    if boxed.get_pixel(col, row) == Some(Color::WHITE) {
                        bits | (1 << row)
                    } else {
                        bits
                    }
                })
            })
            .collect::<Vec<u8>>(),
        vec![0x7F, 0x41, 0x41, 0x41, 0x7F]
    );

    // Every character consumes one 6-pixel advance cell like ASCII.
    let mut c = fb(17, 7);
    draw_text(&mut c, 0, 0, "é😀€", Color::WHITE, 1);
    let mut d = fb(17, 7);
    draw_text(&mut d, 0, 0, "é\u{FFFD}€", Color::WHITE, 1);
    assert_eq!(c, d);

    // Control characters render the replacement box, not a newline.
    let mut e = fb(11, 7);
    draw_text(&mut e, 0, 0, "A\n", Color::WHITE, 1);
    let mut g = fb(11, 7);
    draw_text(&mut g, 0, 0, "A\u{FFFD}", Color::WHITE, 1);
    assert_eq!(e, g);
}

#[test]
fn draw_text_alpha_blends_and_transparent_is_noop() {
    let mut f = fb(5, 7);
    f.fill(Color::BLACK);
    draw_text(&mut f, 0, 0, "A", Color::rgba(255, 255, 255, 128), 1);
    let a = [0x7Eu8, 0x11, 0x11, 0x11, 0x7E];
    for (col, bits) in a.iter().enumerate() {
        for row in 0..7 {
            let expected = if (bits >> row) & 1 != 0 {
                Color::rgb(128, 128, 128)
            } else {
                Color::BLACK
            };
            assert_eq!(f.get_pixel(col as i32, row as i32), Some(expected));
        }
    }

    let mut g = fb(5, 7);
    draw_text(&mut g, 0, 0, "A", Color::rgba(255, 255, 255, 0), 1);
    assert_eq!(g, fb(5, 7));
    draw_text(&mut g, 0, 0, "", Color::WHITE, 1);
    assert_eq!(g, fb(5, 7));
}

#[test]
fn draw_text_extreme_positions_and_scales_are_safe() {
    let mut f = fb(16, 16);
    // Huge coordinates: cursor arithmetic stays saturating/checked.
    draw_text(&mut f, i32::MAX, i32::MAX, "A", Color::WHITE, 1);
    draw_text(&mut f, i32::MIN, i32::MIN, "A", Color::WHITE, u32::MAX);
    draw_text(&mut f, i32::MAX - 1, 0, "overflow", Color::WHITE, u32::MAX);
    draw_text(&mut f, 0, i32::MIN, "text", Color::WHITE, 2);
    assert!(f.pixels().iter().all(|p| *p == Color::BLACK));

    // Huge scale starting at origin: only the first logical column/row of
    // the first glyph can fall inside the small framebuffer. 'T' has its
    // top-left logical pixel set, so the visible corner fills.
    let mut g = fb(4, 4);
    draw_text(&mut g, 0, 0, "T", Color::WHITE, u32::MAX);
    assert!(g.pixels().iter().all(|p| *p == Color::WHITE));

    // 'A' has its top-left logical pixel clear, so the same corner stays
    // black for a huge scale.
    let mut h = fb(4, 4);
    draw_text(&mut h, 0, 0, "A", Color::WHITE, u32::MAX);
    assert!(h.pixels().iter().all(|p| *p == Color::BLACK));
}

#[test]
fn draw_text_long_string_with_huge_scale_breaks_early() {
    let mut f = fb(8, 8);
    let text = "A".repeat(200_000);
    draw_text(&mut f, -100, 0, &text, Color::WHITE, u32::MAX);
    // No panic; cursor advances far past the clip and stops.
    assert_eq!(f.pixels().len(), 64);
}

// ---------------------------------------------------------------------------
// DisplayList
// ---------------------------------------------------------------------------

#[test]
fn empty_display_list_leaves_framebuffer_unchanged() {
    let mut f = fb(4, 3);
    f.set_pixel(1, 1, Color::rgb(9, 9, 9));
    let before = f.clone();
    let list = DisplayList::new();
    assert!(list.is_empty());
    assert_eq!(list.len(), 0);
    list.render(&mut f);
    assert_eq!(f, before);
}

#[test]
fn display_list_draw_order_later_commands_win() {
    let mut f = fb(4, 4);
    let mut list = DisplayList::new();
    list.fill_rect(Rect::new(0, 0, 4, 4), Color::rgb(255, 0, 0));
    list.fill_rect(Rect::new(1, 1, 2, 2), Color::rgb(0, 255, 0));
    list.fill_rect(Rect::new(2, 2, 1, 1), Color::rgb(0, 0, 255));
    list.render(&mut f);
    assert_eq!(f.get_pixel(0, 0), Some(Color::rgb(255, 0, 0)));
    assert_eq!(f.get_pixel(1, 1), Some(Color::rgb(0, 255, 0)));
    assert_eq!(f.get_pixel(2, 2), Some(Color::rgb(0, 0, 255)));
    assert_eq!(f.get_pixel(3, 3), Some(Color::rgb(255, 0, 0)));
    assert_eq!(count_color(&f, Color::rgb(0, 255, 0)), 3);
}

#[test]
fn display_list_stroke_rect_border_is_inside_bounds() {
    let mut f = fb(8, 8);
    let mut list = DisplayList::new();
    // Background white, then stroke a 5x4 rect at (1,1) in black with width 1.
    list.fill_rect(Rect::new(0, 0, 8, 8), Color::WHITE);
    list.stroke_rect(Rect::new(1, 1, 5, 4), Color::BLACK, 1);
    list.render(&mut f);
    // Border lies on x=1, x=5 and y=1, y=4; outside and interior stay white.
    for y in 0..8 {
        for x in 0..8 {
            let border = (x == 1 || x == 5) && (1..=4).contains(&y)
                || (y == 1 || y == 4) && (1..=5).contains(&x);
            let expected = if border { Color::BLACK } else { Color::WHITE };
            assert_eq!(f.get_pixel(x, y), Some(expected), "x {x} y {y}");
        }
    }
    assert_eq!(count_color(&f, Color::BLACK), 5 * 2 + (4 - 2) * 2);
}

#[test]
fn display_list_stroke_rect_thickness_and_fully_filled_case() {
    let mut f = fb(10, 8);
    let mut list = DisplayList::new();
    list.stroke_rect(Rect::new(2, 1, 6, 5), Color::WHITE, 2);
    list.render(&mut f);
    for y in 1..6 {
        for x in 2..8 {
            let edge = x < 4 || x >= 6 || y < 3 || y >= 4;
            let expected = if edge { Color::WHITE } else { Color::BLACK };
            assert_eq!(f.get_pixel(x, y), Some(expected), "x {x} y {y}");
        }
    }
    assert_eq!(count_color(&f, Color::WHITE), 6 * 5 - 2 * 1);

    // Thickness at least the smaller dimension fills the whole rectangle,
    // without drawing outside it.
    let mut g = fb(8, 8);
    let mut list2 = DisplayList::new();
    list2.stroke_rect(Rect::new(1, 1, 5, 4), Color::WHITE, 100);
    list2.render(&mut g);
    assert_eq!(count_color(&g, Color::WHITE), 20);
    for y in 0..8 {
        for x in 0..8 {
            let inside = (1..6).contains(&x) && (1..5).contains(&y);
            assert_eq!(g.get_pixel(x, y) == Some(Color::WHITE), inside);
        }
    }
}

#[test]
fn display_list_stroke_rect_non_positive_width_or_rect_is_noop() {
    let mut f = fb(6, 6);
    let mut list = DisplayList::new();
    list.stroke_rect(Rect::new(1, 1, 4, 4), Color::WHITE, 0);
    list.stroke_rect(Rect::new(1, 1, 4, 4), Color::WHITE, -3);
    list.stroke_rect(Rect::new(1, 1, 0, 4), Color::WHITE, 2);
    list.stroke_rect(Rect::new(1, 1, 4, -1), Color::WHITE, 2);
    list.render(&mut f);
    assert!(f.pixels().iter().all(|p| *p == Color::BLACK));
}

#[test]
fn display_list_stroke_rect_semi_transparent_blends_each_pixel_once() {
    let mut f = fb(5, 5);
    let mut list = DisplayList::new();
    list.stroke_rect(Rect::new(0, 0, 5, 5), Color::rgba(255, 255, 255, 128), 1);
    list.render(&mut f);
    // Border pixel including corners must be 128, not a double-blended 191.
    assert_eq!(f.get_pixel(0, 0), Some(Color::rgb(128, 128, 128)));
    assert_eq!(f.get_pixel(4, 4), Some(Color::rgb(128, 128, 128)));
    assert_eq!(f.get_pixel(2, 0), Some(Color::rgb(128, 128, 128)));
    assert_eq!(f.get_pixel(0, 2), Some(Color::rgb(128, 128, 128)));
    assert_eq!(f.get_pixel(2, 2), Some(Color::BLACK));
    assert_eq!(count_color(&f, Color::rgb(128, 128, 128)), 16);
}

#[test]
fn display_list_stroke_rect_thick_alpha_covers_rect_once() {
    let mut f = fb(4, 4);
    let mut list = DisplayList::new();
    list.stroke_rect(Rect::new(0, 0, 4, 4), Color::rgba(255, 255, 255, 128), 10);
    list.render(&mut f);
    assert!(f.pixels().iter().all(|p| *p == Color::rgb(128, 128, 128)));
}

#[test]
fn clip_stack_intersection_and_pop_restore() {
    let mut f = fb(10, 10);
    let mut list = DisplayList::new();
    list.fill_rect(Rect::new(0, 0, 10, 10), Color::rgb(255, 0, 0));
    list.push_clip(Rect::new(2, 2, 4, 4));
    list.fill_rect(Rect::new(0, 0, 10, 10), Color::rgb(0, 255, 0));
    list.pop_clip();
    list.fill_rect(Rect::new(0, 0, 2, 2), Color::rgb(0, 0, 255));
    list.render(&mut f);
    assert_eq!(f.get_pixel(0, 0), Some(Color::rgb(0, 0, 255)));
    assert_eq!(f.get_pixel(1, 1), Some(Color::rgb(0, 0, 255)));
    assert_eq!(f.get_pixel(2, 1), Some(Color::rgb(255, 0, 0)));
    assert_eq!(f.get_pixel(2, 2), Some(Color::rgb(0, 255, 0)));
    assert_eq!(f.get_pixel(5, 5), Some(Color::rgb(0, 255, 0)));
    assert_eq!(f.get_pixel(6, 6), Some(Color::rgb(255, 0, 0)));
    assert_eq!(count_color(&f, Color::rgb(0, 255, 0)), 16);
}

#[test]
fn clip_stack_nested_intersection_and_restore() {
    let mut f = fb(10, 10);
    let mut list = DisplayList::new();
    list.push_clip(Rect::new(0, 0, 6, 10)); // [0,6) x [0,10)
    list.push_clip(Rect::new(3, 0, 10, 10)); // [3,6) x [0,10)
    list.fill_rect(Rect::new(0, 0, 10, 10), Color::WHITE);
    list.pop_clip(); // back to [0,6)
    list.fill_rect(Rect::new(0, 8, 10, 2), Color::rgb(255, 0, 0)); // visible x 0..6
    list.pop_clip(); // back to full
    list.fill_rect(Rect::new(8, 8, 2, 2), Color::rgb(0, 255, 0));
    list.render(&mut f);
    // 3 columns x 10 rows of white, minus 3 columns x 2 rows overwritten by
    // the red band at y=8..10 within x=0..6.
    assert_eq!(count_color(&f, Color::WHITE), 3 * 10 - 3 * 2);
    assert_eq!(f.get_pixel(2, 0), Some(Color::BLACK));
    assert_eq!(f.get_pixel(3, 0), Some(Color::WHITE));
    assert_eq!(f.get_pixel(5, 7), Some(Color::WHITE));
    assert_eq!(f.get_pixel(5, 9), Some(Color::rgb(255, 0, 0)));
    assert_eq!(f.get_pixel(6, 9), Some(Color::BLACK));
    assert_eq!(f.get_pixel(0, 8), Some(Color::rgb(255, 0, 0)));
    assert_eq!(f.get_pixel(5, 8), Some(Color::rgb(255, 0, 0)));
    assert_eq!(f.get_pixel(6, 8), Some(Color::BLACK));
    assert_eq!(f.get_pixel(8, 8), Some(Color::rgb(0, 255, 0)));
}

#[test]
fn clip_empty_intersection_draws_nothing_until_popped() {
    let mut f = fb(6, 6);
    let mut list = DisplayList::new();
    list.fill_rect(Rect::new(0, 0, 6, 6), Color::BLACK);
    list.push_clip(Rect::new(-10, -10, 5, 5)); // misses framebuffer entirely
    list.fill_rect(Rect::new(0, 0, 6, 6), Color::WHITE);
    list.stroke_rect(Rect::new(0, 0, 6, 6), Color::WHITE, 1);
    list.draw_text(0, 0, "A", Color::WHITE, 1);
    list.push_clip(Rect::new(0, 0, 6, 6)); // intersection with empty stays empty
    list.fill_rect(Rect::new(1, 1, 2, 2), Color::WHITE);
    list.pop_clip();
    list.fill_rect(Rect::new(1, 1, 2, 2), Color::WHITE);
    list.pop_clip(); // restore root clip
    list.fill_rect(Rect::new(1, 1, 2, 2), Color::WHITE);
    list.render(&mut f);
    assert_eq!(count_color(&f, Color::WHITE), 4);
    assert_eq!(f.get_pixel(1, 1), Some(Color::WHITE));
    assert_eq!(f.get_pixel(0, 0), Some(Color::BLACK));
}

#[test]
fn clip_unmatched_pop_is_ignored() {
    let mut f = fb(4, 4);
    let mut list = DisplayList::new();
    list.pop_clip();
    list.pop_clip();
    list.fill_rect(Rect::new(0, 0, 4, 4), Color::WHITE);
    list.pop_clip(); // still at root, ignored, drawing still works
    list.fill_rect(Rect::new(1, 1, 1, 1), Color::rgb(255, 0, 0));
    list.render(&mut f);
    assert_eq!(f.get_pixel(0, 0), Some(Color::WHITE));
    assert_eq!(f.get_pixel(1, 1), Some(Color::rgb(255, 0, 0)));
    assert_eq!(count_color(&f, Color::WHITE), 15);
}

#[test]
fn clip_applies_to_stroke_and_text() {
    let mut f = fb(10, 10);
    let mut list = DisplayList::new();
    list.push_clip(Rect::new(3, 3, 4, 4));
    list.stroke_rect(Rect::new(0, 0, 10, 10), Color::WHITE, 1);
    // The top stroke edge is at y=0, outside the clip; only the left and
    // right edges inside x in [3,7), y in [3,7) and bottom y=9 (outside)
    // survive: left edge x=0 outside, right edge x=9 outside => nothing.
    list.draw_text(0, 3, "A", Color::WHITE, 1);
    // Text starts at x=0; clip starts at x=3, so glyph columns 3 and 4 show
    // where set. A col3 = 0x11, col4 = 0x7E.
    list.render(&mut f);
    // StrokeRect border coordinates x=0,x=9,y=0,y=9 do not intersect [3,7).
    // Text is clipped to rows 0..3 and columns 3..4 of glyph 'A': col3 has
    // row0 set; col4 has rows 1,2,3 visible (row4 is outside y<7).
    assert_eq!(count_color(&f, Color::WHITE), 4);
    assert_eq!(f.get_pixel(3, 3), Some(Color::WHITE)); // glyph col3 row0
    assert_eq!(f.get_pixel(4, 4), Some(Color::WHITE)); // glyph col4 row1
    assert_eq!(f.get_pixel(4, 6), Some(Color::WHITE)); // glyph col4 row3
    assert_eq!(f.get_pixel(4, 7), Some(Color::BLACK)); // clipped row4
    assert_eq!(f.get_pixel(2, 3), Some(Color::BLACK)); // clipped col2
}

#[test]
fn display_list_handles_extreme_coordinates_without_panicking() {
    let mut f = fb(8, 8);
    let mut list = DisplayList::new();
    list.fill_rect(Rect::new(i32::MIN, i32::MIN, i32::MAX, i32::MAX), Color::WHITE);
    list.stroke_rect(Rect::new(i32::MAX, i32::MAX, i32::MAX, i32::MAX), Color::WHITE, i32::MAX);
    // Origin -10 extends past the framebuffer even with i32::MAX width, so
    // this huge stroke covers the whole framebuffer in red.
    list.stroke_rect(Rect::new(-10, -10, i32::MAX, i32::MAX), Color::rgb(255, 0, 0), i32::MAX);
    list.push_clip(Rect::new(i32::MIN, i32::MIN, i32::MAX, i32::MAX));
    list.draw_text(i32::MAX, i32::MIN, "extreme", Color::WHITE, u32::MAX);
    list.draw_text(i32::MIN, i32::MIN, "extreme", Color::WHITE, 1);
    list.pop_clip();
    list.fill_rect(Rect::new(0, 0, 1, 1), Color::rgb(0, 255, 0));
    list.render(&mut f);
    assert_eq!(f.get_pixel(0, 0), Some(Color::rgb(0, 255, 0)));
    // The giant stroke at i32::MIN with huge thickness fills the framebuffer
    // red before the final green pixel is drawn.
    assert_eq!(f.get_pixel(7, 7), Some(Color::rgb(255, 0, 0)));
}

#[test]
fn display_list_builder_and_command_accessors() {
    let mut list = DisplayList::new();
    list.fill_rect(Rect::new(0, 0, 1, 1), Color::WHITE)
        .stroke_rect(Rect::new(0, 0, 2, 2), Color::BLACK, 1)
        .draw_text(0, 0, "hi", Color::WHITE, 1)
        .push_clip(Rect::new(0, 0, 1, 1))
        .pop_clip();
    assert_eq!(list.len(), 5);
    assert!(!list.is_empty());
    assert_eq!(list.commands().len(), 5);
    assert!(matches!(list.commands()[0], Command::FillRect { .. }));
    assert!(matches!(list.commands()[1], Command::StrokeRect { .. }));
    assert!(matches!(list.commands()[2], Command::DrawText { .. }));
    assert!(matches!(list.commands()[3], Command::PushClip { .. }));
    assert_eq!(list.commands()[4], Command::PopClip);
    let mut copy = list.clone();
    copy.clear();
    assert!(copy.is_empty());
    assert_eq!(list.len(), 5, "original unaffected");
}

#[test]
fn deterministic_render_checksum_matches_across_runs() {
    let build = || {
        let mut list = DisplayList::new();
        list.fill_rect(Rect::new(0, 0, 48, 32), Color::rgb(18, 24, 40));
        list.push_clip(Rect::new(2, 2, 44, 28));
        list.fill_rect(Rect::new(4, 4, 20, 12), Color::rgba(200, 80, 40, 160));
        list.stroke_rect(Rect::new(1, 1, 46, 30), Color::WHITE, 2);
        list.draw_text(6, 6, "Blood Browser", Color::WHITE, 1);
        list.draw_text(10, 18, "AaZz09!?", Color::rgba(255, 220, 64, 200), 2);
        list.pop_clip();
        list.push_clip(Rect::new(30, 20, 14, 8));
        list.fill_rect(Rect::new(24, 14, 30, 20), Color::rgba(0, 255, 128, 128));
        list.stroke_rect(Rect::new(28, 18, 18, 12), Color::rgb(90, 90, 255), 1);
        list.draw_text(29, 21, "clip", Color::WHITE, 1);
        list.pop_clip();
        list
    };

    let mut a = fb(48, 32);
    let mut b = fb(48, 32);
    let list_a = build();
    let list_b = build();
    assert_eq!(list_a, list_b);
    list_a.render(&mut a);
    list_b.render(&mut b);
    assert_eq!(a, b);
    let ppm_a = a.to_ppm();
    let ppm_b = b.to_ppm();
    assert_eq!(ppm_a, ppm_b);
    let checksum = fnv1a_64(&ppm_a);
    assert_eq!(checksum, fnv1a_64(&ppm_b));
    assert_eq!(checksum, 0x6eec_c3b0_f512_bd75, "pinned deterministic output checksum");
    assert_eq!(checksum, 7_992_978_603_469_094_261);
}
