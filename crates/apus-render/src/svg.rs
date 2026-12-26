use std::sync::Arc;

use apus_gpu::{Color, Rect};
use apus_text::{
    FontFamily as ShapingFamily, FontStyle as ShapingStyle, FontWeight as ShapingWeight, TextAlign as ShapingAlign,
};

use crate::geom::{blend_pixel_over, BoxGeom};
use crate::media::DecodedImage;

#[derive(Clone, Copy, Debug)]
struct Affine([f32; 6]);

impl Affine {
    const IDENTITY: Self = Self([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    fn translate(tx: f32, ty: f32) -> Self {
        Self([1.0, 0.0, 0.0, 1.0, tx, ty])
    }

    fn scale(sx: f32, sy: f32) -> Self {
        Self([sx, 0.0, 0.0, sy, 0.0, 0.0])
    }

    fn rotate(deg: f32) -> Self {
        let (sin, cos) = deg.to_radians().sin_cos();
        Self([cos, sin, -sin, cos, 0.0, 0.0])
    }

    fn mul(self, r: Self) -> Self {
        let (a, b, c, d, e, f) = (self.0[0], self.0[1], self.0[2], self.0[3], self.0[4], self.0[5]);
        Self([
            a * r.0[0] + c * r.0[1],
            b * r.0[0] + d * r.0[1],
            a * r.0[2] + c * r.0[3],
            b * r.0[2] + d * r.0[3],
            a * r.0[4] + c * r.0[5] + e,
            b * r.0[4] + d * r.0[5] + f,
        ])
    }

    fn apply(self, x: f32, y: f32) -> (f32, f32) {
        (self.0[0] * x + self.0[2] * y + self.0[4], self.0[1] * x + self.0[3] * y + self.0[5])
    }

    fn is_axis_aligned(self) -> bool {
        self.0[1].abs() < 1e-6 && self.0[2].abs() < 1e-6
    }

    fn mean_scale(self) -> f32 {
        (self.0[0].hypot(self.0[1]) + self.0[2].hypot(self.0[3])) * 0.5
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
        let tail = &after[open + 1..];
        let (args_str, next) = tail.find(')').map_or((tail, ""), |close| (&tail[..close], &tail[close + 1..]));
        let args = parse_nums(args_str);
        rest = next;
        let arg = |i: usize, default: f32| args.get(i).copied().unwrap_or(default);
        let m = match name {
            "translate" => Affine::translate(arg(0, 0.0), arg(1, 0.0)),
            "scale" => {
                let sx = arg(0, 1.0);
                Affine::scale(sx, arg(1, sx))
            }
            "rotate" if args.len() >= 3 => {
                let r = Affine::rotate(args[0]);
                Affine::translate(args[1], args[2]).mul(r).mul(Affine::translate(-args[1], -args[2]))
            }
            "rotate" => Affine::rotate(arg(0, 0.0)),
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

struct Attrs<'a>(Vec<(&'a str, &'a str)>);

impl<'a> Attrs<'a> {
    fn parse(s: &'a str) -> Self {
        let mut out = Vec::new();
        let mut rest = s;
        while let Some(eq) = rest.find('=') {
            let key = rest[..eq].split_whitespace().last().unwrap_or("");
            let after = rest[eq + 1..].trim_start();
            let quote = match after.as_bytes().first().copied() {
                Some(q @ (b'"' | b'\'')) => q,
                _ => break,
            };
            let inner = &after[1..];
            let Some(end) = inner.find(quote as char) else { break };
            out.push((key, &inner[..end]));
            rest = &inner[end + 1..];
        }
        Self(out)
    }

    fn get(&self, name: &str) -> Option<&'a str> {
        self.0.iter().find_map(|&(k, v)| (k == name).then_some(v))
    }

    fn f32(&self, name: &str) -> Option<f32> {
        self.get(name)?.trim().trim_end_matches("px").parse::<f32>().ok()
    }
}

impl SvgState {
    fn with_attrs(&self, attrs: &Attrs<'_>) -> Self {
        let mut next = self.clone();
        if let Some(v) = attrs.get("fill") {
            next.fill = Some(v.to_string());
        }
        if let Some(v) = attrs.get("stroke") {
            next.stroke = Some(v.to_string());
        }
        if let Some(v) = attrs.f32("stroke-width") {
            next.stroke_width = Some(v);
        }
        if let Some(v) = attrs.f32("opacity") {
            next.opacity *= v.clamp(0.0, 1.0);
        }
        if let Some(t) = attrs.get("transform") {
            next.transform = next.transform.mul(parse_svg_transform(t));
        }
        if let Some(v) = attrs.f32("font-size") {
            next.font_size = Some(v);
        }
        if let Some(v) = attrs.get("font-family") {
            next.font_family = parse_font_family(v);
        }
        if let Some(v) = attrs.get("font-weight") {
            next.font_weight = parse_font_weight(v);
        }
        if let Some(v) = attrs.get("text-anchor") {
            next.text_anchor = parse_text_anchor(v);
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

    fn cover(&mut self, bounds: (i32, i32, i32, i32), c: Color, dist: impl Fn(f32, f32) -> f32) {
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

    fn paint_shape(
        &mut self,
        paint: &SvgPaint,
        fill_bounds: (f32, f32, f32, f32, i32),
        dist: impl Fn(f32, f32) -> f32,
        stroke_bounds: (f32, f32, f32, f32, i32, f32),
    ) {
        if let Some(c) = paint.fill {
            let (x0, x1, y0, y1, pad) = fill_bounds;
            let b = clamp_grid(x0, x1, y0, y1, pad, self.w, self.h);
            self.cover(b, c, &dist);
        }
        if let Some(c) = paint.stroke {
            let (x0, x1, y0, y1, pad, half) = stroke_bounds;
            let b = clamp_grid(x0, x1, y0, y1, pad, self.w, self.h);
            self.cover(b, c, |fx, fy| dist(fx, fy).abs() - half);
        }
    }

    fn paint_rrect(&mut self, rect: Rect, r: f32, paint: &SvgPaint) {
        let g = BoxGeom::new(rect, r);
        let (x0, x1, y0, y1) = (rect.x, rect.right(), rect.y, rect.bottom());
        let half = (paint.stroke_w * 0.5).max(0.5);
        let pad = half.ceil() as i32 + 1;
        self.paint_shape(paint, (x0, x1, y0, y1, 0), |fx, fy| g.sdf(fx, fy), (x0, x1, y0, y1, pad, half));
    }

    fn paint_ellipse(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, paint: &SvgPaint) {
        if rx <= 0.0 || ry <= 0.0 {
            return;
        }
        let min_r = rx.min(ry);
        let dist = |fx: f32, fy: f32| (((fx - cx) / rx).hypot((fy - cy) / ry) - 1.0) * min_r;
        let half = (paint.stroke_w * 0.5).max(0.5);
        let (ex, ey) = (rx + half + 1.0, ry + half + 1.0);
        self.paint_shape(
            paint,
            (cx - rx, cx + rx, cy - ry, cy + ry, 1),
            dist,
            (cx - ex, cx + ex, cy - ey, cy + ey, 0, half),
        );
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
        self.cover(bounds, c, |fx, fy| {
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
            let sw = paint.stroke_w;
            for pair in pts.windows(2) {
                self.stroke_segment(pair[0], pair[1], sw, c);
            }
            if closed && pts.len() >= 3 {
                self.stroke_segment(pts[pts.len() - 1], pts[0], sw, c);
            }
        }
    }

    fn fill_polygon(&mut self, pts: &[(f32, f32)], c: Color) {
        if pts.len() < 3 {
            return;
        }
        let (mut min_y, mut max_y) = (f32::INFINITY, f32::NEG_INFINITY);
        for &(_, y) in pts {
            (min_y, max_y) = (min_y.min(y), max_y.max(y));
        }
        let (y0, y1) = ((min_y.floor() as i32).max(0), (max_y.ceil() as i32).min(self.h as i32));
        let mut xs = Vec::new();
        const SS: usize = 4;
        let mut row_cov = vec![0u8; self.w as usize];
        for py in y0..y1 {
            row_cov.fill(0);
            for sub in 0..SS {
                let sy = py as f32 + (sub as f32 + 0.5) / SS as f32;
                xs.clear();
                for (i, &(ax, ay)) in pts.iter().enumerate() {
                    let (bx, by) = pts[(i + 1) % pts.len()];
                    if (ay <= sy && by > sy) || (by <= sy && ay > sy) {
                        xs.push(ax + (sy - ay) * (bx - ax) / (by - ay));
                    }
                }
                xs.sort_by(|a, b| a.total_cmp(b));
                for pair in xs.as_chunks::<2>().0 {
                    let sx0 = (pair[0].round() as i32).clamp(0, self.w as i32) as usize;
                    let sx1 = (pair[1].round() as i32).clamp(0, self.w as i32) as usize;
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
        content: &str,
        x: f32,
        y: f32,
        font_size: f32,
        anchor: TextAnchor,
        style: ShapingStyle,
        m: Affine,
        color: Color,
    ) {
        if content.is_empty() || font_size <= 0.0 || color[3] == 0 {
            return;
        }
        let mean_scale = m.mean_scale();
        if !mean_scale.is_finite() || mean_scale <= 0.0 {
            return;
        }
        let (tx, ty) = m.apply(x, y);
        let fs = (font_size * mean_scale).max(6.0);
        let shaped = apus_text::shape_text_styled(content, fs, None, ShapingAlign::Start, 1.0, style);
        let anchor_shift = match anchor {
            TextAnchor::Start => 0.0,
            TextAnchor::Middle => -shaped.width * 0.5,
            TextAnchor::End => -shaped.width,
        };
        let (ox, oy) = (tx + anchor_shift, ty - baseline_offset(fs));
        for g in &shaped.glyphs {
            let (bx, by, gw) = ((ox + g.x).round() as i32, (oy + g.y).round() as i32, g.width as usize);
            for row in 0..g.height as usize {
                let py = by + row as i32;
                if py < 0 || py as u32 >= self.h {
                    continue;
                }
                for (col, &mask) in g.pixels[row * gw..(row + 1) * gw].iter().enumerate() {
                    let px = bx + col as i32;
                    if mask == 0 || px < 0 || px as u32 >= self.w {
                        continue;
                    }
                    self.blend(px, py, color, ((mask as u16 * color[3] as u16 + 127) / 255) as u8);
                }
            }
        }
    }
}

pub fn rasterize_svg(svg: &str, target_w: u32, target_h: u32) -> Option<DecodedImage> {
    let (w, h) = (target_w.max(1), target_h.max(1));
    let (mut vx, mut vy, mut vw, mut vh) = (0.0f32, 0.0f32, w as f32, h as f32);
    let mut state = SvgState::default();
    let mut stack: Vec<SvgState> = Vec::new();
    let mut pixels = vec![0u8; (w as usize) * (h as usize) * 4];
    let mut canvas = SvgCanvas { px: &mut pixels, w, h };
    let (mut pos, bytes) = (0usize, svg.as_bytes());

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
        let (tag, attr_str) = tag_body.split_once(char::is_whitespace).unwrap_or((tag_body, ""));
        let attrs = Attrs::parse(attr_str);

        if tag == "svg" {
            if let Some(vb) = attrs.get("viewBox") {
                let nums = parse_nums(vb);
                if nums.len() >= 4 && nums[2] > 0.0 && nums[3] > 0.0 {
                    (vx, vy, vw, vh) = (nums[0], nums[1], nums[2], nums[3]);
                }
            } else {
                if let Some(sw) = attrs.f32("width").filter(|&v| v > 0.0) {
                    vw = sw;
                }
                if let Some(sh) = attrs.f32("height").filter(|&v| v > 0.0) {
                    vh = sh;
                }
            }
            state = SvgState::default().with_attrs(&attrs);
            stack.clear();
            continue;
        }
        if tag == "g" {
            if !self_closing {
                stack.push(state.clone());
                state = state.with_attrs(&attrs);
            }
            continue;
        }
        let (sx, sy) = (w as f32 / vw.max(0.001), h as f32 / vh.max(0.001));
        let view = Affine::translate(-vx * sx, -vy * sy).mul(Affine::scale(sx, sy));
        let elem_t = attrs.get("transform").map(parse_svg_transform).unwrap_or(Affine::IDENTITY);
        let m = view.mul(state.transform).mul(elem_t);
        let mean_scale = m.mean_scale();
        let opacity = (state.opacity * attrs.f32("opacity").unwrap_or(1.0)).clamp(0.0, 1.0);
        let fill = match attrs.get("fill").or(state.fill.as_deref()) {
            Some(v) => parse_svg_color(v, opacity),
            None => Some([0, 0, 0, (255.0 * opacity).round() as u8]),
        };
        let stroke = attrs.get("stroke").or(state.stroke.as_deref()).and_then(|v| parse_svg_color(v, opacity));
        let stroke_w = attrs.f32("stroke-width").or(state.stroke_width).unwrap_or(1.0) * mean_scale;
        let paint = SvgPaint { fill, stroke, stroke_w };
        let a = |name: &str| attrs.f32(name).unwrap_or(0.0);

        match tag {
            "rect" => {
                let (x, y, rw, rh) = (a("x"), a("y"), a("width"), a("height"));
                let rx = attrs.f32("rx").or_else(|| attrs.f32("ry")).unwrap_or(0.0);
                if m.is_axis_aligned() {
                    let ((x1, y1), (x2, y2)) = (m.apply(x, y), m.apply(x + rw, y + rh));
                    let rect = Rect { x: x1.min(x2), y: y1.min(y2), w: (x2 - x1).abs(), h: (y2 - y1).abs() };
                    canvas.paint_rrect(rect, rx * mean_scale, &paint);
                } else {
                    let corners = [m.apply(x, y), m.apply(x + rw, y), m.apply(x + rw, y + rh), m.apply(x, y + rh)];
                    canvas.paint_polygon(&corners, true, &paint);
                }
            }
            "circle" => {
                let (cx, cy) = m.apply(a("cx"), a("cy"));
                let r = a("r") * mean_scale;
                canvas.paint_ellipse(cx, cy, r, r, &paint);
            }
            "ellipse" => {
                let (ucx, ucy, urx, ury) = (a("cx"), a("cy"), a("rx"), a("ry"));
                if m.is_axis_aligned() {
                    let (cx, cy) = m.apply(ucx, ucy);
                    canvas.paint_ellipse(cx, cy, urx * m.0[0].abs(), ury * m.0[3].abs(), &paint);
                } else {
                    let pts: Vec<(f32, f32)> = (0..32)
                        .map(|i| {
                            let t = (i as f32 / 32.0) * std::f32::consts::TAU;
                            m.apply(ucx + urx * t.cos(), ucy + ury * t.sin())
                        })
                        .collect();
                    canvas.paint_polygon(&pts, true, &paint);
                }
            }
            "line" => {
                if let Some(c) = stroke {
                    canvas.stroke_segment(m.apply(a("x1"), a("y1")), m.apply(a("x2"), a("y2")), stroke_w, c);
                }
            }
            "polygon" | "polyline" => {
                if let Some(s) = attrs.get("points") {
                    let pts: Vec<(f32, f32)> =
                        parse_nums(s).as_chunks::<2>().0.iter().map(|p| m.apply(p[0], p[1])).collect();
                    canvas.paint_polygon(&pts, tag == "polygon", &paint);
                }
            }
            "path" => {
                if let Some(d) = attrs.get("d") {
                    for (pts, closed) in parse_svg_path(d) {
                        let mapped: Vec<(f32, f32)> = pts.into_iter().map(|(x, y)| m.apply(x, y)).collect();
                        canvas.paint_polygon(&mapped, closed, &paint);
                    }
                }
            }
            "text" if !self_closing => {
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
                    let font_size = attrs.f32("font-size").or(state.font_size).unwrap_or(16.0);
                    let style = ShapingStyle {
                        typography: Default::default(),
                        family: attrs.get("font-family").map(parse_font_family).unwrap_or(state.font_family),
                        weight: attrs.get("font-weight").map(parse_font_weight).unwrap_or(state.font_weight),
                    };
                    let anchor = attrs.get("text-anchor").map(parse_text_anchor).unwrap_or(state.text_anchor);
                    canvas.draw_text(&content, a("x"), a("y"), font_size, anchor, style, m, c);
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
    let b = s.as_bytes();
    let (mut out, mut i) = (Vec::new(), 0);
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
    let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let byte = |hi: u8, lo: u8| Some(hex(hi)? * 16 + hex(lo)?);
    let mut c = match t {
        "none" | "transparent" => return None,
        "white" => [255, 255, 255, 255],
        "black" => [0, 0, 0, 255],
        _ => {
            let b = t.strip_prefix('#')?.as_bytes();
            match b.len() {
                3 => [hex(b[0])? * 17, hex(b[1])? * 17, hex(b[2])? * 17, 255],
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
    if ["mono", "courier", "consolas"].iter().any(|m| t.contains(m)) {
        ShapingFamily::Monospace
    } else {
        ShapingFamily::SansSerif
    }
}

pub(crate) fn parse_font_weight(s: &str) -> ShapingWeight {
    let t = s.trim().to_ascii_lowercase();
    if matches!(t.as_str(), "bold" | "bolder") || t.parse::<u32>().is_ok_and(|n| n >= 600) {
        ShapingWeight::Bold
    } else {
        ShapingWeight::Normal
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
        match rest[lt..].find('>') {
            Some(gt) => rest = &rest[lt + gt + 1..],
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
            _ => {
                let code = if let Some(h) = entity.strip_prefix("#x").or_else(|| entity.strip_prefix("#X")) {
                    u32::from_str_radix(h, 16).ok()
                } else {
                    entity.strip_prefix('#').and_then(|d| d.parse::<u32>().ok())
                };
                code.and_then(char::from_u32)
            }
        };
        match decoded {
            Some(ch) => {
                out.push(ch);
                rest = &after[semi + 1..];
            }
            None => {
                out.push('&');
                rest = after;
            }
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
    ((apus_text::line_height(fs) + 0.828125 * fs) * 0.5).trunc()
}

fn parse_svg_path(d: &str) -> Vec<(Vec<(f32, f32)>, bool)> {
    let mut subpaths = Vec::new();
    let mut cur_pts: Vec<(f32, f32)> = Vec::new();
    let (mut cx, mut cy, mut sx, mut sy) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let b = d.as_bytes();
    let (mut i, mut cmd) = (0, b' ');
    let whitespace = |c: u8| matches!(c, b' ' | b',' | b'\t' | b'\n' | b'\r');
    let next_num = |i: &mut usize| -> Option<f32> {
        while *i < b.len() && whitespace(b[*i]) {
            *i += 1;
        }
        if *i >= b.len() || !matches!(b[*i], b'0'..=b'9' | b'-' | b'+' | b'.') {
            return None;
        }
        scan_f32(d, i)
    };
    let read = |i: &mut usize, a: &mut [f32]| -> Option<()> {
        for v in a {
            *v = next_num(i)?;
        }
        Some(())
    };
    while i < b.len() {
        while i < b.len() && whitespace(b[i]) {
            i += 1;
        }
        if i >= b.len() {
            break;
        }
        if b[i].is_ascii_alphabetic() {
            cmd = b[i];
            i += 1;
        }
        let rel = cmd.is_ascii_lowercase();
        let off = |v: f32, base: f32| if rel { base + v } else { v };
        let mut a = [0.0f32; 6];
        let n = match cmd {
            b'M' | b'm' => 2,
            b'L' | b'l' => 2,
            b'H' | b'h' | b'V' | b'v' => 1,
            b'Q' | b'q' => 4,
            b'C' | b'c' => 6,
            b'Z' | b'z' => {
                (cx, cy) = (sx, sy);
                if !cur_pts.is_empty() {
                    subpaths.push((std::mem::take(&mut cur_pts), true));
                }
                cmd = b' ';
                continue;
            }
            _ => {
                i += 1;
                continue;
            }
        };
        if read(&mut i, &mut a[..n]).is_none() {
            break;
        }
        match cmd {
            b'M' | b'm' => {
                if !cur_pts.is_empty() {
                    subpaths.push((std::mem::take(&mut cur_pts), false));
                }
                (cx, cy) = (off(a[0], cx), off(a[1], cy));
                (sx, sy) = (cx, cy);
                cmd = if cmd == b'm' { b'l' } else { b'L' };
            }
            b'L' | b'l' => (cx, cy) = (off(a[0], cx), off(a[1], cy)),
            b'H' | b'h' => cx = off(a[0], cx),
            b'V' | b'v' => cy = off(a[0], cy),
            b'Q' | b'q' => {
                let (p1x, p1y, p2x, p2y) = (off(a[0], cx), off(a[1], cy), off(a[2], cx), off(a[3], cy));
                for s in 1..8 {
                    let t = s as f32 / 8.0;
                    let u = 1.0 - t;
                    cur_pts.push((
                        u * u * cx + 2.0 * u * t * p1x + t * t * p2x,
                        u * u * cy + 2.0 * u * t * p1y + t * t * p2y,
                    ));
                }
                (cx, cy) = (p2x, p2y);
            }
            _ => {
                let (p1x, p1y, p2x, p2y, p3x, p3y) =
                    (off(a[0], cx), off(a[1], cy), off(a[2], cx), off(a[3], cy), off(a[4], cx), off(a[5], cy));
                for s in 1..10 {
                    let t = s as f32 / 10.0;
                    let u = 1.0 - t;
                    cur_pts.push((
                        u * u * u * cx + 3.0 * u * u * t * p1x + 3.0 * u * t * t * p2x + t * t * t * p3x,
                        u * u * u * cy + 3.0 * u * u * t * p1y + 3.0 * u * t * t * p2y + t * t * t * p3y,
                    ));
                }
                (cx, cy) = (p3x, p3y);
            }
        }
        cur_pts.push((cx, cy));
    }
    if !cur_pts.is_empty() {
        subpaths.push((cur_pts, false));
    }
    subpaths
}
