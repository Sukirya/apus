use std::sync::Arc;

use apus_gpu::{Color, Rect};
use apus_text::{
    FontFamily as ShapingFamily, FontStyle as ShapingStyle, FontWeight as ShapingWeight, TextAlign as ShapingAlign,
};

use crate::geom::{blend_pixel_over, BoxGeom};
use crate::media::DecodedImage;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Affine {
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    e: f32,
    f: f32,
}

impl Affine {
    const IDENTITY: Self = Self { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 };

    fn translate(tx: f32, ty: f32) -> Self {
        Self { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: tx, f: ty }
    }

    fn scale(sx: f32, sy: f32) -> Self {
        Self { a: sx, b: 0.0, c: 0.0, d: sy, e: 0.0, f: 0.0 }
    }

    fn rotate(deg: f32) -> Self {
        let (sin, cos) = deg.to_radians().sin_cos();
        Self { a: cos, b: sin, c: -sin, d: cos, e: 0.0, f: 0.0 }
    }

    fn mul(self, rhs: Self) -> Self {
        Self {
            a: self.a * rhs.a + self.c * rhs.b,
            b: self.b * rhs.a + self.d * rhs.b,
            c: self.a * rhs.c + self.c * rhs.d,
            d: self.b * rhs.c + self.d * rhs.d,
            e: self.a * rhs.e + self.c * rhs.f + self.e,
            f: self.b * rhs.e + self.d * rhs.f + self.f,
        }
    }

    fn apply(self, x: f32, y: f32) -> (f32, f32) {
        (self.a * x + self.c * y + self.e, self.b * x + self.d * y + self.f)
    }

    fn is_axis_aligned(self) -> bool {
        self.b.abs() < 1e-6 && self.c.abs() < 1e-6
    }

    fn mean_scale(self) -> f32 {
        (self.a.hypot(self.b) + self.c.hypot(self.d)) * 0.5
    }
}

fn parse_svg_transform(s: &str) -> Affine {
    let mut out = Affine::IDENTITY;
    let mut rest = s;
    while let Some(start) = rest.find(|c: char| c.is_ascii_alphabetic()) {
        rest = &rest[start..];
        let name_end = rest.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(rest.len());
        let (name, after) = rest.split_at(name_end);
        let Some(open) = after.find('(') else { break };
        let args_start = open + 1;
        let (args_str, next) = match after[args_start..].find(')') {
            Some(close) => (&after[args_start..args_start + close], &after[args_start + close + 1..]),
            None => (&after[args_start..], ""),
        };
        let args = parse_nums(args_str);
        rest = next;
        let m = match name {
            "translate" => Affine::translate(args.first().copied().unwrap_or(0.0), args.get(1).copied().unwrap_or(0.0)),
            "scale" => {
                let sx = args.first().copied().unwrap_or(1.0);
                Affine::scale(sx, args.get(1).copied().unwrap_or(sx))
            }
            "rotate" => {
                let r = Affine::rotate(args.first().copied().unwrap_or(0.0));
                if args.len() >= 3 {
                    let (cx, cy) = (args[1], args[2]);
                    Affine::translate(cx, cy).mul(r).mul(Affine::translate(-cx, -cy))
                } else {
                    r
                }
            }
            _ => Affine::IDENTITY,
        };
        out = out.mul(m);
    }
    out
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TextAnchor {
    #[default]
    Start,
    Middle,
    End,
}

#[derive(Clone, Debug)]
struct SvgState {
    fill: Option<String>,
    stroke: Option<String>,
    stroke_width: Option<f32>,
    opacity: f32,
    transform: Affine,
    font_size: Option<f32>,
    font_family: ShapingFamily,
    font_weight: ShapingWeight,
    text_anchor: TextAnchor,
}

impl Default for SvgState {
    fn default() -> Self {
        Self {
            fill: None,
            stroke: None,
            stroke_width: None,
            opacity: 1.0,
            transform: Affine::IDENTITY,
            font_size: None,
            font_family: ShapingFamily::default(),
            font_weight: ShapingWeight::default(),
            text_anchor: TextAnchor::default(),
        }
    }
}

impl SvgState {
    fn with_attrs(&self, attrs: &str) -> Self {
        let mut next = self.clone();
        if let Some(v) = attr_val(attrs, "fill") {
            next.fill = Some(v);
        }
        if let Some(v) = attr_val(attrs, "stroke") {
            next.stroke = Some(v);
        }
        if let Some(v) = attr_f32(attrs, "stroke-width") {
            next.stroke_width = Some(v);
        }
        if let Some(v) = attr_f32(attrs, "opacity") {
            next.opacity *= v.clamp(0.0, 1.0);
        }
        if let Some(t) = attr_val(attrs, "transform") {
            next.transform = next.transform.mul(parse_svg_transform(&t));
        }
        if let Some(v) = attr_f32(attrs, "font-size") {
            next.font_size = Some(v);
        }
        if let Some(v) = attr_val(attrs, "font-family") {
            next.font_family = parse_font_family(&v);
        }
        if let Some(v) = attr_val(attrs, "font-weight") {
            next.font_weight = parse_font_weight(&v);
        }
        if let Some(v) = attr_val(attrs, "text-anchor") {
            next.text_anchor = parse_text_anchor(&v);
        }
        next
    }
}

struct SvgPaint {
    fill: Option<Color>,
    stroke: Option<Color>,
    stroke_w: f32,
}

struct SvgCanvas<'a> {
    px: &'a mut [u8],
    w: u32,
    h: u32,
}

impl SvgCanvas<'_> {
    fn blend(&mut self, x: i32, y: i32, color: Color, alpha: u8) {
        if alpha == 0 || x < 0 || y < 0 || x as u32 >= self.w || y as u32 >= self.h {
            return;
        }
        let i = ((y as usize) * (self.w as usize) + x as usize) * 4;
        if alpha == 255 || self.px[i + 3] == 0 {
            self.px[i..i + 4].copy_from_slice(&[color[0], color[1], color[2], alpha]);
            return;
        }
        let dst: &mut [u8; 4] = (&mut self.px[i..i + 4]).try_into().unwrap();
        blend_pixel_over(dst, color, alpha);
    }

    fn rasterize_coverage(&mut self, bounds: (i32, i32, i32, i32), c: Color, dist: impl Fn(f32, f32) -> f32) {
        let (x0, x1, y0, y1) = bounds;
        for py in y0..y1 {
            let fy = py as f32 + 0.5;
            for gx in x0..x1 {
                let cov = (0.5 - dist(gx as f32 + 0.5, fy)).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend(gx, py, c, (c[3] as f32 * cov + 0.5) as u8);
                }
            }
        }
    }

    fn paint_rrect(&mut self, rect: Rect, r: f32, paint: &SvgPaint) {
        let g = BoxGeom::new(rect, r);
        if let Some(c) = paint.fill {
            let bounds = clamp_grid(rect.x, rect.right(), rect.y, rect.bottom(), 0, self.w, self.h);
            self.rasterize_coverage(bounds, c, |fx, fy| g.sdf(fx, fy));
        }
        if let Some(c) = paint.stroke {
            let half = (paint.stroke_w * 0.5).max(0.5);
            let pad = half.ceil() as i32 + 1;
            let bounds = clamp_grid(rect.x, rect.right(), rect.y, rect.bottom(), pad, self.w, self.h);
            self.rasterize_coverage(bounds, c, |fx, fy| g.sdf(fx, fy).abs() - half);
        }
    }

    fn paint_ellipse(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, paint: &SvgPaint) {
        if rx <= 0.0 || ry <= 0.0 {
            return;
        }
        let min_r = rx.min(ry);
        if let Some(c) = paint.fill {
            let bounds = clamp_grid(cx - rx, cx + rx, cy - ry, cy + ry, 1, self.w, self.h);
            self.rasterize_coverage(bounds, c, |fx, fy| (((fx - cx) / rx).hypot((fy - cy) / ry) - 1.0) * min_r);
        }
        if let Some(c) = paint.stroke {
            let half = (paint.stroke_w * 0.5).max(0.5);
            let (ext_x, ext_y) = (rx + half + 1.0, ry + half + 1.0);
            let bounds = clamp_grid(cx - ext_x, cx + ext_x, cy - ext_y, cy + ext_y, 0, self.w, self.h);
            self.rasterize_coverage(bounds, c, |fx, fy| {
                ((((fx - cx) / rx).hypot((fy - cy) / ry) - 1.0) * min_r).abs() - half
            });
        }
    }

    fn stroke_segment(&mut self, a: (f32, f32), b: (f32, f32), sw: f32, c: Color) {
        let half = (sw * 0.5).max(0.5);
        let pad = half + 1.0;
        let bounds = clamp_grid(
            a.0.min(b.0) - pad,
            a.0.max(b.0) + pad,
            a.1.min(b.1) - pad,
            a.1.max(b.1) + pad,
            0,
            self.w,
            self.h,
        );
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len2 = (dx * dx + dy * dy).max(1e-6);
        self.rasterize_coverage(bounds, c, |fx, fy| {
            let t = (((fx - a.0) * dx + (fy - a.1) * dy) / len2).clamp(0.0, 1.0);
            (fx - (a.0 + dx * t)).hypot(fy - (a.1 + dy * t)) - half
        });
    }

    fn paint_polygon(&mut self, pts: &[(f32, f32)], closed: bool, paint: &SvgPaint) {
        if pts.len() < 2 {
            return;
        }
        if let Some(c) = paint.fill {
            if closed || pts.len() >= 3 {
                self.fill_polygon(pts, c);
            }
        }
        if let Some(c) = paint.stroke {
            for pair in pts.windows(2) {
                self.stroke_segment(pair[0], pair[1], paint.stroke_w, c);
            }
            if closed && pts.len() >= 3 {
                self.stroke_segment(pts[pts.len() - 1], pts[0], paint.stroke_w, c);
            }
        }
    }

    fn fill_polygon(&mut self, pts: &[(f32, f32)], c: Color) {
        if pts.len() < 3 {
            return;
        }
        let (mut min_y, mut max_y) = (f32::INFINITY, f32::NEG_INFINITY);
        for &(_, y) in pts {
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
        let y0 = (min_y.floor() as i32).max(0);
        let y1 = (max_y.ceil() as i32).min(self.h as i32);
        let mut xs = Vec::new();
        const SS: usize = 4;
        let mut row_cov = vec![0u8; self.w as usize];

        for py in y0..y1 {
            row_cov.fill(0);
            for sub in 0..SS {
                let sy = py as f32 + (sub as f32 + 0.5) / SS as f32;
                xs.clear();
                for i in 0..pts.len() {
                    let (x0, y0) = pts[i];
                    let (x1, y1) = pts[(i + 1) % pts.len()];
                    if (y0 <= sy && y1 > sy) || (y1 <= sy && y0 > sy) {
                        xs.push(x0 + (sy - y0) * (x1 - x0) / (y1 - y0));
                    }
                }
                xs.sort_by(|a, b| a.total_cmp(b));
                for pair in xs.as_chunks::<2>().0 {
                    let sx0 = (pair[0].round() as i32).max(0).min(self.w as i32) as usize;
                    let sx1 = (pair[1].round() as i32).max(0).min(self.w as i32) as usize;
                    for cov in &mut row_cov[sx0..sx1] {
                        *cov += 1;
                    }
                }
            }
            for (gx, &cov) in row_cov.iter().enumerate() {
                if cov > 0 {
                    let alpha = ((c[3] as u32 * cov as u32 + (SS as u32 / 2)) / SS as u32) as u8;
                    self.blend(gx as i32, py, c, alpha);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text(
        &mut self,
        text: &str,
        x: f32,
        y: f32,
        font_size: f32,
        anchor: TextAnchor,
        style: ShapingStyle,
        m: Affine,
        color: Color,
    ) {
        if text.is_empty() || font_size <= 0.0 || color[3] == 0 {
            return;
        }
        let mean_scale = m.mean_scale();
        if !mean_scale.is_finite() || mean_scale <= 0.0 {
            return;
        }
        let (tx, ty) = m.apply(x, y);
        let fs = (font_size * mean_scale).max(6.0);
        let shaped = apus_text::shape_text_styled(text, fs, None, ShapingAlign::Start, 1.0, style);
        let anchor_shift = match anchor {
            TextAnchor::Start => 0.0,
            TextAnchor::Middle => -shaped.width * 0.5,
            TextAnchor::End => -shaped.width,
        };
        let ox = tx + anchor_shift;
        let oy = ty - baseline_offset(fs);
        for g in &shaped.glyphs {
            let bx = (ox + g.x).round() as i32;
            let by = (oy + g.y).round() as i32;
            let gw = g.width as usize;
            for row in 0..g.height as usize {
                let py = by + row as i32;
                if py < 0 || py as u32 >= self.h {
                    continue;
                }
                for (col, &mask) in g.pixels[row * gw..(row + 1) * gw].iter().enumerate() {
                    if mask == 0 {
                        continue;
                    }
                    let px = bx + col as i32;
                    if px >= 0 && (px as u32) < self.w {
                        let alpha = ((mask as u16 * color[3] as u16 + 127) / 255) as u8;
                        self.blend(px, py, color, alpha);
                    }
                }
            }
        }
    }
}

pub fn rasterize_svg(svg: &str, target_w: u32, target_h: u32) -> Option<DecodedImage> {
    let w = target_w.max(1);
    let h = target_h.max(1);
    let (mut vx, mut vy, mut vw, mut vh) = (0.0f32, 0.0f32, w as f32, h as f32);
    let mut state = SvgState::default();
    let mut stack: Vec<SvgState> = Vec::new();
    let mut pixels = vec![0u8; (w as usize) * (h as usize) * 4];
    let mut canvas = SvgCanvas { px: &mut pixels, w, h };
    let mut pos = 0usize;
    let bytes = svg.as_bytes();

    while pos < bytes.len() {
        let Some(lt) = svg[pos..].find('<') else { break };
        pos += lt + 1;
        let Some(gt) = svg[pos..].find('>') else { break };
        let raw_body = svg[pos..pos + gt].trim();
        pos += gt + 1;
        if raw_body.starts_with('!') || raw_body.starts_with('?') {
            continue;
        }
        if let Some(rest) = raw_body.strip_prefix('/') {
            if rest.trim() == "g" {
                state = stack.pop().unwrap_or_default();
            }
            continue;
        }
        let self_closing = raw_body.ends_with('/');
        let tag_body = raw_body.trim_end_matches('/').trim();
        let mut parts = tag_body.splitn(2, char::is_whitespace);
        let tag = parts.next().unwrap_or("");
        let attr_str = parts.next().unwrap_or("");

        if tag == "svg" {
            if let Some(vb) = attr_val(attr_str, "viewBox") {
                let nums = parse_nums(&vb);
                if nums.len() >= 4 && nums[2] > 0.0 && nums[3] > 0.0 {
                    (vx, vy, vw, vh) = (nums[0], nums[1], nums[2], nums[3]);
                }
            } else {
                if let Some(sw) = attr_f32(attr_str, "width").filter(|&v| v > 0.0) {
                    vw = sw;
                }
                if let Some(sh) = attr_f32(attr_str, "height").filter(|&v| v > 0.0) {
                    vh = sh;
                }
            }
            state = SvgState::default().with_attrs(attr_str);
            stack.clear();
            continue;
        }
        if tag == "g" {
            if !self_closing {
                stack.push(state.clone());
                state = state.with_attrs(attr_str);
            }
            continue;
        }

        let sx = w as f32 / vw.max(0.001);
        let sy = h as f32 / vh.max(0.001);
        let view = Affine::translate(-vx * sx, -vy * sy).mul(Affine::scale(sx, sy));
        let elem_t = attr_val(attr_str, "transform").map(|t| parse_svg_transform(&t)).unwrap_or(Affine::IDENTITY);
        let m = view.mul(state.transform).mul(elem_t);
        let mean_scale = m.mean_scale();
        let opacity = (state.opacity * attr_f32(attr_str, "opacity").unwrap_or(1.0)).clamp(0.0, 1.0);
        let fill = match attr_val(attr_str, "fill").or_else(|| state.fill.clone()) {
            Some(v) => parse_svg_color(&v, opacity),
            None => Some([0, 0, 0, (255.0 * opacity).round() as u8]),
        };
        let stroke =
            attr_val(attr_str, "stroke").or_else(|| state.stroke.clone()).and_then(|v| parse_svg_color(&v, opacity));
        let stroke_w = attr_f32(attr_str, "stroke-width").or(state.stroke_width).unwrap_or(1.0) * mean_scale;
        let paint = SvgPaint { fill, stroke, stroke_w };

        match tag {
            "rect" => {
                let x = attr_f32(attr_str, "x").unwrap_or(0.0);
                let y = attr_f32(attr_str, "y").unwrap_or(0.0);
                let rw = attr_f32(attr_str, "width").unwrap_or(0.0);
                let rh = attr_f32(attr_str, "height").unwrap_or(0.0);
                let rx = attr_f32(attr_str, "rx").or_else(|| attr_f32(attr_str, "ry")).unwrap_or(0.0);
                if m.is_axis_aligned() {
                    let (x1, y1) = m.apply(x, y);
                    let (x2, y2) = m.apply(x + rw, y + rh);
                    let rect = Rect { x: x1.min(x2), y: y1.min(y2), w: (x2 - x1).abs(), h: (y2 - y1).abs() };
                    canvas.paint_rrect(rect, rx * mean_scale, &paint);
                } else {
                    let corners = [m.apply(x, y), m.apply(x + rw, y), m.apply(x + rw, y + rh), m.apply(x, y + rh)];
                    canvas.paint_polygon(&corners, true, &paint);
                }
            }
            "circle" => {
                let (cx, cy) =
                    m.apply(attr_f32(attr_str, "cx").unwrap_or(0.0), attr_f32(attr_str, "cy").unwrap_or(0.0));
                let r = attr_f32(attr_str, "r").unwrap_or(0.0) * mean_scale;
                canvas.paint_ellipse(cx, cy, r, r, &paint);
            }
            "ellipse" => {
                let (ucx, ucy) = (attr_f32(attr_str, "cx").unwrap_or(0.0), attr_f32(attr_str, "cy").unwrap_or(0.0));
                let (urx, ury) = (attr_f32(attr_str, "rx").unwrap_or(0.0), attr_f32(attr_str, "ry").unwrap_or(0.0));
                if m.is_axis_aligned() {
                    let (cx, cy) = m.apply(ucx, ucy);
                    canvas.paint_ellipse(cx, cy, urx * m.a.abs(), ury * m.d.abs(), &paint);
                } else {
                    let pts: Vec<(f32, f32)> = (0..32)
                        .map(|i| {
                            let a = (i as f32 / 32.0) * std::f32::consts::TAU;
                            m.apply(ucx + urx * a.cos(), ucy + ury * a.sin())
                        })
                        .collect();
                    canvas.paint_polygon(&pts, true, &paint);
                }
            }
            "line" => {
                if let Some(c) = stroke {
                    let p0 = m.apply(attr_f32(attr_str, "x1").unwrap_or(0.0), attr_f32(attr_str, "y1").unwrap_or(0.0));
                    let p1 = m.apply(attr_f32(attr_str, "x2").unwrap_or(0.0), attr_f32(attr_str, "y2").unwrap_or(0.0));
                    canvas.stroke_segment(p0, p1, stroke_w, c);
                }
            }
            "polygon" | "polyline" => {
                if let Some(pts_str) = attr_val(attr_str, "points") {
                    let pts: Vec<(f32, f32)> =
                        parse_nums(&pts_str).as_chunks::<2>().0.iter().map(|p| m.apply(p[0], p[1])).collect();
                    canvas.paint_polygon(&pts, tag == "polygon", &paint);
                }
            }
            "path" => {
                if let Some(d) = attr_val(attr_str, "d") {
                    for (pts, closed) in parse_svg_path(&d) {
                        let mapped: Vec<(f32, f32)> = pts.into_iter().map(|(x, y)| m.apply(x, y)).collect();
                        canvas.paint_polygon(&mapped, closed, &paint);
                    }
                }
            }
            "text" => {
                if self_closing {
                    continue;
                }
                let (raw, next_pos) = match svg[pos..].find("</text>") {
                    Some(end) => (&svg[pos..pos + end], pos + end + "</text>".len()),
                    None => (&svg[pos..], bytes.len()),
                };
                pos = next_pos;
                let content = collapse_svg_whitespace(&decode_svg_entities(&strip_svg_tags(raw)));
                if content.is_empty() {
                    continue;
                }
                if let Some(c) = fill {
                    let font_size = attr_f32(attr_str, "font-size").or(state.font_size).unwrap_or(16.0);
                    let style = ShapingStyle {
                        family: attr_val(attr_str, "font-family")
                            .map(|v| parse_font_family(&v))
                            .unwrap_or(state.font_family),
                        weight: attr_val(attr_str, "font-weight")
                            .map(|v| parse_font_weight(&v))
                            .unwrap_or(state.font_weight),
                    };
                    let anchor =
                        attr_val(attr_str, "text-anchor").map(|v| parse_text_anchor(&v)).unwrap_or(state.text_anchor);
                    canvas.draw_text(
                        &content,
                        attr_f32(attr_str, "x").unwrap_or(0.0),
                        attr_f32(attr_str, "y").unwrap_or(0.0),
                        font_size,
                        anchor,
                        style,
                        m,
                        c,
                    );
                }
            }
            _ => {}
        }
    }

    Some(DecodedImage { width: w, height: h, pixels: Arc::from(pixels) })
}

fn clamp_grid(x0: f32, x1: f32, y0: f32, y1: f32, pad: i32, w: u32, h: u32) -> (i32, i32, i32, i32) {
    (
        (x0.floor() as i32 - pad).max(0),
        (x1.ceil() as i32 + pad).min(w as i32),
        (y0.floor() as i32 - pad).max(0),
        (y1.ceil() as i32 + pad).min(h as i32),
    )
}

fn attr_val(attrs: &str, name: &str) -> Option<String> {
    let mut rest = attrs;
    while let Some(eq) = rest.find('=') {
        let key = rest[..eq].split_whitespace().last().unwrap_or("");
        let after = rest[eq + 1..].trim_start();
        let quote = after.as_bytes().first().copied()?;
        if quote != b'"' && quote != b'\'' {
            return None;
        }
        let inner = &after[1..];
        let end = inner.find(quote as char)?;
        if key == name {
            return Some(inner[..end].to_string());
        }
        rest = &inner[end + 1..];
    }
    None
}

fn attr_f32(attrs: &str, name: &str) -> Option<f32> {
    attr_val(attrs, name)?.trim().trim_end_matches("px").parse::<f32>().ok()
}

fn scan_f32(s: &str, i: &mut usize) -> Option<f32> {
    let b = s.as_bytes();
    let start = *i;
    if matches!(b[*i], b'-' | b'+') {
        *i += 1;
    }
    let mut seen_dot = false;
    while *i < b.len() {
        match b[*i] {
            b'0'..=b'9' => *i += 1,
            b'.' if !seen_dot => {
                seen_dot = true;
                *i += 1;
            }
            _ => break,
        }
    }
    s[start..*i].parse::<f32>().ok()
}

fn parse_nums(s: &str) -> Vec<f32> {
    let mut out = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        while i < b.len() && !matches!(b[i], b'0'..=b'9' | b'-' | b'+' | b'.') {
            i += 1;
        }
        if i >= b.len() {
            break;
        }
        if let Some(v) = scan_f32(s, &mut i) {
            out.push(v);
        }
    }
    out
}

fn parse_svg_color(s: &str, opacity: f32) -> Option<Color> {
    let t = s.trim();
    let mut c = match t {
        "none" | "transparent" => return None,
        "white" => [255, 255, 255, 255],
        "black" => [0, 0, 0, 255],
        _ => {
            let h = t.strip_prefix('#')?;
            let b = h.as_bytes();
            let nib = |x: u8| (x as char).to_digit(16).map(|d| (d * 17) as u8);
            let byte =
                |hi: u8, lo: u8| Some(((hi as char).to_digit(16)? as u8) * 16 + ((lo as char).to_digit(16)? as u8));
            match b.len() {
                3 => [nib(b[0])?, nib(b[1])?, nib(b[2])?, 255],
                6 => [byte(b[0], b[1])?, byte(b[2], b[3])?, byte(b[4], b[5])?, 255],
                8 => [byte(b[0], b[1])?, byte(b[2], b[3])?, byte(b[4], b[5])?, byte(b[6], b[7])?],
                _ => return None,
            }
        }
    };
    c[3] = (c[3] as f32 * opacity + 0.5).clamp(0.0, 255.0) as u8;
    (c[3] > 0).then_some(c)
}

pub(crate) fn parse_font_family(s: &str) -> ShapingFamily {
    let t = s.trim().trim_matches(|c| c == '\'' || c == '"').to_ascii_lowercase();
    if t.contains("mono") || t.contains("courier") || t.contains("consolas") {
        ShapingFamily::Monospace
    } else {
        ShapingFamily::SansSerif
    }
}

pub(crate) fn parse_font_weight(s: &str) -> ShapingWeight {
    let t = s.trim().to_ascii_lowercase();
    match t.as_str() {
        "bold" | "bolder" => ShapingWeight::Bold,
        _ => match t.parse::<u32>() {
            Ok(n) if n >= 600 => ShapingWeight::Bold,
            _ => ShapingWeight::Normal,
        },
    }
}

pub(crate) fn parse_text_anchor(s: &str) -> TextAnchor {
    match s.trim().to_ascii_lowercase().as_str() {
        "middle" => TextAnchor::Middle,
        "end" => TextAnchor::End,
        _ => TextAnchor::Start,
    }
}

pub(crate) fn strip_svg_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(lt) = rest.find('<') {
        out.push_str(&rest[..lt]);
        let after = &rest[lt..];
        match after.find('>') {
            Some(gt) => rest = &after[gt + 1..],
            None => {
                rest = "";
                break;
            }
        }
    }
    out.push_str(rest);
    out
}

pub(crate) fn decode_svg_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let Some(semi) = after.find(';') else {
            out.push_str(&rest[amp..]);
            return out;
        };
        let entity = &after[..semi];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                u32::from_str_radix(&entity[2..], 16).ok().and_then(char::from_u32)
            }
            _ if entity.starts_with('#') => entity[1..].parse::<u32>().ok().and_then(char::from_u32),
            _ => None,
        };
        if let Some(ch) = decoded {
            out.push(ch);
            rest = &after[semi + 1..];
        } else {
            out.push('&');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

pub(crate) fn collapse_svg_whitespace(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut pending_space = false;
    for ch in s.chars() {
        if ch.is_whitespace() {
            pending_space = !out.is_empty();
        } else {
            if pending_space {
                out.push(' ');
                pending_space = false;
            }
            out.push(ch);
        }
    }
    out
}

fn baseline_offset(font_size: f32) -> f32 {
    let fs = font_size.max(6.0);
    let lh = apus_text::line_height(fs);
    ((lh + 0.828125 * fs) * 0.5).trunc()
}

fn parse_svg_path(d: &str) -> Vec<(Vec<(f32, f32)>, bool)> {
    let mut subpaths = Vec::new();
    let mut cur_pts: Vec<(f32, f32)> = Vec::new();
    let (mut cx, mut cy, mut sx, mut sy) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let b = d.as_bytes();
    let mut i = 0;
    let mut cmd = b' ';

    let next_num = |i: &mut usize| -> Option<f32> {
        while *i < b.len() && matches!(b[*i], b' ' | b',' | b'\t' | b'\n' | b'\r') {
            *i += 1;
        }
        if *i >= b.len() || !matches!(b[*i], b'0'..=b'9' | b'-' | b'+' | b'.') {
            return None;
        }
        scan_f32(d, i)
    };

    while i < b.len() {
        while i < b.len() && matches!(b[i], b' ' | b',' | b'\t' | b'\n' | b'\r') {
            i += 1;
        }
        if i >= b.len() {
            break;
        }
        if b[i].is_ascii_alphabetic() {
            cmd = b[i];
            i += 1;
        }
        match cmd {
            b'M' | b'm' | b'L' | b'l' => {
                if matches!(cmd, b'M' | b'm') && !cur_pts.is_empty() {
                    subpaths.push((std::mem::take(&mut cur_pts), false));
                }
                let (Some(x), Some(y)) = (next_num(&mut i), next_num(&mut i)) else { break };
                if cmd.is_ascii_lowercase() {
                    cx += x;
                    cy += y;
                } else {
                    cx = x;
                    cy = y;
                }
                if matches!(cmd, b'M' | b'm') {
                    (sx, sy) = (cx, cy);
                    cmd = if cmd == b'm' { b'l' } else { b'L' };
                }
                cur_pts.push((cx, cy));
            }
            b'H' | b'h' => {
                let Some(x) = next_num(&mut i) else { break };
                cx = if cmd == b'h' { cx + x } else { x };
                cur_pts.push((cx, cy));
            }
            b'V' | b'v' => {
                let Some(y) = next_num(&mut i) else { break };
                cy = if cmd == b'v' { cy + y } else { y };
                cur_pts.push((cx, cy));
            }
            b'Q' | b'q' => {
                let (Some(x1), Some(y1), Some(x2), Some(y2)) =
                    (next_num(&mut i), next_num(&mut i), next_num(&mut i), next_num(&mut i))
                else {
                    break;
                };
                let (p1x, p1y, p2x, p2y) =
                    if cmd == b'q' { (cx + x1, cy + y1, cx + x2, cy + y2) } else { (x1, y1, x2, y2) };
                for s in 1..=8 {
                    let t = s as f32 / 8.0;
                    let u = 1.0 - t;
                    cur_pts.push((
                        u * u * cx + 2.0 * u * t * p1x + t * t * p2x,
                        u * u * cy + 2.0 * u * t * p1y + t * t * p2y,
                    ));
                }
                (cx, cy) = (p2x, p2y);
            }
            b'C' | b'c' => {
                let (Some(x1), Some(y1), Some(x2), Some(y2), Some(x3), Some(y3)) = (
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                ) else {
                    break;
                };
                let (p1x, p1y, p2x, p2y, p3x, p3y) = if cmd == b'c' {
                    (cx + x1, cy + y1, cx + x2, cy + y2, cx + x3, cy + y3)
                } else {
                    (x1, y1, x2, y2, x3, y3)
                };
                for s in 1..=10 {
                    let t = s as f32 / 10.0;
                    let u = 1.0 - t;
                    cur_pts.push((
                        u * u * u * cx + 3.0 * u * u * t * p1x + 3.0 * u * t * t * p2x + t * t * t * p3x,
                        u * u * u * cy + 3.0 * u * u * t * p1y + 3.0 * u * t * t * p2y + t * t * t * p3y,
                    ));
                }
                (cx, cy) = (p3x, p3y);
            }
            b'Z' | b'z' => {
                (cx, cy) = (sx, sy);
                if !cur_pts.is_empty() {
                    subpaths.push((std::mem::take(&mut cur_pts), true));
                }
                cmd = b' ';
            }
            _ => i += 1,
        }
    }
    if !cur_pts.is_empty() {
        subpaths.push((cur_pts, false));
    }
    subpaths
}
