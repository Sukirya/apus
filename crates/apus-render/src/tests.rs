use std::sync::Arc;

use apus_gpu::{
    Color, DrawCmd, FontFamily as GpuFontFamily, FontWeight as GpuFontWeight, ObjectFit, Rect, Renderer, TextAlign,
    TextRun,
};
use apus_text::{FontFamily as ShapingFamily, FontWeight as ShapingWeight};

use crate::media::{base64_decode, load_image, rasterize_svg, DecodedImage};
use crate::svg::{
    collapse_svg_whitespace, decode_svg_entities, parse_font_family, parse_font_weight, parse_text_anchor,
    strip_svg_tags, TextAnchor,
};
use crate::{adler32, diff_display_list, encode_png, Crc32, DirtyRegion, Framebuffer, PixelFormat, SoftwareRenderer};

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

fn fill(r: Rect, color: Color, radius: f32) -> DrawCmd {
    DrawCmd::FillRect { rect: r, color, radius }
}

fn text_run(x: f32, y: f32, text: &str, color: Color) -> TextRun {
    TextRun {
        x,
        y,
        text: Arc::from(text),
        font_size: 16.0,
        line_height: None,
        letter_spacing: 0.0,
        truncate: false,
        font_family: GpuFontFamily::SansSerif,
        font_weight: GpuFontWeight::Normal,
        italic: false,
        color,
        max_width: None,
        align: TextAlign::Start,
    }
}

fn render(cmds: &[DrawCmd], w: u32, h: u32) -> Framebuffer {
    let mut r = SoftwareRenderer::new();
    let mut fb = Framebuffer::new(w, h);
    r.submit(&mut fb, cmds).unwrap();
    fb
}

fn submit(r: &mut SoftwareRenderer, fb: &mut Framebuffer, cmds: &[DrawCmd]) {
    r.submit(fb, cmds).unwrap();
}

fn pixel_at(img: &DecodedImage, x: u32, y: u32) -> Color {
    let i = ((y * img.width + x) * 4) as usize;
    [img.pixels[i], img.pixels[i + 1], img.pixels[i + 2], img.pixels[i + 3]]
}

fn lit_bbox(img: &DecodedImage) -> (u32, u32, u32, u32, u32) {
    let (mut x0, mut y0, mut x1, mut y1, mut n) = (u32::MAX, u32::MAX, 0, 0, 0);
    for y in 0..img.height {
        for x in 0..img.width {
            if pixel_at(img, x, y)[3] > 0 {
                (x0, y0, x1, y1, n) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y), n + 1);
            }
        }
    }
    (x0, y0, x1, y1, n)
}

#[test]
fn renders_rect_and_clear() {
    let fb =
        render(&[DrawCmd::Clear([10, 20, 30, 255]), fill(rect(5.0, 2.0, 10.0, 6.0), [255, 0, 0, 255], 0.0)], 20, 10);
    assert_eq!(fb.pixel(0, 0), [10, 20, 30, 255]);
    assert_eq!(fb.pixel(7, 4), [255, 0, 0, 255]);
    assert_eq!(fb.pixel(16, 4), [10, 20, 30, 255]);
}

#[test]
fn rounded_corner_is_not_filled() {
    let fb = render(&[fill(rect(0.0, 0.0, 40.0, 40.0), [255, 255, 255, 255], 12.0)], 40, 40);
    assert_eq!(fb.pixel(0, 0)[3], 0);
    assert_eq!(fb.pixel(20, 20), [255, 255, 255, 255]);
    assert_eq!(fb.pixel(39, 39)[3], 0);
}

#[test]
fn text_renders_glyph_pixels() {
    let fb = render(&[DrawCmd::Text(text_run(4.0, 4.0, "A", [255, 255, 255, 255]))], 64, 32);
    let lit = fb.pixels.as_chunks::<4>().0.iter().filter(|px| px[3] > 0).count();
    assert!(lit > 10, "expected rasterized glyph pixels, got {lit}");
}

#[test]
fn checksums_match_reference_vectors() {
    assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    assert_eq!(Crc32::new().finish(), 0);
    let mut c = Crc32::new();
    c.update(b"123456789");
    assert_eq!(c.finish(), 0xCBF4_3926);
}

#[test]
fn png_structure_is_valid() {
    let png = encode_png(&Framebuffer::new(4, 2));
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    let (mut pos, mut kinds) = (8, Vec::new());
    while pos < png.len() {
        let len = u32::from_be_bytes(png[pos..pos + 4].try_into().unwrap()) as usize;
        let (kind, data) = (&png[pos + 4..pos + 8], &png[pos + 8..pos + 8 + len]);
        let crc = u32::from_be_bytes(png[pos + 8 + len..pos + 12 + len].try_into().unwrap());
        let mut c = Crc32::new();
        c.update(kind);
        c.update(data);
        assert_eq!(c.finish(), crc);
        kinds.push(String::from_utf8_lossy(kind).to_string());
        if kind == b"IHDR" {
            assert_eq!(u32::from_be_bytes(data[0..4].try_into().unwrap()), 4);
            assert_eq!(u32::from_be_bytes(data[4..8].try_into().unwrap()), 2);
            assert_eq!(&data[8..], &[8, 6, 0, 0, 0]);
        }
        if kind == b"IDAT" {
            assert_eq!(u32::from_be_bytes(data[41..45].try_into().unwrap()), adler32(&data[7..41]));
        }
        pos += 12 + len;
    }
    assert_eq!(pos, png.len());
    assert_eq!(kinds, vec!["IHDR", "IDAT", "IEND"]);
}

#[test]
fn renders_svg_image_with_rounded_clip() {
    let svg = concat!(
        "data:image/svg+xml,<svg viewBox=\"0 0 24 24\">",
        "<rect width=\"24\" height=\"24\" fill=\"#ef4444\"/>",
        "<circle cx=\"12\" cy=\"12\" r=\"6\" fill=\"#22c55e\"/></svg>"
    );
    let fb = render(
        &[
            DrawCmd::Clear([0, 0, 0, 255]),
            DrawCmd::Image {
                rect: rect(4.0, 4.0, 32.0, 32.0),
                src: Arc::from(svg),
                radius: 16.0,
                object_fit: ObjectFit::Cover,
                opacity: 1.0,
            },
        ],
        40,
        40,
    );
    assert_eq!(fb.pixel(20, 20), [34, 197, 94, 255]);
    assert_eq!(fb.pixel(4, 4), [0, 0, 0, 255]);
}

#[test]
fn renders_gradient_border_and_box_shadow() {
    let r = rect(16.0, 12.0, 48.0, 32.0);
    let cmds = [
        DrawCmd::Clear([15, 23, 42, 255]),
        DrawCmd::BoxShadow { rect: r, offset_x: 0.0, offset_y: 4.0, blur: 8.0, color: [0, 0, 0, 128], radius: 6.0 },
        DrawCmd::FillGradientRect {
            rect: r,
            start_color: [255, 0, 0, 255],
            end_color: [0, 0, 255, 255],
            angle_deg: 90.0,
            radius: 6.0,
        },
        DrawCmd::StrokeRect { rect: r, color: [255, 255, 255, 255], width: 2.0, radius: 6.0 },
    ];
    let fb = render(&cmds, 80, 60);
    assert!(fb.pixel(22, 28)[0] > fb.pixel(58, 28)[0]);
    assert!(fb.pixel(58, 28)[2] > fb.pixel(22, 28)[2]);
    assert_eq!(fb.pixel(40, 12), [255, 255, 255, 255]);
    assert!(fb.pixel(40, 48)[0] < 15);
}

#[test]
fn hybrid_gpu_shadow_matches_cpu_shadow() {
    let r = rect(40.0, 40.0, 220.0, 180.0);
    let cmds = [
        DrawCmd::Clear([240, 242, 246, 255]),
        DrawCmd::BoxShadow {
            rect: r,
            offset_x: 4.0,
            offset_y: 8.0,
            blur: 24.0,
            color: [15, 23, 42, 140],
            radius: 14.0,
        },
        fill(r, [255, 255, 255, 255], 14.0),
    ];
    let (mut cpu, mut gpu) = (SoftwareRenderer::new(), SoftwareRenderer::with_gpu());
    let (mut cpu_fb, mut gpu_fb) = (Framebuffer::new(320, 280), Framebuffer::new(320, 280));
    submit(&mut cpu, &mut cpu_fb, &cmds);
    submit(&mut gpu, &mut gpu_fb, &cmds);
    let max_diff = cpu_fb.pixels.iter().zip(&gpu_fb.pixels).map(|(&a, &b)| a.abs_diff(b)).max().unwrap_or(0);
    assert!(max_diff <= 1, "hybrid GPU shadow diverged from CPU by {max_diff}");
}

#[test]
fn bgra_surface_matches_rgba_pixels_and_png() {
    let cmds = [
        DrawCmd::Clear([15, 23, 42, 255]),
        fill(rect(4.0, 4.0, 24.0, 16.0), [239, 68, 68, 255], 4.0),
        DrawCmd::FillGradientRect {
            rect: rect(32.0, 4.0, 24.0, 16.0),
            start_color: [37, 99, 235, 255],
            end_color: [16, 185, 129, 255],
            angle_deg: 90.0,
            radius: 4.0,
        },
    ];
    let (mut r, mut rgba, mut bgra) = (
        SoftwareRenderer::new(),
        Framebuffer::with_format(64, 24, 1.0, PixelFormat::Rgba),
        Framebuffer::with_format(64, 24, 1.0, PixelFormat::Bgra),
    );
    submit(&mut r, &mut rgba, &cmds);
    submit(&mut r, &mut bgra, &cmds);
    assert_eq!(bgra.pixels[0..4], [42, 23, 15, 255]);
    assert_eq!(rgba.pixel(10, 10), bgra.pixel(10, 10));
    assert_eq!(encode_png(&rgba), encode_png(&bgra));
}

#[test]
fn rounded_clip_hides_corner_pixels_and_keeps_center() {
    let cmds = [
        DrawCmd::Clear([0, 0, 0, 255]),
        DrawCmd::PushClipRounded { rect: rect(4.0, 4.0, 32.0, 32.0), radius: 12.0 },
        fill(rect(0.0, 0.0, 40.0, 40.0), [255, 0, 0, 255], 0.0),
        DrawCmd::PopClip,
    ];
    let fb = render(&cmds, 40, 40);
    assert_eq!(fb.pixel(20, 20), [255, 0, 0, 255]);
    assert_eq!(fb.pixel(4, 4), [0, 0, 0, 255]);
    assert_eq!(fb.pixel(35, 35), [0, 0, 0, 255]);
    assert_eq!(fb.pixel(20, 5), [255, 0, 0, 255]);
    assert_eq!(fb.pixel(2, 20), [0, 0, 0, 255]);
}

#[test]
fn rounded_clip_intersects_rect_clip_and_dirty_rect() {
    let vp = rect(0.0, 0.0, 60.0, 60.0);
    let clipped = |color| {
        vec![
            DrawCmd::Clear([0, 0, 0, 255]),
            DrawCmd::PushClip(rect(10.0, 10.0, 40.0, 40.0)),
            DrawCmd::PushClipRounded { rect: rect(20.0, 20.0, 30.0, 30.0), radius: 10.0 },
            fill(rect(0.0, 0.0, 60.0, 60.0), color, 0.0),
            DrawCmd::PopClip,
            DrawCmd::PopClip,
        ]
    };
    let (cmds, next) = (clipped([0, 255, 0, 255]), clipped([0, 0, 255, 255]));
    let fb = render(&cmds, 60, 60);
    assert_eq!(fb.pixel(35, 35), [0, 255, 0, 255]);
    for p in [(12, 12), (20, 20), (15, 35), (5, 30)] {
        assert_eq!(fb.pixel(p.0, p.1), [0, 0, 0, 255]);
    }
    let DirtyRegion::Rect(dirty) = diff_display_list(&cmds, &next, vp) else { panic!("expected partial dirty rect") };
    let mut partial = Framebuffer::new(60, 60);
    let mut r = SoftwareRenderer::new();
    submit(&mut r, &mut partial, &cmds);
    r.submit_clipped(&mut partial, &next, Some(dirty)).unwrap();
    assert_eq!(partial.pixels, render(&next, 60, 60).pixels);
}

#[test]
fn rounded_clip_applies_to_text_and_images() {
    let svg = r##"<svg viewBox="0 0 8 8"><rect width="8" height="8" fill="#22c55e"/></svg>"##;
    let cmds = [
        DrawCmd::Clear([0, 0, 0, 255]),
        DrawCmd::PushClipRounded { rect: rect(0.0, 0.0, 40.0, 40.0), radius: 16.0 },
        DrawCmd::Image {
            rect: rect(0.0, 0.0, 40.0, 40.0),
            src: Arc::from(svg),
            radius: 0.0,
            object_fit: ObjectFit::Fill,
            opacity: 1.0,
        },
        DrawCmd::Text(text_run(2.0, 2.0, "A", [255, 0, 0, 255])),
        DrawCmd::PopClip,
    ];
    let fb = render(&cmds, 40, 40);
    assert_eq!(fb.pixel(20, 20), [34, 197, 94, 255]);
    assert_eq!(fb.pixel(0, 0), [0, 0, 0, 255]);
    assert_eq!(fb.pixel(1, 1), [0, 0, 0, 255]);
}

#[test]
fn dirty_rect_partial_redraw_matches_full_render() {
    let vp = rect(0.0, 0.0, 120.0, 80.0);
    let frame = |c2| {
        vec![
            DrawCmd::Clear([15, 23, 42, 255]),
            fill(rect(8.0, 8.0, 40.0, 20.0), [37, 99, 235, 255], 4.0),
            fill(rect(60.0, 40.0, 40.0, 20.0), c2, 4.0),
        ]
    };
    let (prev, next) = (frame([51, 65, 85, 255]), frame([16, 185, 129, 255]));
    let DirtyRegion::Rect(dirty) = diff_display_list(&prev, &next, vp) else { panic!("expected partial dirty rect") };
    assert!(dirty.x >= 56.0 && dirty.y >= 36.0);
    let (mut r, mut partial) = (SoftwareRenderer::new(), Framebuffer::with_format(120, 80, 1.0, PixelFormat::Bgra));
    submit(&mut r, &mut partial, &prev);
    r.submit_clipped(&mut partial, &next, Some(dirty)).unwrap();
    let mut full = Framebuffer::with_format(120, 80, 1.0, PixelFormat::Bgra);
    submit(&mut r, &mut full, &next);
    assert_eq!(partial.pixels, full.pixels);
}

#[test]
fn svg_text_renders_fill_and_entities() {
    let svg = r##"<svg viewBox="0 0 64 64"><text x="8" y="32" font-size="24" fill="#ff0000">&#65;</text></svg>"##;
    let img = rasterize_svg(svg, 64, 64).unwrap();
    let (mut lit, mut outside) = (0usize, 0usize);
    for y in 0..64 {
        for x in 0..64 {
            let px = pixel_at(&img, x, y);
            if px[3] > 0 {
                if (8..40).contains(&x) && (4..36).contains(&y) {
                    lit += 1;
                    assert_eq!([px[0], px[1], px[2]], [255, 0, 0]);
                } else {
                    outside += 1;
                }
            }
        }
    }
    assert!(lit > 20, "expected glyph pixels, got {lit}");
    assert_eq!(outside, 0, "expected no glyph pixels outside text box");
    assert_eq!(decode_svg_entities("a &amp; &lt;b&gt; &quot;c&quot; &#39;d&#39; &#65;&#x42;"), "a & <b> \"c\" 'd' AB");
    assert_eq!(strip_svg_tags("A<tspan>B</tspan>C"), "ABC");
    assert_eq!(collapse_svg_whitespace("  A \n\t B  "), "A B");
}

#[test]
fn svg_text_anchor_middle_centers_glyphs() {
    let center_x = |anchor: &str| -> f32 {
        let svg = format!(
            r##"<svg viewBox="0 0 64 64"><text x="32" y="32" font-size="24" fill="#ffffff"{anchor}>AA</text></svg>"##
        );
        let img = rasterize_svg(&svg, 64, 64).unwrap();
        let (x0, _, x1, _, n) = lit_bbox(&img);
        assert!(n > 0);
        (x0 + x1) as f32 * 0.5
    };
    let (start_c, middle_c, end_c) =
        (center_x(""), center_x(r#" text-anchor="middle""#), center_x(r#" text-anchor="end""#));
    assert!((middle_c - 32.0).abs() <= 4.0, "middle center {middle_c}");
    assert!(start_c > middle_c + 8.0, "start {start_c} vs middle {middle_c}");
    assert!(middle_c > end_c + 8.0, "middle {middle_c} vs end {end_c}");
}

#[test]
fn svg_text_inherits_group_fill_and_transform() {
    let render_svg = |s: &str| rasterize_svg(s, 64, 64).unwrap();
    let red = render_svg(
        r##"<svg viewBox="0 0 64 64"><g fill="#ff0000"><text x="8" y="32" font-size="24">A</text></g></svg>"##,
    );
    let red_pixels =
        red.pixels.as_chunks::<4>().0.iter().filter(|px| px[3] > 0 && px[0] == 255 && px[1] == 0 && px[2] == 0).count();
    assert!(red_pixels > 20, "expected inherited red fill, got {red_pixels}");
    let base =
        render_svg(r##"<svg viewBox="0 0 64 64"><text x="8" y="24" font-size="20" fill="#00ff00">A</text></svg>"##);
    let moved = render_svg(
        r##"<svg viewBox="0 0 64 64"><g transform="translate(16,8)"><text x="8" y="24" font-size="20" fill="#00ff00">A</text></g></svg>"##,
    );
    let (bx0, by0, bx1, by1, _) = lit_bbox(&base);
    let (mx0, my0, mx1, my1, _) = lit_bbox(&moved);
    assert_eq!((mx0 - bx0, my0 - by0, mx1 - bx1, my1 - by1), (16, 8, 16, 8));
    let via_transform = render_svg(
        r##"<svg viewBox="0 0 64 64"><g transform="translate(4,4) scale(2)"><text x="0" y="12" font-size="10" fill="#00ff00">A</text></g></svg>"##,
    );
    let direct =
        render_svg(r##"<svg viewBox="0 0 64 64"><text x="4" y="28" font-size="20" fill="#00ff00">A</text></svg>"##);
    assert_eq!(via_transform.pixels, direct.pixels);
}

#[test]
fn svg_text_font_attributes_map_to_shaping_style() {
    let families = [
        ("sans-serif", ShapingFamily::SansSerif),
        ("'Courier New'", ShapingFamily::Monospace),
        ("monospace", ShapingFamily::Monospace),
    ];
    for (s, want) in families {
        assert_eq!(parse_font_family(s), want, "family {s}");
    }
    let weights = [
        ("normal", ShapingWeight::Normal),
        ("400", ShapingWeight::Normal),
        ("bold", ShapingWeight::Bold),
        ("700", ShapingWeight::Bold),
    ];
    for (s, want) in weights {
        assert_eq!(parse_font_weight(s), want, "weight {s}");
    }
    let anchors = [("start", TextAnchor::Start), ("middle", TextAnchor::Middle), ("end", TextAnchor::End)];
    for (s, want) in anchors {
        assert_eq!(parse_text_anchor(s), want, "anchor {s}");
    }
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], chunk.get(1).copied().unwrap_or(0), chunk.get(2).copied().unwrap_or(0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        for (shift, pad) in [(18, false), (12, chunk.len() < 2), (6, chunk.len() < 3), (0, chunk.len() < 3)] {
            out.push(if pad { '=' } else { TABLE[((n >> shift) & 63) as usize] as char });
        }
    }
    out
}

#[test]
fn data_urls_decode_base64_png_and_svg() {
    assert_eq!(base64_decode("").unwrap(), b"");
    assert_eq!(base64_decode("SGVsbG8=").unwrap(), b"Hello");
    assert_eq!(base64_decode("Zm9v\nYmFy").unwrap(), b"foobar");
    assert!(base64_decode("!!!!").is_none());
    let mut fb = Framebuffer::new(2, 2);
    fb.pixels[0..4].copy_from_slice(&[255, 0, 0, 255]);
    fb.pixels[12..16].copy_from_slice(&[0, 0, 255, 128]);
    let png_url = format!("data:image/png;base64,{}", base64_encode(&encode_png(&fb)));
    let img = load_image(&png_url, 2, 2).unwrap();
    assert_eq!((img.width, img.height), (2, 2));
    assert_eq!(pixel_at(&img, 0, 0), [255, 0, 0, 255]);
    assert_eq!(pixel_at(&img, 1, 1), [0, 0, 255, 128]);
    let svg = r##"<svg viewBox="0 0 8 8"><rect width="8" height="8" fill="#22c55e"/></svg>"##;
    let svg_url = format!("data:image/svg+xml;base64,{}", base64_encode(svg.as_bytes()));
    let img = load_image(&svg_url, 8, 8).unwrap();
    assert_eq!((img.width, img.height), (8, 8));
    assert_eq!(pixel_at(&img, 4, 4), [34, 197, 94, 255]);
}

#[test]
fn svg_polyline_polygon_group_and_transform() {
    let img = rasterize_svg(
        r##"<svg viewBox="0 0 16 16" fill="none" stroke="#ff0000" stroke-width="2"><polyline points="2,2 14,2 14,14"/></svg>"##,
        16,
        16,
    )
    .unwrap();
    assert_eq!(
        (pixel_at(&img, 8, 2), pixel_at(&img, 14, 8), pixel_at(&img, 8, 8)[3]),
        ([255, 0, 0, 255], [255, 0, 0, 255], 0)
    );
    let img = rasterize_svg(
        r##"<svg viewBox="0 0 16 16"><polygon points="2,14 8,2 14,14" fill="#00ff00" stroke="#0000ff" stroke-width="1"/></svg>"##,
        16,
        16,
    )
    .unwrap();
    assert_eq!(pixel_at(&img, 8, 10), [0, 255, 0, 255]);
    assert_eq!(pixel_at(&img, 2, 2)[3], 0);
    let img = rasterize_svg(
        r##"<svg viewBox="0 0 16 16"><g fill="#ff0000" opacity="0.5"><rect x="2" y="2" width="12" height="12"/></g><rect x="0" y="0" width="2" height="2" fill="#00ff00"/></svg>"##,
        16,
        16,
    )
    .unwrap();
    assert_eq!((pixel_at(&img, 8, 8), pixel_at(&img, 0, 0)), ([255, 0, 0, 128], [0, 255, 0, 255]));
    let img = rasterize_svg(
        r##"<svg viewBox="0 0 16 16"><rect x="0" y="0" width="4" height="4" fill="#ff0000" transform="translate(8,4)"/></svg>"##,
        16,
        16,
    )
    .unwrap();
    assert_eq!((pixel_at(&img, 10, 6), pixel_at(&img, 1, 1)[3]), ([255, 0, 0, 255], 0));
    let img = rasterize_svg(
        r##"<svg viewBox="0 0 16 16"><g transform="translate(4,4)"><rect x="0" y="0" width="2" height="2" fill="#00ff00" transform="scale(2)"/></g></svg>"##,
        16,
        16,
    )
    .unwrap();
    assert_eq!((pixel_at(&img, 5, 5), pixel_at(&img, 3, 3)[3]), ([0, 255, 0, 255], 0));
}

#[test]
fn repeated_text_draws_with_same_arc_hit_level1_cache() {
    let shared: Arc<str> = Arc::from("Cached text");
    let run = TextRun { max_width: Some(100.0), ..text_run(4.0, 4.0, &shared, [255, 255, 255, 255]) };
    let cmds = [DrawCmd::Clear([0, 0, 0, 255]), DrawCmd::Text(run)];
    let (mut r, mut fb) = (SoftwareRenderer::new(), Framebuffer::new(120, 40));
    submit(&mut r, &mut fb, &cmds);
    let first = fb.pixels.clone();
    assert!(first.as_chunks::<4>().0.iter().any(|px| px[3] > 0));
    assert_eq!(render(&cmds, 120, 40).pixels, first, "level-1 text cache must reproduce the same pixels");
    fb.pixels.fill(0);
    submit(&mut r, &mut fb, &cmds);
    assert_eq!(fb.pixels, first, "repeated draw with the same Arc<str> must reuse cached shaping");
}

#[test]
fn scaled_image_cache_reuses_pixels_for_same_src_and_size() {
    let mut r = SoftwareRenderer::with_gpu();
    let src = Arc::<str>::from(r##"<svg viewBox="0 0 8 8"><rect width="8" height="8" fill="#22c55e"/></svg>"##);
    let cmds = [
        DrawCmd::Clear([0, 0, 0, 255]),
        DrawCmd::Image {
            rect: rect(0.0, 0.0, 40.0, 40.0),
            src: Arc::clone(&src),
            radius: 0.0,
            object_fit: ObjectFit::Fill,
            opacity: 1.0,
        },
    ];
    let mut fb = Framebuffer::new(64, 64);
    submit(&mut r, &mut fb, &cmds);
    let (first, dispatches) = (fb.pixels.clone(), r.gpu_dispatches());
    fb.pixels.fill(0);
    submit(&mut r, &mut fb, &cmds);
    assert_eq!(fb.pixels, first);
    assert_eq!(r.gpu_dispatches(), dispatches, "scaled image must be cached across frames");
}
