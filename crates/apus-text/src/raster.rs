use std::sync::Arc;

use crate::ttf::{GlyphPoint, Outline};

pub(crate) struct Bitmap {
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
    pub pixels: Arc<[u8]>,
}

#[derive(Clone, Copy)]
struct Edge {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
}

const SUBROWS: usize = 16;

fn flatten_quadratic(
    p0: GlyphPoint,
    p1: GlyphPoint,
    p2: GlyphPoint,
    scale: f32,
    out: &mut Vec<(f32, f32)>,
    depth: u32,
) {
    let x0 = p0.x * scale;
    let y0 = -p0.y * scale;
    let x1 = p1.x * scale;
    let y1 = -p1.y * scale;
    let x2 = p2.x * scale;
    let y2 = -p2.y * scale;
    let dx = x2 - x0;
    let dy = y2 - y0;
    let dist = ((x1 - x0) * dy - (y1 - y0) * dx).abs() / (dx * dx + dy * dy).sqrt().max(1e-6);
    if depth >= 8 || dist <= 0.04 {
        out.push((x2, y2));
        return;
    }
    let m01 = GlyphPoint { x: (p0.x + p1.x) * 0.5, y: (p0.y + p1.y) * 0.5, on_curve: true };
    let m12 = GlyphPoint { x: (p1.x + p2.x) * 0.5, y: (p1.y + p2.y) * 0.5, on_curve: true };
    let mm = GlyphPoint { x: (m01.x + m12.x) * 0.5, y: (m01.y + m12.y) * 0.5, on_curve: true };
    flatten_quadratic(p0, m01, mm, scale, out, depth + 1);
    flatten_quadratic(mm, m12, p2, scale, out, depth + 1);
}

fn contour_polygons(contour: &[GlyphPoint], scale: f32) -> Vec<Vec<(f32, f32)>> {
    let mut polys: Vec<Vec<(f32, f32)>> = Vec::new();
    if contour.is_empty() {
        return polys;
    }
    let n = contour.len();
    let first_on = contour.iter().position(|p| p.on_curve);
    let (start_pt, start_off) = match first_on {
        Some(i) => (contour[i], i),
        None => {
            let a = contour[n - 1];
            let b = contour[0];
            (GlyphPoint { x: (a.x + b.x) * 0.5, y: (a.y + b.y) * 0.5, on_curve: true }, 0)
        }
    };
    let mut poly = vec![(start_pt.x * scale, -start_pt.y * scale)];
    let mut idx = (start_off + 1) % n;
    let mut steps = 0;
    while steps < n + 1 {
        let p = contour[idx];
        if p.on_curve {
            poly.push((p.x * scale, -p.y * scale));
            idx = (idx + 1) % n;
            steps += 1;
        } else {
            let next = contour[(idx + 1) % n];
            let ctrl = p;
            let end = if next.on_curve {
                next
            } else {
                GlyphPoint { x: (p.x + next.x) * 0.5, y: (p.y + next.y) * 0.5, on_curve: true }
            };
            let last_pt =
                GlyphPoint { x: poly.last().unwrap().0 / scale, y: -poly.last().unwrap().1 / scale, on_curve: true };
            flatten_quadratic(last_pt, ctrl, end, scale, &mut poly, 0);
            idx = (idx + 1) % n;
            steps += 1;
        }
    }
    polys.push(poly);
    polys
}

pub(crate) fn rasterize_outline(outline: &Outline, scale: f32) -> Option<Bitmap> {
    let mut edges = Vec::new();
    let (mut min_x, mut min_y, mut max_x, mut max_y) =
        (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);

    for contour in &outline.contours {
        for poly in contour_polygons(contour, scale) {
            if poly.len() < 2 {
                continue;
            }
            for i in 0..poly.len() {
                let (x0, y0) = poly[i];
                let (x1, y1) = poly[(i + 1) % poly.len()];
                min_x = min_x.min(x0);
                min_y = min_y.min(y0);
                max_x = max_x.max(x0);
                max_y = max_y.max(y0);
                if (y1 - y0).abs() > 1e-6 {
                    edges.push(Edge { x0, y0, x1, y1 });
                }
            }
        }
    }

    if edges.is_empty() || !min_x.is_finite() {
        return None;
    }

    let left = min_x.floor() as i32 - 1;
    let right = max_x.ceil() as i32 + 1;
    let top_y = min_y.floor();
    let bottom_y = max_y.ceil();
    let width = (right - left).max(1) as usize;
    let height = ((bottom_y - top_y) as i32).max(1) as usize;
    let top = -top_y as i32;

    let mut accum = vec![0.0f32; width * height];
    let mut xs: Vec<(f32, i32)> = Vec::with_capacity(edges.len());

    for row in 0..height {
        let row_top = top_y + row as f32;
        for sub in 0..SUBROWS {
            let sy = row_top + (sub as f32 + 0.5) / SUBROWS as f32;
            xs.clear();
            for e in &edges {
                let (ymin, ymax, dir) = if e.y0 < e.y1 { (e.y0, e.y1, 1) } else { (e.y1, e.y0, -1) };
                if sy >= ymin && sy < ymax {
                    let t = (sy - e.y0) / (e.y1 - e.y0);
                    xs.push((e.x0 + t * (e.x1 - e.x0), dir));
                }
            }
            xs.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut winding = 0i32;
            let mut start_x = 0.0f32;
            for &(x, dir) in &xs {
                if winding == 0 {
                    start_x = x;
                }
                winding += dir;
                if winding == 0 {
                    let sx = (start_x - left as f32).max(0.0);
                    let ex = (x - left as f32).min(width as f32);
                    if ex > sx {
                        let mut col = sx.floor() as usize;
                        while (col as f32) < ex && col < width {
                            let cover = ex.min(col as f32 + 1.0) - sx.max(col as f32);
                            if cover > 0.0 {
                                accum[row * width + col] += cover / SUBROWS as f32;
                            }
                            col += 1;
                        }
                    }
                }
            }
        }
    }

    let mut pixels = Vec::with_capacity(width * height);
    for &v in &accum {
        pixels.push((v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
    }
    if pixels.iter().all(|&a| a == 0) {
        return None;
    }
    Some(Bitmap { left, top, width: width as u32, height: height as u32, pixels: Arc::from(pixels) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ttf::Font;

    #[test]
    fn rasterizes_nested_contours_with_hole() {
        let bytes = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf").unwrap();
        let font = Font::parse(Arc::from(bytes), 0).unwrap();
        let outline = font.outline(font.glyph_index('O')).unwrap();
        let bmp = rasterize_outline(&outline, 24.0 / font.units_per_em()).expect("O bitmap");
        assert!(bmp.width >= 10 && bmp.height >= 15);
        let mid_row = bmp.height as usize / 2;
        let center = bmp.pixels[mid_row * bmp.width as usize + bmp.width as usize / 2];
        let left_edge = bmp.pixels[mid_row * bmp.width as usize + 2];
        assert!(left_edge > 200, "left stroke should be opaque, got {left_edge}");
        assert!(center < 20, "center of O should be hollow, got {center}");
    }
}
