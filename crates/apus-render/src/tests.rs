use std::sync::Arc;

use apus_gpu::{
    Color, DrawCmd, FontFamily as GpuFontFamily, FontWeight as GpuFontWeight, ObjectFit, Rect, Renderer, SurfaceDesc,
    TextAlign, TextRun,
};
use apus_text::{FontFamily as ShapingFamily, FontWeight as ShapingWeight};

use crate::media::{base64_decode, load_image, rasterize_svg, DecodedImage};
use crate::svg::{
    collapse_svg_whitespace, decode_svg_entities, parse_font_family, parse_font_weight, parse_text_anchor,
    strip_svg_tags, TextAnchor,
};
use crate::{adler32, diff_display_list, encode_png, Crc32, DirtyRegion, Framebuffer, PixelFormat, SoftwareRenderer};

#[test]
fn renders_rect_and_clear() {
    let mut r = SoftwareRenderer::new();
    let mut fb = r.create_surface(SurfaceDesc { width: 20, height: 10, scale: 1.0 }).unwrap();
    let cmds = vec![
        DrawCmd::Clear([10, 20, 30, 255]),
        DrawCmd::FillRect { rect: Rect { x: 5.0, y: 2.0, w: 10.0, h: 6.0 }, color: [255, 0, 0, 255], radius: 0.0 },
    ];
    r.submit(&mut fb, &cmds).unwrap();
    assert_eq!(fb.pixel(0, 0), [10, 20, 30, 255]);
    assert_eq!(fb.pixel(7, 4), [255, 0, 0, 255]);
    assert_eq!(fb.pixel(16, 4), [10, 20, 30, 255]);
}

#[test]
fn rounded_corner_is_not_filled() {
    let mut r = SoftwareRenderer::new();
    let mut fb = Framebuffer::new(40, 40);
    let cmds = vec![DrawCmd::FillRect {
        rect: Rect { x: 0.0, y: 0.0, w: 40.0, h: 40.0 },
        color: [255, 255, 255, 255],
        radius: 12.0,
    }];
    r.submit(&mut fb, &cmds).unwrap();
    assert_eq!(fb.pixel(0, 0)[3], 0);
    assert_eq!(fb.pixel(20, 20), [255, 255, 255, 255]);
    assert_eq!(fb.pixel(39, 39)[3], 0);
}

#[test]
fn text_renders_glyph_pixels() {
    let mut r = SoftwareRenderer::new();
    let mut fb = Framebuffer::new(64, 32);
    let cmds = vec![DrawCmd::Text(TextRun {
        x: 4.0,
        y: 4.0,
        text: Arc::from("A"),
        font_size: 16.0,
        font_family: GpuFontFamily::SansSerif,
        font_weight: GpuFontWeight::Normal,
        color: [255, 255, 255, 255],
        max_width: None,
        align: TextAlign::Start,
    })];
    r.submit(&mut fb, &cmds).unwrap();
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
    assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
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
            let raw = &data[7..7 + 34];
            assert_eq!(u32::from_be_bytes(data[41..45].try_into().unwrap()), adler32(raw));
        }
        pos += 12 + len;
    }
    assert_eq!(pos, png.len());
    assert_eq!(kinds, vec!["IHDR", "IDAT", "IEND"]);
}

#[test]
fn renders_svg_image_with_rounded_clip() {
    let mut r = SoftwareRenderer::new();
    let mut fb = r.create_surface(SurfaceDesc { width: 40, height: 40, scale: 1.0 }).unwrap();
    let svg = r##"data:image/svg+xml,<svg viewBox="0 0 24 24"><rect width="24" height="24" fill="#ef4444"/><circle cx="12" cy="12" r="6" fill="#22c55e"/></svg>"##;
    let cmds = vec![
        DrawCmd::Clear([0, 0, 0, 255]),
        DrawCmd::Image {
            rect: Rect { x: 4.0, y: 4.0, w: 32.0, h: 32.0 },
            src: Arc::from(svg),
            radius: 16.0,
            object_fit: ObjectFit::Cover,
            opacity: 1.0,
        },
    ];
    r.submit(&mut fb, &cmds).unwrap();
    assert_eq!(fb.pixel(20, 20), [34, 197, 94, 255]);
    assert_eq!(fb.pixel(4, 4), [0, 0, 0, 255]);
}

#[test]
fn renders_gradient_border_and_box_shadow() {
    let mut r = SoftwareRenderer::new();
    let mut fb = r.create_surface(SurfaceDesc { width: 80, height: 60, scale: 1.0 }).unwrap();
    let rect = Rect { x: 16.0, y: 12.0, w: 48.0, h: 32.0 };
    let cmds = vec![
        DrawCmd::Clear([15, 23, 42, 255]),
        DrawCmd::BoxShadow { rect, offset_x: 0.0, offset_y: 4.0, blur: 8.0, color: [0, 0, 0, 128], radius: 6.0 },
        DrawCmd::FillGradientRect {
            rect,
            start_color: [255, 0, 0, 255],
            end_color: [0, 0, 255, 255],
            angle_deg: 90.0,
            radius: 6.0,
        },
        DrawCmd::StrokeRect { rect, color: [255, 255, 255, 255], width: 2.0, radius: 6.0 },
    ];
    r.submit(&mut fb, &cmds).unwrap();
    assert!(fb.pixel(22, 28)[0] > fb.pixel(58, 28)[0]);
    assert!(fb.pixel(58, 28)[2] > fb.pixel(22, 28)[2]);
    assert_eq!(fb.pixel(40, 12), [255, 255, 255, 255]);
    assert!(fb.pixel(40, 48)[0] < 15);
}

#[test]
fn hybrid_gpu_shadow_matches_cpu_shadow() {
    let rect = Rect { x: 40.0, y: 40.0, w: 220.0, h: 180.0 };
    let cmds = vec![
        DrawCmd::Clear([240, 242, 246, 255]),
        DrawCmd::BoxShadow { rect, offset_x: 4.0, offset_y: 8.0, blur: 24.0, color: [15, 23, 42, 140], radius: 14.0 },
        DrawCmd::FillRect { rect, color: [255, 255, 255, 255], radius: 14.0 },
    ];
    let mut cpu_r = SoftwareRenderer::new();
    let mut gpu_r = SoftwareRenderer::with_gpu();
    let mut cpu_fb = Framebuffer::new(320, 280);
    let mut gpu_fb = Framebuffer::new(320, 280);
    cpu_r.submit(&mut cpu_fb, &cmds).unwrap();
    gpu_r.submit(&mut gpu_fb, &cmds).unwrap();
    let max_diff = cpu_fb.pixels.iter().zip(&gpu_fb.pixels).map(|(&a, &b)| a.abs_diff(b)).max().unwrap_or(0);
    assert!(max_diff <= 1, "hybrid GPU shadow diverged from CPU by {max_diff}");
}

#[test]
fn bgra_surface_matches_rgba_pixels_and_png() {
    let mut r = SoftwareRenderer::new();
    let cmds = vec![
        DrawCmd::Clear([15, 23, 42, 255]),
        DrawCmd::FillRect { rect: Rect { x: 4.0, y: 4.0, w: 24.0, h: 16.0 }, color: [239, 68, 68, 255], radius: 4.0 },
        DrawCmd::FillGradientRect {
            rect: Rect { x: 32.0, y: 4.0, w: 24.0, h: 16.0 },
            start_color: [37, 99, 235, 255],
            end_color: [16, 185, 129, 255],
            angle_deg: 90.0,
            radius: 4.0,
        },
    ];
    let mut rgba = Framebuffer::with_format(64, 24, 1.0, PixelFormat::Rgba);
    let mut bgra = Framebuffer::with_format(64, 24, 1.0, PixelFormat::Bgra);
    r.submit(&mut rgba, &cmds).unwrap();
    r.submit(&mut bgra, &cmds).unwrap();
    assert_eq!(bgra.pixels[0..4], [42, 23, 15, 255]);
    assert_eq!(rgba.pixel(10, 10), bgra.pixel(10, 10));
    assert_eq!(encode_png(&rgba), encode_png(&bgra));
}

#[test]
fn rounded_clip_hides_corner_pixels_and_keeps_center() {
    let mut r = SoftwareRenderer::new();
    let mut fb = r.create_surface(SurfaceDesc { width: 40, height: 40, scale: 1.0 }).unwrap();
    let cmds = vec![
        DrawCmd::Clear([0, 0, 0, 255]),
        DrawCmd::PushClipRounded { rect: Rect { x: 4.0, y: 4.0, w: 32.0, h: 32.0 }, radius: 12.0 },
        DrawCmd::FillRect { rect: Rect { x: 0.0, y: 0.0, w: 40.0, h: 40.0 }, color: [255, 0, 0, 255], radius: 0.0 },
        DrawCmd::PopClip,
    ];
    r.submit(&mut fb, &cmds).unwrap();
    assert_eq!(fb.pixel(20, 20), [255, 0, 0, 255]);
    assert_eq!(fb.pixel(4, 4), [0, 0, 0, 255]);
    assert_eq!(fb.pixel(35, 35), [0, 0, 0, 255]);
    assert_eq!(fb.pixel(20, 5), [255, 0, 0, 255]);
    assert_eq!(fb.pixel(2, 20), [0, 0, 0, 255]);
}

#[test]
fn rounded_clip_intersects_rect_clip_and_dirty_rect() {
    let mut r = SoftwareRenderer::new();
    let vp = Rect { x: 0.0, y: 0.0, w: 60.0, h: 60.0 };
    let cmds = vec![
        DrawCmd::Clear([0, 0, 0, 255]),
        DrawCmd::PushClip(Rect { x: 10.0, y: 10.0, w: 40.0, h: 40.0 }),
        DrawCmd::PushClipRounded { rect: Rect { x: 20.0, y: 20.0, w: 30.0, h: 30.0 }, radius: 10.0 },
        DrawCmd::FillRect { rect: Rect { x: 0.0, y: 0.0, w: 60.0, h: 60.0 }, color: [0, 255, 0, 255], radius: 0.0 },
        DrawCmd::PopClip,
        DrawCmd::PopClip,
    ];
    let mut fb = Framebuffer::new(60, 60);
    r.submit(&mut fb, &cmds).unwrap();
    assert_eq!(fb.pixel(35, 35), [0, 255, 0, 255]);
    assert_eq!(fb.pixel(12, 12), [0, 0, 0, 255]);
    assert_eq!(fb.pixel(20, 20), [0, 0, 0, 255]);
    assert_eq!(fb.pixel(15, 35), [0, 0, 0, 255]);
    assert_eq!(fb.pixel(5, 30), [0, 0, 0, 255]);

    let next = vec![
        DrawCmd::Clear([0, 0, 0, 255]),
        DrawCmd::PushClip(Rect { x: 10.0, y: 10.0, w: 40.0, h: 40.0 }),
        DrawCmd::PushClipRounded { rect: Rect { x: 20.0, y: 20.0, w: 30.0, h: 30.0 }, radius: 10.0 },
        DrawCmd::FillRect { rect: Rect { x: 0.0, y: 0.0, w: 60.0, h: 60.0 }, color: [0, 0, 255, 255], radius: 0.0 },
        DrawCmd::PopClip,
        DrawCmd::PopClip,
    ];
    let dirty = match diff_display_list(&cmds, &next, vp) {
        DirtyRegion::Rect(rect) => rect,
        other => panic!("expected partial dirty rect, got {other:?}"),
    };
    let mut partial = Framebuffer::new(60, 60);
    r.submit(&mut partial, &cmds).unwrap();
    r.submit_clipped(&mut partial, &next, Some(dirty)).unwrap();
    let mut full = Framebuffer::new(60, 60);
    r.submit(&mut full, &next).unwrap();
    assert_eq!(partial.pixels, full.pixels);
}

#[test]
fn rounded_clip_applies_to_text_and_images() {
    let mut r = SoftwareRenderer::new();
    let mut fb = r.create_surface(SurfaceDesc { width: 40, height: 40, scale: 1.0 }).unwrap();
    let svg = r##"<svg viewBox="0 0 8 8"><rect width="8" height="8" fill="#22c55e"/></svg>"##;
    let cmds = vec![
        DrawCmd::Clear([0, 0, 0, 255]),
        DrawCmd::PushClipRounded { rect: Rect { x: 0.0, y: 0.0, w: 40.0, h: 40.0 }, radius: 16.0 },
        DrawCmd::Image {
            rect: Rect { x: 0.0, y: 0.0, w: 40.0, h: 40.0 },
            src: Arc::from(svg),
            radius: 0.0,
            object_fit: ObjectFit::Fill,
            opacity: 1.0,
        },
        DrawCmd::Text(TextRun {
            x: 2.0,
            y: 2.0,
            text: Arc::from("A"),
            font_size: 16.0,
            font_family: GpuFontFamily::SansSerif,
            font_weight: GpuFontWeight::Normal,
            color: [255, 0, 0, 255],
            max_width: None,
            align: TextAlign::Start,
        }),
        DrawCmd::PopClip,
    ];
    r.submit(&mut fb, &cmds).unwrap();
    assert_eq!(fb.pixel(20, 20), [34, 197, 94, 255]);
    assert_eq!(fb.pixel(0, 0), [0, 0, 0, 255]);
    assert_eq!(fb.pixel(1, 1), [0, 0, 0, 255]);
}

#[test]
fn dirty_rect_partial_redraw_matches_full_render() {
    let mut r = SoftwareRenderer::new();
    let vp = Rect { x: 0.0, y: 0.0, w: 120.0, h: 80.0 };
    let prev = vec![
        DrawCmd::Clear([15, 23, 42, 255]),
        DrawCmd::FillRect { rect: Rect { x: 8.0, y: 8.0, w: 40.0, h: 20.0 }, color: [37, 99, 235, 255], radius: 4.0 },
        DrawCmd::FillRect { rect: Rect { x: 60.0, y: 40.0, w: 40.0, h: 20.0 }, color: [51, 65, 85, 255], radius: 4.0 },
    ];
    let next = vec![
        DrawCmd::Clear([15, 23, 42, 255]),
        DrawCmd::FillRect { rect: Rect { x: 8.0, y: 8.0, w: 40.0, h: 20.0 }, color: [37, 99, 235, 255], radius: 4.0 },
        DrawCmd::FillRect {
            rect: Rect { x: 60.0, y: 40.0, w: 40.0, h: 20.0 },
            color: [16, 185, 129, 255],
            radius: 4.0,
        },
    ];
    let dirty = match diff_display_list(&prev, &next, vp) {
        DirtyRegion::Rect(rect) => rect,
        other => panic!("expected partial dirty rect, got {other:?}"),
    };
    assert!(dirty.x >= 56.0 && dirty.y >= 36.0);

    let mut partial = Framebuffer::with_format(120, 80, 1.0, PixelFormat::Bgra);
    r.submit(&mut partial, &prev).unwrap();
    r.submit_clipped(&mut partial, &next, Some(dirty)).unwrap();

    let mut full = Framebuffer::with_format(120, 80, 1.0, PixelFormat::Bgra);
    r.submit(&mut full, &next).unwrap();
    assert_eq!(partial.pixels, full.pixels);
}

fn pixel_at(img: &DecodedImage, x: u32, y: u32) -> Color {
    let i = ((y * img.width + x) * 4) as usize;
    [img.pixels[i], img.pixels[i + 1], img.pixels[i + 2], img.pixels[i + 3]]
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
    let render = |anchor: &str| {
        let svg = format!(
            r##"<svg viewBox="0 0 64 64"><text x="32" y="32" font-size="24" fill="#ffffff"{anchor}>AA</text></svg>"##
        );
        rasterize_svg(&svg, 64, 64).unwrap()
    };
    let center_x = |img: &DecodedImage| -> f32 {
        let (mut min_x, mut max_x, mut n) = (u32::MAX, 0u32, 0u32);
        for y in 0..img.height {
            for x in 0..img.width {
                if pixel_at(img, x, y)[3] > 0 {
                    min_x = min_x.min(x);
                    max_x = max_x.max(x);
                    n += 1;
                }
            }
        }
        assert!(n > 0);
        (min_x + max_x) as f32 * 0.5
    };
    let start_c = center_x(&render(""));
    let middle_c = center_x(&render(r#" text-anchor="middle""#));
    let end_c = center_x(&render(r#" text-anchor="end""#));
    assert!((middle_c - 32.0).abs() <= 4.0, "middle center {middle_c}");
    assert!(start_c > middle_c + 8.0, "start {start_c} vs middle {middle_c}");
    assert!(middle_c > end_c + 8.0, "middle {middle_c} vs end {end_c}");
}

#[test]
fn svg_text_inherits_group_fill_and_transform() {
    let red = rasterize_svg(
        r##"<svg viewBox="0 0 64 64"><g fill="#ff0000"><text x="8" y="32" font-size="24">A</text></g></svg>"##,
        64,
        64,
    )
    .unwrap();
    let red_pixels =
        red.pixels.as_chunks::<4>().0.iter().filter(|px| px[3] > 0 && px[0] == 255 && px[1] == 0 && px[2] == 0).count();
    assert!(red_pixels > 20, "expected inherited red fill, got {red_pixels}");

    let base = rasterize_svg(
        r##"<svg viewBox="0 0 64 64"><text x="8" y="24" font-size="20" fill="#00ff00">A</text></svg>"##,
        64,
        64,
    )
    .unwrap();
    let moved = rasterize_svg(
        r##"<svg viewBox="0 0 64 64"><g transform="translate(16,8)"><text x="8" y="24" font-size="20" fill="#00ff00">A</text></g></svg>"##,
        64,
        64,
    )
    .unwrap();
    let bbox = |img: &DecodedImage| -> (u32, u32, u32, u32) {
        let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0u32, 0u32);
        for y in 0..img.height {
            for x in 0..img.width {
                if pixel_at(img, x, y)[3] > 0 {
                    x0 = x0.min(x);
                    y0 = y0.min(y);
                    x1 = x1.max(x);
                    y1 = y1.max(y);
                }
            }
        }
        (x0, y0, x1, y1)
    };
    let (bx0, by0, bx1, by1) = bbox(&base);
    let (mx0, my0, mx1, my1) = bbox(&moved);
    assert_eq!((mx0 - bx0, my0 - by0), (16, 8));
    assert_eq!((mx1 - bx1, my1 - by1), (16, 8));

    let via_transform = rasterize_svg(
        r##"<svg viewBox="0 0 64 64"><g transform="translate(4,4) scale(2)"><text x="0" y="12" font-size="10" fill="#00ff00">A</text></g></svg>"##,
        64,
        64,
    )
    .unwrap();
    let direct = rasterize_svg(
        r##"<svg viewBox="0 0 64 64"><text x="4" y="28" font-size="20" fill="#00ff00">A</text></svg>"##,
        64,
        64,
    )
    .unwrap();
    assert_eq!(via_transform.pixels, direct.pixels);
}

#[test]
fn svg_text_font_attributes_map_to_shaping_style() {
    assert_eq!(parse_font_family("sans-serif"), ShapingFamily::SansSerif);
    assert_eq!(parse_font_family("'Courier New'"), ShapingFamily::Monospace);
    assert_eq!(parse_font_family("monospace"), ShapingFamily::Monospace);
    assert_eq!(parse_font_weight("normal"), ShapingWeight::Normal);
    assert_eq!(parse_font_weight("400"), ShapingWeight::Normal);
    assert_eq!(parse_font_weight("bold"), ShapingWeight::Bold);
    assert_eq!(parse_font_weight("700"), ShapingWeight::Bold);
    assert_eq!(parse_text_anchor("start"), TextAnchor::Start);
    assert_eq!(parse_text_anchor("middle"), TextAnchor::Middle);
    assert_eq!(parse_text_anchor("end"), TextAnchor::End);
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], chunk.get(1).copied().unwrap_or(0), chunk.get(2).copied().unwrap_or(0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(n & 63) as usize] as char } else { '=' });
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
    let png = encode_png(&fb);
    let png_url = format!("data:image/png;base64,{}", base64_encode(&png));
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
    let svg = r##"<svg viewBox="0 0 16 16" fill="none" stroke="#ff0000" stroke-width="2"><polyline points="2,2 14,2 14,14"/></svg>"##;
    let img = rasterize_svg(svg, 16, 16).unwrap();
    assert_eq!(pixel_at(&img, 8, 2), [255, 0, 0, 255]);
    assert_eq!(pixel_at(&img, 14, 8), [255, 0, 0, 255]);
    assert_eq!(pixel_at(&img, 8, 8)[3], 0);

    let poly = r##"<svg viewBox="0 0 16 16"><polygon points="2,14 8,2 14,14" fill="#00ff00" stroke="#0000ff" stroke-width="1"/></svg>"##;
    let img = rasterize_svg(poly, 16, 16).unwrap();
    assert_eq!(pixel_at(&img, 8, 10), [0, 255, 0, 255]);
    assert_eq!(pixel_at(&img, 2, 2)[3], 0);

    let grp = r##"<svg viewBox="0 0 16 16"><g fill="#ff0000" opacity="0.5"><rect x="2" y="2" width="12" height="12"/></g><rect x="0" y="0" width="2" height="2" fill="#00ff00"/></svg>"##;
    let img = rasterize_svg(grp, 16, 16).unwrap();
    assert_eq!(pixel_at(&img, 8, 8), [255, 0, 0, 128]);
    assert_eq!(pixel_at(&img, 0, 0), [0, 255, 0, 255]);

    let tr = r##"<svg viewBox="0 0 16 16"><rect x="0" y="0" width="4" height="4" fill="#ff0000" transform="translate(8,4)"/></svg>"##;
    let img = rasterize_svg(tr, 16, 16).unwrap();
    assert_eq!(pixel_at(&img, 10, 6), [255, 0, 0, 255]);
    assert_eq!(pixel_at(&img, 1, 1)[3], 0);

    let composed = r##"<svg viewBox="0 0 16 16"><g transform="translate(4,4)"><rect x="0" y="0" width="2" height="2" fill="#00ff00" transform="scale(2)"/></g></svg>"##;
    let img = rasterize_svg(composed, 16, 16).unwrap();
    assert_eq!(pixel_at(&img, 5, 5), [0, 255, 0, 255]);
    assert_eq!(pixel_at(&img, 3, 3)[3], 0);
}
