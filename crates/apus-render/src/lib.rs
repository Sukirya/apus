pub mod media;

use std::collections::HashMap;
use std::sync::Arc;

use apus_gpu::{
    AlphaAtlas, Color, DrawCmd, FontFamily as GpuFontFamily, FontWeight as GpuFontWeight, GpuFrame,
    GpuQuad, ObjectFit, Rect, Renderer, SurfaceDesc, TextAlign, TextRun,
};
use apus_text::{
    FontFamily as ShapingFamily, FontStyle as ShapingStyle, FontWeight as ShapingWeight, GlyphKey,
    ShapedText, TextAlign as ShapingAlign,
};

fn to_shaping_align(align: TextAlign) -> ShapingAlign {
    match align {
        TextAlign::Start => ShapingAlign::Start,
        TextAlign::Center => ShapingAlign::Center,
        TextAlign::End => ShapingAlign::End,
    }
}

fn to_shaping_style(run: &TextRun) -> ShapingStyle {
    ShapingStyle {
        family: match run.font_family {
            GpuFontFamily::SansSerif => ShapingFamily::SansSerif,
            GpuFontFamily::Monospace => ShapingFamily::Monospace,
        },
        weight: match run.font_weight {
            GpuFontWeight::Normal => ShapingWeight::Normal,
            GpuFontWeight::Bold => ShapingWeight::Bold,
        },
    }
}

#[inline(always)]
fn div255(x: u32) -> u8 {
    ((x + 1 + (x >> 8)) >> 8) as u8
}

#[inline(always)]
fn blend_pixel_opaque_dst(px: &mut [u8; 4], color: Color, a: u32) {
    let inv = 255 - a;
    px[0] = div255(color[0] as u32 * a + px[0] as u32 * inv);
    px[1] = div255(color[1] as u32 * a + px[1] as u32 * inv);
    px[2] = div255(color[2] as u32 * a + px[2] as u32 * inv);
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PixelFormat {
    #[default]
    Rgba,
    Bgra,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DirtyRegion {
    None,
    Rect(Rect),
    Full,
}

/// CPU framebuffer (straight alpha, RGBA8 or BGRA8).
#[derive(Clone, Debug)]
pub struct Framebuffer {
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    pub format: PixelFormat,
    opaque: bool,
    /// `width * height * 4` bytes, row-major, in `format` byte order.
    pub pixels: Vec<u8>,
}

impl Framebuffer {
    pub fn new(width: u32, height: u32) -> Self {
        Self::with_format(width, height, 1.0, PixelFormat::Rgba)
    }

    pub fn with_scale(width: u32, height: u32, scale: f32) -> Self {
        Self::with_format(width, height, scale, PixelFormat::Rgba)
    }

    pub fn with_format(width: u32, height: u32, scale: f32, format: PixelFormat) -> Self {
        Self {
            width,
            height,
            scale: scale.clamp(0.5, 4.0),
            format,
            opaque: false,
            pixels: vec![0; (width as usize) * (height as usize) * 4],
        }
    }

    pub fn from_pixels(width: u32, height: u32, scale: f32, pixels: Vec<u8>) -> Self {
        Self {
            width,
            height,
            scale: scale.clamp(0.5, 4.0),
            format: PixelFormat::Rgba,
            opaque: false,
            pixels,
        }
    }

    #[inline(always)]
    fn encode_color(&self, c: Color) -> Color {
        match self.format {
            PixelFormat::Rgba => c,
            PixelFormat::Bgra => [c[2], c[1], c[0], c[3]],
        }
    }

    pub fn pixel(&self, x: u32, y: u32) -> Color {
        if x >= self.width || y >= self.height {
            return [0, 0, 0, 0];
        }
        let i = ((y as usize) * (self.width as usize) + x as usize) * 4;
        self.encode_color([self.pixels[i], self.pixels[i + 1], self.pixels[i + 2], self.pixels[i + 3]])
    }

    #[inline(always)]
    fn blend_u8(&mut self, x: i32, y: i32, color: Color, alpha: u8) {
        if alpha == 0 || x < 0 || y < 0 || x as u32 >= self.width || y as u32 >= self.height {
            return;
        }
        let i = ((y as usize) * (self.width as usize) + x as usize) * 4;
        if alpha == 255 {
            self.pixels[i..i + 4].copy_from_slice(&[color[0], color[1], color[2], 255]);
            return;
        }
        let dst_a = self.pixels[i + 3];
        if dst_a == 255 {
            let px: &mut [u8; 4] = (&mut self.pixels[i..i + 4]).try_into().unwrap();
            blend_pixel_opaque_dst(px, color, alpha as u32);
            return;
        }
        let (sa, da) = (alpha as f32 / 255.0, dst_a as f32 / 255.0);
        let out_a = sa + da * (1.0 - sa);
        if out_a <= 0.0 {
            self.pixels[i..i + 4].copy_from_slice(&[0, 0, 0, 0]);
            return;
        }
        for c in 0..3 {
            let out = ((color[c] as f32 / 255.0) * sa + (self.pixels[i + c] as f32 / 255.0) * da * (1.0 - sa)) / out_a;
            self.pixels[i + c] = (out * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
        }
        self.pixels[i + 3] = (out_a * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
    }

    fn fill_span(&mut self, y: i32, x0: i32, x1: i32, color: Color) {
        let a = color[3];
        if a == 0 || y < 0 || y as u32 >= self.height {
            return;
        }
        let sx = x0.max(0) as usize;
        let ex = x1.min(self.width as i32).max(0) as usize;
        if sx >= ex {
            return;
        }
        let base = (y as usize) * (self.width as usize);
        let span = self.pixels[(base + sx) * 4..(base + ex) * 4].as_chunks_mut::<4>().0;
        if a == 255 {
            span.fill(color);
        } else if self.opaque {
            let (au, inv) = (a as u32, 255 - a as u32);
            if color[0] == 0 && color[1] == 0 && color[2] == 0 {
                for px in span {
                    px[0] = div255(px[0] as u32 * inv);
                    px[1] = div255(px[1] as u32 * inv);
                    px[2] = div255(px[2] as u32 * inv);
                }
            } else {
                let (sr, sg, sb) = (color[0] as u32 * au, color[1] as u32 * au, color[2] as u32 * au);
                for px in span {
                    px[0] = div255(sr + px[0] as u32 * inv);
                    px[1] = div255(sg + px[1] as u32 * inv);
                    px[2] = div255(sb + px[2] as u32 * inv);
                }
            }
        } else {
            let (au, inv) = (a as u32, 255 - a as u32);
            let (sr, sg, sb) = (color[0] as u32 * au, color[1] as u32 * au, color[2] as u32 * au);
            for px in span {
                if px[3] == 255 {
                    px[0] = div255(sr + px[0] as u32 * inv);
                    px[1] = div255(sg + px[1] as u32 * inv);
                    px[2] = div255(sb + px[2] as u32 * inv);
                } else {
                    let (sa, da) = (a as f32 / 255.0, px[3] as f32 / 255.0);
                    let out_a = sa + da * (1.0 - sa);
                    if out_a > 0.0 {
                        let inv_a = 1.0 - sa;
                        for c in 0..3 {
                            let out = ((color[c] as f32 / 255.0) * sa + (px[c] as f32 / 255.0) * da * inv_a) / out_a;
                            px[c] = (out * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
                        }
                        px[3] = (out_a * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
    }
}

#[derive(Default)]
pub struct SoftwareRenderer;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenderError {
    ZeroSizedSurface,
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RenderError::ZeroSizedSurface => f.write_str("surface width and height must be non-zero"),
        }
    }
}

impl std::error::Error for RenderError {}

#[derive(Default)]
struct ClipStack {
    inline: [Rect; 8],
    len: usize,
    overflow: Vec<Rect>,
}

impl ClipStack {
    #[inline]
    fn last(&self) -> Option<Rect> {
        if let Some(&r) = self.overflow.last() {
            Some(r)
        } else if self.len > 0 {
            Some(self.inline[self.len - 1])
        } else {
            None
        }
    }

    #[inline]
    fn push(&mut self, r: Rect) {
        if self.len < self.inline.len() {
            self.inline[self.len] = r;
            self.len += 1;
        } else {
            self.overflow.push(r);
        }
    }

    #[inline]
    fn pop(&mut self) {
        if !self.overflow.is_empty() {
            self.overflow.pop();
        } else if self.len > 0 {
            self.len -= 1;
        }
    }
}

fn intersect_rect(a: Rect, b: Rect) -> Rect {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = a.right().min(b.right());
    let y1 = a.bottom().min(b.bottom());
    Rect { x: x0, y: y0, w: (x1 - x0).max(0.0), h: (y1 - y0).max(0.0) }
}

fn union_rect(a: Option<Rect>, b: Rect) -> Option<Rect> {
    if b.w <= 0.0 || b.h <= 0.0 {
        return a;
    }
    Some(match a {
        None => b,
        Some(prev) => {
            let x0 = prev.x.min(b.x);
            let y0 = prev.y.min(b.y);
            let x1 = prev.right().max(b.right());
            let y1 = prev.bottom().max(b.bottom());
            Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }
        }
    })
}

fn cmd_bounds(cmd: &DrawCmd, viewport: Rect, clip: Option<Rect>) -> Option<Rect> {
    let raw = match cmd {
        DrawCmd::Clear(_) => Some(viewport),
        DrawCmd::PushClip(_) | DrawCmd::PopClip => None,
        DrawCmd::FillRect { rect, .. }
        | DrawCmd::FillGradientRect { rect, .. }
        | DrawCmd::Image { rect, .. } => Some(*rect),
        DrawCmd::StrokeRect { rect, width, .. } => {
            let pad = width.max(1.0);
            Some(Rect { x: rect.x - pad, y: rect.y - pad, w: rect.w + pad * 2.0, h: rect.h + pad * 2.0 })
        }
        DrawCmd::BoxShadow { rect, offset_x, offset_y, blur, .. } => {
            let sp = blur.max(1.0) + 1.0;
            Some(Rect {
                x: rect.x + *offset_x - sp,
                y: rect.y + *offset_y - sp,
                w: rect.w + sp * 2.0,
                h: rect.h + sp * 2.0,
            })
        }
        DrawCmd::Text(run) => {
            let (_, h) = apus_text::measure_text_styled(
                &run.text,
                run.font_size,
                run.max_width,
                to_shaping_style(run),
            );
            let w = run.max_width.unwrap_or(viewport.w);
            Some(Rect { x: run.x - 2.0, y: run.y - 2.0, w: w + 4.0, h: h + 4.0 })
        }
    }?;
    let clipped = match clip {
        Some(c) => intersect_rect(raw, c),
        None => intersect_rect(raw, viewport),
    };
    (clipped.w > 0.0 && clipped.h > 0.0).then_some(clipped)
}

pub fn diff_display_list(prev: &[DrawCmd], next: &[DrawCmd], viewport: Rect) -> DirtyRegion {
    if prev == next {
        return DirtyRegion::None;
    }
    if prev.is_empty() || next.is_empty() || prev[0] != next[0] {
        return DirtyRegion::Full;
    }

    let collect_with_clips = |cmds: &[DrawCmd]| -> Vec<Option<Rect>> {
        let mut clips = ClipStack::default();
        let mut out = Vec::with_capacity(cmds.len());
        for cmd in cmds {
            match cmd {
                DrawCmd::PushClip(r) => {
                    clips.push(*r);
                    out.push(None);
                }
                DrawCmd::PopClip => {
                    clips.pop();
                    out.push(None);
                }
                _ => out.push(clips.last()),
            }
        }
        out
    };

    let prev_clips = collect_with_clips(prev);
    let next_clips = collect_with_clips(next);

    let mut prefix = 0usize;
    let min_len = prev.len().min(next.len());
    while prefix < min_len && prev[prefix] == next[prefix] && prev_clips[prefix] == next_clips[prefix] {
        prefix += 1;
    }

    let mut suffix = 0usize;
    while suffix + prefix < min_len
        && prev[prev.len() - 1 - suffix] == next[next.len() - 1 - suffix]
        && prev_clips[prev.len() - 1 - suffix] == next_clips[next.len() - 1 - suffix]
    {
        suffix += 1;
    }

    let mut dirty: Option<Rect> = None;
    for i in prefix..prev.len() - suffix {
        if let Some(b) = cmd_bounds(&prev[i], viewport, prev_clips[i]) {
            dirty = union_rect(dirty, b);
        }
    }
    for i in prefix..next.len() - suffix {
        if let Some(b) = cmd_bounds(&next[i], viewport, next_clips[i]) {
            dirty = union_rect(dirty, b);
        }
    }

    let Some(r) = dirty else {
        return DirtyRegion::None;
    };
    let expanded = intersect_rect(
        Rect { x: r.x - 2.0, y: r.y - 2.0, w: r.w + 4.0, h: r.h + 4.0 },
        viewport,
    );
    if expanded.w <= 0.0 || expanded.h <= 0.0 {
        return DirtyRegion::None;
    }
    let vp_area = (viewport.w * viewport.h).max(1.0);
    if expanded.w * expanded.h > vp_area * 0.65 {
        DirtyRegion::Full
    } else {
        DirtyRegion::Rect(expanded)
    }
}

impl SoftwareRenderer {
    pub fn submit_clipped(
        &mut self,
        surface: &mut Framebuffer,
        commands: &[DrawCmd],
        dirty_clip: Option<Rect>,
    ) -> Result<(), RenderError> {
        let s = surface.scale;
        let sc = |r: Rect| Rect { x: r.x * s, y: r.y * s, w: r.w * s, h: r.h * s };
        let dirty_phys = dirty_clip.map(sc);
        let mut clips = ClipStack::default();
        for (idx, cmd) in commands.iter().enumerate() {
            let clip = match (clips.last(), dirty_phys) {
                (Some(c), Some(d)) => Some(intersect_rect(c, d)),
                (Some(c), None) => Some(c),
                (None, Some(d)) => Some(d),
                (None, None) => None,
            };
            match cmd {
                DrawCmd::Clear(color) => {
                    surface.opaque = color[3] == 255;
                    let covered_by_next = matches!(
                        commands.get(idx + 1),
                        Some(DrawCmd::FillRect { rect, color: nc, radius })
                            if nc[3] == 255
                                && *radius <= 0.0
                                && rect.x <= 0.0
                                && rect.y <= 0.0
                                && rect.right() * s >= surface.width as f32
                                && rect.bottom() * s >= surface.height as f32
                    );
                    if !covered_by_next {
                        let enc = surface.encode_color(*color);
                        if let Some(d) = dirty_phys {
                            if let Some((xs, xe, ys, ye)) = clip_bounds(surface, d, None) {
                                for y in ys..ye {
                                    surface.fill_span(y, xs, xe, enc);
                                }
                            }
                        } else {
                            surface.pixels.as_chunks_mut::<4>().0.fill(enc);
                        }
                    }
                }
                DrawCmd::PushClip(r) => clips.push(sc(*r)),
                DrawCmd::PopClip => {
                    clips.pop();
                }
                DrawCmd::FillRect { rect, color, radius } => {
                    let enc = surface.encode_color(*color);
                    fill_rounded_rect(surface, sc(*rect), enc, *radius * s, clip);
                }
                DrawCmd::FillGradientRect { rect, start_color, end_color, angle_deg, radius } => {
                    let start = surface.encode_color(*start_color);
                    let end = surface.encode_color(*end_color);
                    fill_gradient_rect(surface, sc(*rect), start, end, *angle_deg, *radius * s, clip);
                }
                DrawCmd::StrokeRect { rect, color, width, radius } => {
                    let enc = surface.encode_color(*color);
                    stroke_rounded_rect(surface, sc(*rect), enc, *width * s, *radius * s, clip);
                }
                DrawCmd::BoxShadow { rect, offset_x, offset_y, blur, color, radius } => {
                    let srect = sc(*rect);
                    let srad = *radius * s;
                    let occluder = commands.get(idx + 1).and_then(|next| match next {
                        DrawCmd::FillRect { rect: nr, color: nc, radius: nrad }
                            if *nr == *rect && (*nrad - *radius).abs() < 0.01 && nc[3] == 255 =>
                        {
                            Some(inner_opaque_box(srect, srad))
                        }
                        DrawCmd::FillGradientRect { rect: nr, start_color, end_color, radius: nrad, .. }
                            if *nr == *rect
                                && (*nrad - *radius).abs() < 0.01
                                && start_color[3] == 255
                                && end_color[3] == 255 =>
                        {
                            Some(inner_opaque_box(srect, srad))
                        }
                        _ => None,
                    });
                    let enc = surface.encode_color(*color);
                    draw_box_shadow(
                        surface,
                        ShadowSpec {
                            rect: srect,
                            offset_x: *offset_x * s,
                            offset_y: *offset_y * s,
                            blur: *blur * s,
                            color: enc,
                            radius: srad,
                            occluder,
                        },
                        clip,
                    );
                }
                DrawCmd::Image { rect, src, radius, object_fit, opacity } => {
                    draw_image(surface, sc(*rect), src, *radius * s, *object_fit, *opacity, clip);
                }
                DrawCmd::Text(run) => draw_text(surface, run, clip),
            }
        }
        Ok(())
    }
}

impl Renderer for SoftwareRenderer {
    type Surface = Framebuffer;
    type Error = RenderError;

    fn name(&self) -> &'static str {
        "software"
    }

    fn create_surface(&mut self, desc: SurfaceDesc) -> Result<Framebuffer, RenderError> {
        if desc.width == 0 || desc.height == 0 {
            return Err(RenderError::ZeroSizedSurface);
        }
        Ok(Framebuffer::with_scale(desc.width, desc.height, desc.scale))
    }

    fn submit(&mut self, surface: &mut Framebuffer, commands: &[DrawCmd]) -> Result<(), RenderError> {
        self.submit_clipped(surface, commands, None)
    }
}

#[derive(Clone, Copy)]
struct BoxGeom {
    cx: f32,
    cy: f32,
    hx: f32,
    hy: f32,
    r: f32,
}

impl BoxGeom {
    fn new(rect: Rect, radius: f32) -> Self {
        let hx = rect.w * 0.5;
        let hy = rect.h * 0.5;
        Self { cx: rect.x + hx, cy: rect.y + hy, hx, hy, r: radius.max(0.0).min(hx).min(hy) }
    }

    #[inline]
    fn sdf(self, px: f32, py: f32) -> f32 {
        let qx = (px - self.cx).abs() - (self.hx - self.r);
        let qy = (py - self.cy).abs() - (self.hy - self.r);
        (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - self.r
    }
}

#[inline]
fn clip_bounds(fb: &Framebuffer, bounds: Rect, clip: Option<Rect>) -> Option<(i32, i32, i32, i32)> {
    let (mut x0, mut y0) = (bounds.x.floor() as i32, bounds.y.floor() as i32);
    let (mut x1, mut y1) = (bounds.right().ceil() as i32, bounds.bottom().ceil() as i32);
    if let Some(c) = clip {
        x0 = x0.max(c.x.floor() as i32);
        y0 = y0.max(c.y.floor() as i32);
        x1 = x1.min(c.right().ceil() as i32);
        y1 = y1.min(c.bottom().ceil() as i32);
    }
    let (xs, xe, ys, ye) = (x0.max(0), x1.min(fb.width as i32), y0.max(0), y1.min(fb.height as i32));
    (xs < xe && ys < ye).then_some((xs, xe, ys, ye))
}

fn fill_rounded_rect(fb: &mut Framebuffer, rect: Rect, color: Color, radius: f32, clip: Option<Rect>) {
    if rect.w <= 0.0 || rect.h <= 0.0 || color[3] == 0 {
        return;
    }
    let Some((xs, xe, ys, ye)) = clip_bounds(fb, rect, clip) else { return };
    let g = BoxGeom::new(rect, radius);
    if g.r <= 0.0 {
        for y in ys..ye {
            fb.fill_span(y, xs, xe, color);
        }
        return;
    }
    let (it, ib) = ((rect.y + g.r).ceil() as i32, (rect.bottom() - g.r).floor() as i32);
    let (il, ir) = ((rect.x + g.r).ceil() as i32, (rect.right() - g.r).floor() as i32);
    let base_a = color[3] as f32;

    for y in ys..ye {
        if y >= it && y < ib {
            fb.fill_span(y, xs, xe, color);
            continue;
        }
        let (ml, mr, py) = (xs.max(il), xe.min(ir), y as f32 + 0.5);
        if ml < mr {
            fb.fill_span(y, ml, mr, color);
        }
        for x in (xs..ml.min(xe)).chain(mr.max(xs)..xe) {
            let a = (base_a * (0.5 - g.sdf(x as f32 + 0.5, py)).clamp(0.0, 1.0) + 0.5) as u8;
            if a > 0 {
                fb.blend_u8(x, y, color, a);
            }
        }
    }
}

fn fill_gradient_rect(
    fb: &mut Framebuffer,
    rect: Rect,
    start: Color,
    end: Color,
    angle_deg: f32,
    radius: f32,
    clip: Option<Rect>,
) {
    if rect.w <= 0.0 || rect.h <= 0.0 || (start[3] == 0 && end[3] == 0) {
        return;
    }
    let Some((xs, xe, ys, ye)) = clip_bounds(fb, rect, clip) else { return };
    let g = BoxGeom::new(rect, radius);
    let rad = (angle_deg - 90.0).to_radians();
    let (dx, dy) = (rad.cos(), rad.sin());
    let inv_span = 1.0 / (dx.abs() * rect.w + dy.abs() * rect.h).max(1.0);
    let step_x = dx * inv_span;
    let (it, ib) = ((rect.y + g.r).ceil() as i32, (rect.bottom() - g.r).floor() as i32);
    let (il, ir) = ((rect.x + g.r).ceil() as i32, (rect.right() - g.r).floor() as i32);
    let opaque = start[3] == 255 && end[3] == 255;
    let w = fb.width as usize;

    for y in ys..ye {
        let py = y as f32 + 0.5;
        let flat_y = g.r <= 0.0 || (y >= it && y < ib);
        let mut t = ((xs as f32 + 0.5 - g.cx) * dx + (py - g.cy) * dy) * inv_span + 0.5;
        if flat_y && opaque {
            let base = (y as usize) * w;
            let span = fb.pixels[(base + xs as usize) * 4..(base + xe as usize) * 4].as_chunks_mut::<4>().0;
            let (dr, dg, db) = (
                end[0] as f32 - start[0] as f32,
                end[1] as f32 - start[1] as f32,
                end[2] as f32 - start[2] as f32,
            );
            let t_end = t + step_x * (span.len().saturating_sub(1) as f32);
            if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&t_end) {
                let mut r = ((start[0] as f32 + dr * t) * 65536.0 + 32768.0) as i32;
                let mut g_ch = ((start[1] as f32 + dg * t) * 65536.0 + 32768.0) as i32;
                let mut b = ((start[2] as f32 + db * t) * 65536.0 + 32768.0) as i32;
                let (sr, sg, sb) = (
                    (dr * step_x * 65536.0) as i32,
                    (dg * step_x * 65536.0) as i32,
                    (db * step_x * 65536.0) as i32,
                );
                for px in span {
                    *px = [(r >> 16) as u8, (g_ch >> 16) as u8, (b >> 16) as u8, 255];
                    r += sr;
                    g_ch += sg;
                    b += sb;
                }
            } else {
                for px in span {
                    let u = t.clamp(0.0, 1.0);
                    *px = [
                        (start[0] as f32 + dr * u + 0.5) as u8,
                        (start[1] as f32 + dg * u + 0.5) as u8,
                        (start[2] as f32 + db * u + 0.5) as u8,
                        255,
                    ];
                    t += step_x;
                }
            }
            continue;
        }
        for x in xs..xe {
            let cov = if flat_y || (x >= il && x < ir) {
                1.0
            } else {
                (0.5 - g.sdf(x as f32 + 0.5, py)).clamp(0.0, 1.0)
            };
            if cov > 0.0 {
                let u = t.clamp(0.0, 1.0);
                let inv = 1.0 - u;
                let col = [
                    (start[0] as f32 * inv + end[0] as f32 * u + 0.5) as u8,
                    (start[1] as f32 * inv + end[1] as f32 * u + 0.5) as u8,
                    (start[2] as f32 * inv + end[2] as f32 * u + 0.5) as u8,
                    (start[3] as f32 * inv + end[3] as f32 * u + 0.5) as u8,
                ];
                let a = (col[3] as f32 * cov + 0.5) as u8;
                if a > 0 {
                    fb.blend_u8(x, y, col, a);
                }
            }
            t += step_x;
        }
    }
}

fn stroke_rounded_rect(fb: &mut Framebuffer, rect: Rect, color: Color, width: f32, radius: f32, clip: Option<Rect>) {
    if rect.w <= 0.0 || rect.h <= 0.0 || width <= 0.0 || color[3] == 0 {
        return;
    }
    let Some((xs, xe, ys, ye)) = clip_bounds(fb, rect, clip) else { return };
    let g = BoxGeom::new(rect, radius);
    let (half_w, base_a) = (width * 0.5, color[3] as f32);
    let pad = width + g.r + 1.0;
    let (sx0, sx1) = ((rect.x + pad).ceil() as i32, (rect.right() - pad).floor() as i32);
    let (sy0, sy1) = ((rect.y + pad).ceil() as i32, (rect.bottom() - pad).floor() as i32);
    let (il, ir) = ((rect.x + g.r).ceil() as i32, (rect.right() - g.r).floor() as i32);

    for y in ys..ye {
        let py = y as f32 + 0.5;
        if y >= sy0 && y < sy1 {
            let left_end = sx0.min(xe);
            for x in xs..left_end {
                let d = ((x as f32 + 0.5 - g.cx).abs() - g.hx + half_w).abs() - half_w;
                let a = (base_a * (0.5 - d).clamp(0.0, 1.0) + 0.5) as u8;
                if a > 0 {
                    fb.blend_u8(x, y, color, a);
                }
            }
            let right_start = sx1.max(left_end).max(xs);
            for x in right_start..xe {
                let d = ((x as f32 + 0.5 - g.cx).abs() - g.hx + half_w).abs() - half_w;
                let a = (base_a * (0.5 - d).clamp(0.0, 1.0) + 0.5) as u8;
                if a > 0 {
                    fb.blend_u8(x, y, color, a);
                }
            }
            continue;
        }
        let (ml, mr) = (xs.max(il), xe.min(ir));
        if ml < mr {
            let row_d = ((py - g.cy).abs() - g.hy + half_w).abs() - half_w;
            let a = (base_a * (0.5 - row_d).clamp(0.0, 1.0) + 0.5) as u8;
            if a > 0 {
                fb.fill_span(y, ml, mr, [color[0], color[1], color[2], a]);
            }
        }
        for x in (xs..ml.min(xe)).chain(mr.max(xs)..xe) {
            let ring_d = (g.sdf(x as f32 + 0.5, py) + half_w).abs() - half_w;
            let a = (base_a * (0.5 - ring_d).clamp(0.0, 1.0) + 0.5) as u8;
            if a > 0 {
                fb.blend_u8(x, y, color, a);
            }
        }
    }
}

fn inner_opaque_box(rect: Rect, radius: f32) -> (i32, i32, i32, i32) {
    let r = radius.max(0.0).min(rect.w * 0.5).min(rect.h * 0.5);
    (
        (rect.x + r).ceil() as i32,
        (rect.right() - r).floor() as i32,
        (rect.y + r).ceil() as i32,
        (rect.bottom() - r).floor() as i32,
    )
}

struct ShadowSpec {
    rect: Rect,
    offset_x: f32,
    offset_y: f32,
    blur: f32,
    color: Color,
    radius: f32,
    occluder: Option<(i32, i32, i32, i32)>,
}

fn draw_box_shadow(fb: &mut Framebuffer, s: ShadowSpec, clip: Option<Rect>) {
    if s.rect.w <= 0.0 || s.rect.h <= 0.0 || s.color[3] == 0 {
        return;
    }
    let spread = s.blur.max(1.0);
    let sr = Rect { x: s.rect.x + s.offset_x, y: s.rect.y + s.offset_y, w: s.rect.w, h: s.rect.h };
    let expanded = Rect { x: sr.x - spread, y: sr.y - spread, w: sr.w + spread * 2.0, h: sr.h + spread * 2.0 };
    let Some((xs, xe, ys, ye)) = clip_bounds(fb, expanded, clip) else { return };
    let g = BoxGeom::new(sr, s.radius);
    let (base_a, inv_blur) = (s.color[3] as f32, 1.0 / spread);
    let (fl, fr) = ((sr.x + g.r).ceil() as i32, (sr.right() - g.r).floor() as i32);
    let (ft, fb_y) = ((sr.y + g.r).ceil() as i32, (sr.bottom() - g.r).floor() as i32);
    let alpha_for = |d: f32| -> u8 {
        if d >= spread {
            return 0;
        }
        let t = (1.0 - d.max(0.0) * inv_blur).clamp(0.0, 1.0);
        (base_a * (t * t * (3.0 - 2.0 * t)) + 0.5) as u8
    };

    for y in ys..ye {
        let (py, ml, mr) = (y as f32 + 0.5, fl.clamp(xs, xe), fr.clamp(xs, xe));
        let flat_y = y >= ft && y < fb_y;
        let occ = s.occluder.filter(|&(_, _, oy0, oy1)| y >= oy0 && y < oy1);
        if ml < mr {
            let row_d = if flat_y { 0.0 } else { ((py - g.cy).abs() - g.hy).max(0.0) };
            let a = alpha_for(row_d);
            if a > 0 {
                let col = [s.color[0], s.color[1], s.color[2], a];
                if let Some((ox0, ox1, _, _)) = occ {
                    if ml < ox0 {
                        fb.fill_span(y, ml, mr.min(ox0), col);
                    }
                    if mr > ox1 {
                        fb.fill_span(y, ml.max(ox1), mr, col);
                    }
                } else {
                    fb.fill_span(y, ml, mr, col);
                }
            }
        }
        for x in (xs..ml).chain(mr.max(xs)..xe) {
            if let Some((ox0, ox1, _, _)) = occ {
                if x >= ox0 && x < ox1 {
                    continue;
                }
            }
            let d = if flat_y {
                ((x as f32 + 0.5 - g.cx).abs() - g.hx).max(0.0)
            } else {
                g.sdf(x as f32 + 0.5, py)
            };
            let a = alpha_for(d);
            if a > 0 {
                fb.blend_u8(x, y, s.color, a);
            }
        }
    }
}

fn draw_image(
    fb: &mut Framebuffer,
    rect: Rect,
    src: &str,
    radius: f32,
    fit: ObjectFit,
    opacity: f32,
    clip: Option<Rect>,
) {
    if rect.w <= 0.0 || rect.h <= 0.0 || opacity <= 0.0 {
        return;
    }
    let Some((xs, xe, ys, ye)) = clip_bounds(fb, rect, clip) else { return };
    let target_w = rect.w.ceil().max(1.0) as u32;
    let target_h = rect.h.ceil().max(1.0) as u32;
    let Some(img) = media::load_image(src, target_w, target_h) else { return };
    if img.width == 0 || img.height == 0 {
        return;
    }

    let (iw, ih) = (img.width as f32, img.height as f32);
    let (draw_x, draw_y, draw_w, draw_h) = match fit {
        ObjectFit::Fill => (rect.x, rect.y, rect.w, rect.h),
        ObjectFit::Contain => {
            let s = (rect.w / iw).min(rect.h / ih);
            let (dw, dh) = (iw * s, ih * s);
            (rect.x + (rect.w - dw) * 0.5, rect.y + (rect.h - dh) * 0.5, dw, dh)
        }
        ObjectFit::Cover => {
            let s = (rect.w / iw).max(rect.h / ih);
            let (dw, dh) = (iw * s, ih * s);
            (rect.x + (rect.w - dw) * 0.5, rect.y + (rect.h - dh) * 0.5, dw, dh)
        }
    };
    if draw_w <= 0.0 || draw_h <= 0.0 {
        return;
    }

    let g = BoxGeom::new(rect, radius);
    let (it, ib) = ((rect.y + g.r).ceil() as i32, (rect.bottom() - g.r).floor() as i32);
    let (il, ir) = ((rect.x + g.r).ceil() as i32, (rect.right() - g.r).floor() as i32);
    let (inv_dw, inv_dh) = (iw / draw_w, ih / draw_h);
    let op = opacity.clamp(0.0, 1.0);
    let (src_w, src_h) = (img.width as usize, img.height as usize);
    let fb_w = fb.width as usize;

    for y in ys..ye {
        let py = y as f32 + 0.5;
        let fy = (py - draw_y) * inv_dh;
        if fy < 0.0 || fy >= ih {
            continue;
        }
        let sy = (fy as usize).min(src_h - 1);
        let src_row = sy * src_w;
        let flat_y = g.r <= 0.0 || (y >= it && y < ib);
        let dst_row = (y as usize) * fb_w;

        for x in xs..xe {
            let px = x as f32 + 0.5;
            let fx = (px - draw_x) * inv_dw;
            if fx < 0.0 || fx >= iw {
                continue;
            }
            let cov = if flat_y || (x >= il && x < ir) {
                1.0
            } else {
                (0.5 - g.sdf(px, py)).clamp(0.0, 1.0)
            };
            if cov <= 0.0 {
                continue;
            }
            let sx = (fx as usize).min(src_w - 1);
            let si = (src_row + sx) * 4;
            let spx = fb.encode_color([img.pixels[si], img.pixels[si + 1], img.pixels[si + 2], img.pixels[si + 3]]);
            if spx[3] == 0 {
                continue;
            }
            let alpha = if cov >= 0.999 && op >= 0.999 {
                spx[3]
            } else {
                (spx[3] as f32 * cov * op + 0.5) as u8
            };
            if alpha == 0 {
                continue;
            }
            let di = (dst_row + x as usize) * 4;
            if alpha == 255 {
                fb.pixels[di..di + 4].copy_from_slice(&[spx[0], spx[1], spx[2], 255]);
            } else if fb.pixels[di + 3] == 255 {
                let dpx: &mut [u8; 4] = (&mut fb.pixels[di..di + 4]).try_into().unwrap();
                blend_pixel_opaque_dst(dpx, spx, alpha as u32);
            } else {
                fb.blend_u8(x, y, spx, alpha);
            }
        }
    }
}

fn draw_text(fb: &mut Framebuffer, run: &TextRun, clip: Option<Rect>) {
    if run.color[3] == 0 || run.text.is_empty() {
        return;
    }
    let scale = fb.scale;
    let shaped = apus_text::shape_text_styled(
        &run.text,
        run.font_size,
        run.max_width,
        to_shaping_align(run.align),
        scale,
        to_shaping_style(run),
    );
    let (min_x, max_x, min_y, max_y) = clip
        .and_then(|c| clip_bounds(fb, c, None))
        .unwrap_or((0, fb.width as i32, 0, fb.height as i32));
    let (ox, oy, color_a) = (run.x * scale, run.y * scale, run.color[3] as u32);
    let col = fb.encode_color(run.color);
    let fb_w = fb.width as usize;

    for g in &shaped.glyphs {
        let (bx, by, gw, gh) = ((ox + g.x).round() as i32, (oy + g.y).round() as i32, g.width as i32, g.height as i32);
        if bx + gw <= min_x || bx >= max_x || by + gh <= min_y || by >= max_y {
            continue;
        }
        let (r0, r1) = ((min_y - by).max(0) as usize, (max_y - by).min(gh).max(0) as usize);
        let (c0, c1) = ((min_x - bx).max(0) as usize, (max_x - bx).min(gw).max(0) as usize);
        for row in r0..r1 {
            let row_off = row * g.width as usize;
            let dy = (by + row as i32) as usize;
            let dst_base = dy * fb_w + (bx + c0 as i32) as usize;
            let dst_span = fb.pixels[dst_base * 4..(dst_base + (c1 - c0)) * 4].as_chunks_mut::<4>().0;
            let mask_span = &g.pixels[row_off + c0..row_off + c1];
            if fb.opaque {
                for (dpx, &mask) in dst_span.iter_mut().zip(mask_span.iter()) {
                    if mask == 0 {
                        continue;
                    }
                    let a = if color_a == 255 { mask as u32 } else { div255(mask as u32 * color_a) as u32 };
                    if a == 255 {
                        *dpx = [col[0], col[1], col[2], 255];
                    } else if a > 0 {
                        blend_pixel_opaque_dst(dpx, col, a);
                    }
                }
            } else {
                for (dpx, &mask) in dst_span.iter_mut().zip(mask_span.iter()) {
                    if mask == 0 {
                        continue;
                    }
                    let a = if color_a == 255 { mask as u32 } else { div255(mask as u32 * color_a) as u32 };
                    if a == 255 {
                        *dpx = [col[0], col[1], col[2], 255];
                    } else if dpx[3] == 255 {
                        blend_pixel_opaque_dst(dpx, col, a);
                    } else if a > 0 {
                        let (sa, da) = (a as f32 / 255.0, dpx[3] as f32 / 255.0);
                        let out_a = sa + da * (1.0 - sa);
                        if out_a > 0.0 {
                            let inv_a = 1.0 - sa;
                            for c in 0..3 {
                                let out = ((col[c] as f32 / 255.0) * sa + (dpx[c] as f32 / 255.0) * da * inv_a) / out_a;
                                dpx[c] = (out * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
                            }
                            dpx[3] = (out_a * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
                        }
                    }
                }
            }
        }
    }
}

/// Encodes an RGBA8 framebuffer as a PNG file (color type 6, 8-bit, no interlace).
pub fn encode_png(fb: &Framebuffer) -> Vec<u8> {
    let mut out = Vec::with_capacity(fb.pixels.len() + fb.height as usize + 128);
    out.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&fb.width.to_be_bytes());
    ihdr.extend_from_slice(&fb.height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    write_chunk(&mut out, b"IHDR", &ihdr);

    let row_len = fb.width as usize * 4;
    let mut raw = Vec::with_capacity((row_len + 1) * fb.height as usize);
    for y in 0..fb.height as usize {
        raw.push(0);
        let row = &fb.pixels[y * row_len..(y + 1) * row_len];
        match fb.format {
            PixelFormat::Rgba => raw.extend_from_slice(row),
            PixelFormat::Bgra => {
                for px in row.as_chunks::<4>().0 {
                    raw.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
                }
            }
        }
    }
    let mut zlib = Vec::with_capacity(raw.len() + raw.len() / 65535 * 5 + 16);
    zlib.extend_from_slice(&[0x78, 0x01]);
    let mut offset = 0;
    loop {
        let len = (raw.len() - offset).min(65535);
        let final_block = offset + len == raw.len();
        zlib.push(u8::from(final_block));
        zlib.extend_from_slice(&(len as u16).to_le_bytes());
        zlib.extend_from_slice(&(!(len as u16)).to_le_bytes());
        zlib.extend_from_slice(&raw[offset..offset + len]);
        offset += len;
        if final_block {
            break;
        }
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());
    write_chunk(&mut out, b"IDAT", &zlib);
    write_chunk(&mut out, b"IEND", &[]);
    out
}

fn write_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc = Crc32::new();
    crc.update(kind);
    crc.update(data);
    out.extend_from_slice(&crc.finish().to_be_bytes());
}

/// CRC-32 (IEEE 802.3, reflected polynomial 0xEDB88320).
pub struct Crc32 {
    state: u32,
}

impl Crc32 {
    pub fn new() -> Self {
        Self { state: 0xFFFF_FFFF }
    }

    pub fn update(&mut self, data: &[u8]) {
        for &b in data {
            self.state ^= b as u32;
            for _ in 0..8 {
                let mask = (self.state & 1).wrapping_neg();
                self.state = (self.state >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
    }

    pub fn finish(self) -> u32 {
        !self.state
    }
}

impl Default for Crc32 {
    fn default() -> Self {
        Self::new()
    }
}

/// Adler-32 checksum as used by zlib.
pub fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65521;
    let (mut a, mut b) = (1u32, 0u32);
    for chunk in data.chunks(5552) {
        for &byte in chunk {
            a += byte as u32;
            b += a;
        }
        a %= MOD;
        b %= MOD;
    }
    (b << 16) | a
}

pub struct GpuScene {
    pub clear: Color,
    pub quads: Vec<GpuQuad>,
    pub atlas_width: u32,
    pub atlas_height: u32,
    pub atlas_pixels: Vec<u8>,
}

impl GpuScene {
    pub fn as_frame(&self, viewport_width: f32, viewport_height: f32) -> GpuFrame<'_> {
        let atlas = (self.atlas_width > 0 && self.atlas_height > 0).then_some(AlphaAtlas {
            width: self.atlas_width,
            height: self.atlas_height,
            pixels: &self.atlas_pixels,
        });
        GpuFrame { clear: self.clear, viewport_width, viewport_height, quads: &self.quads, atlas }
    }
}

struct PackedGlyph {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
}

struct AtlasCopy {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    src: Arc<[u8]>,
}

pub fn lower_display_list(commands: &[DrawCmd]) -> GpuScene {
    const MAX_ATLAS_W: u32 = 512;
    const PAD: u32 = 1;
    let mut shaped_runs: Vec<Option<Arc<ShapedText>>> = Vec::with_capacity(commands.len());
    let mut glyph_map: HashMap<GlyphKey, PackedGlyph> = HashMap::new();
    let mut copies: Vec<AtlasCopy> = Vec::new();
    let (mut cx, mut cy, mut shelf_h, mut used_w, mut est_quads) = (PAD, PAD, 0u32, 0u32, 0usize);

    for cmd in commands {
        match cmd {
            DrawCmd::Text(run) if run.color[3] > 0 => {
                let shaped = apus_text::shape_text_styled(
                    &run.text,
                    run.font_size,
                    run.max_width,
                    to_shaping_align(run.align),
                    1.0,
                    to_shaping_style(run),
                );
                est_quads += shaped.glyphs.len();
                for g in &shaped.glyphs {
                    if let std::collections::hash_map::Entry::Vacant(e) = glyph_map.entry(g.key) {
                        if cx + g.width + PAD > MAX_ATLAS_W && cx > PAD {
                            cx = PAD;
                            cy += shelf_h + PAD;
                            shelf_h = 0;
                        }
                        e.insert(PackedGlyph { x: cx, y: cy, w: g.width, h: g.height });
                        copies.push(AtlasCopy { x: cx, y: cy, w: g.width, h: g.height, src: Arc::clone(&g.pixels) });
                        cx += g.width + PAD;
                        shelf_h = shelf_h.max(g.height);
                        used_w = used_w.max(cx);
                    }
                }
                shaped_runs.push(Some(shaped));
            }
            DrawCmd::FillRect { .. } | DrawCmd::FillGradientRect { .. } | DrawCmd::StrokeRect { .. } | DrawCmd::BoxShadow { .. } => {
                est_quads += 1;
                shaped_runs.push(None);
            }
            _ => shaped_runs.push(None),
        }
    }

    let (atlas_width, atlas_height, atlas_pixels) = if copies.is_empty() {
        (0, 0, Vec::new())
    } else {
        let (aw, ah) = (used_w.max(1), (cy + shelf_h + PAD).max(1));
        let mut pixels = vec![0u8; (aw as usize) * (ah as usize)];
        for item in &copies {
            for row in 0..item.h as usize {
                let dst = (item.y as usize + row) * aw as usize + item.x as usize;
                let s = row * (item.w as usize);
                pixels[dst..dst + item.w as usize].copy_from_slice(&item.src[s..s + item.w as usize]);
            }
        }
        (aw, ah, pixels)
    };

    let (inv_aw, inv_ah) = (
        if atlas_width > 0 { 1.0 / atlas_width as f32 } else { 0.0 },
        if atlas_height > 0 { 1.0 / atlas_height as f32 } else { 0.0 },
    );
    let mut clear = [0, 0, 0, 255];
    let mut quads = Vec::with_capacity(est_quads);
    let mut clips: Vec<Rect> = Vec::new();

    for (cmd, shaped_opt) in commands.iter().zip(shaped_runs.iter()) {
        let clip = clips.last().copied();
        match cmd {
            DrawCmd::Clear(c) => {
                clear = *c;
                quads.clear();
            }
            DrawCmd::PushClip(r) => clips.push(*r),
            DrawCmd::PopClip => {
                clips.pop();
            }
            DrawCmd::FillRect { rect, color, radius } if rect.w > 0.0 && rect.h > 0.0 && color[3] > 0 => {
                quads.push(GpuQuad::solid_rect(*rect, *color, *radius).with_clip(clip));
            }
            DrawCmd::FillGradientRect { rect, start_color, end_color, radius, .. } if rect.w > 0.0 && rect.h > 0.0 => {
                let mid = std::array::from_fn(|i| ((start_color[i] as u16 + end_color[i] as u16) / 2) as u8);
                if mid[3] > 0 {
                    quads.push(GpuQuad::solid_rect(*rect, mid, *radius).with_clip(clip));
                }
            }
            DrawCmd::StrokeRect { rect, color, width, radius } if rect.w > 0.0 && rect.h > 0.0 && *width > 0.0 && color[3] > 0 => {
                quads.push(GpuQuad::solid_rect(*rect, [color[0], color[1], color[2], (color[3] / 3).max(1)], *radius).with_clip(clip));
            }
            DrawCmd::BoxShadow { rect, offset_x, offset_y, color, radius, .. } if rect.w > 0.0 && rect.h > 0.0 && color[3] > 0 => {
                let sr = Rect { x: rect.x + *offset_x, y: rect.y + *offset_y, w: rect.w, h: rect.h };
                quads.push(GpuQuad::solid_rect(sr, *color, *radius).with_clip(clip));
            }
            DrawCmd::Text(run) => {
                if let Some(shaped) = shaped_opt {
                    for g in &shaped.glyphs {
                        let Some(slot) = glyph_map.get(&g.key) else { continue };
                        let uv = [
                            slot.x as f32 * inv_aw,
                            slot.y as f32 * inv_ah,
                            (slot.x + slot.w) as f32 * inv_aw,
                            (slot.y + slot.h) as f32 * inv_ah,
                        ];
                        let r = Rect { x: (run.x + g.x).round(), y: (run.y + g.y).round(), w: g.width as f32, h: g.height as f32 };
                        quads.push(GpuQuad::alpha_mask(r, uv, run.color).with_clip(clip));
                    }
                }
            }
            _ => {}
        }
    }

    GpuScene { clear, quads, atlas_width, atlas_height, atlas_pixels }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_rect_and_clear() {
        let mut r = SoftwareRenderer;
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
        let mut fb = Framebuffer::new(40, 40);
        fill_rounded_rect(&mut fb, Rect { x: 0.0, y: 0.0, w: 40.0, h: 40.0 }, [255, 255, 255, 255], 12.0, None);
        assert_eq!(fb.pixel(0, 0)[3], 0);
        assert_eq!(fb.pixel(20, 20), [255, 255, 255, 255]);
        assert_eq!(fb.pixel(39, 39)[3], 0);
    }

    #[test]
    fn text_renders_glyph_pixels() {
        let mut fb = Framebuffer::new(64, 32);
        draw_text(
            &mut fb,
            &TextRun {
                x: 4.0,
                y: 4.0,
                text: Arc::from("A"),
                font_size: 16.0,
                font_family: GpuFontFamily::SansSerif,
                font_weight: GpuFontWeight::Normal,
                color: [255, 255, 255, 255],
                max_width: None,
                align: TextAlign::Start,
            },
            None,
        );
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
    fn lowers_display_list_into_quads_and_glyph_atlas() {
        let cmds = vec![
            DrawCmd::Clear([10, 20, 30, 255]),
            DrawCmd::FillRect { rect: Rect { x: 4.0, y: 4.0, w: 100.0, h: 40.0 }, color: [255, 0, 0, 255], radius: 8.0 },
            DrawCmd::Text(TextRun {
                x: 8.0,
                y: 8.0,
                text: Arc::from("AA"),
                font_size: 8.0,
                font_family: GpuFontFamily::SansSerif,
                font_weight: GpuFontWeight::Normal,
                color: [255, 255, 255, 255],
                max_width: None,
                align: TextAlign::Start,
            }),
        ];
        let scene = lower_display_list(&cmds);
        assert_eq!(scene.clear, [10, 20, 30, 255]);
        assert_eq!(scene.quads.len(), 3);
        assert!(scene.atlas_width > 0 && scene.atlas_height > 0);
        assert!(scene.atlas_pixels.iter().any(|&v| v > 0));
    }

    #[test]
    fn renders_svg_image_with_rounded_clip() {
        let mut r = SoftwareRenderer;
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
        let mut r = SoftwareRenderer;
        let mut fb = r.create_surface(SurfaceDesc { width: 80, height: 60, scale: 1.0 }).unwrap();
        let rect = Rect { x: 16.0, y: 12.0, w: 48.0, h: 32.0 };
        let cmds = vec![
            DrawCmd::Clear([15, 23, 42, 255]),
            DrawCmd::BoxShadow { rect, offset_x: 0.0, offset_y: 4.0, blur: 8.0, color: [0, 0, 0, 128], radius: 6.0 },
            DrawCmd::FillGradientRect { rect, start_color: [255, 0, 0, 255], end_color: [0, 0, 255, 255], angle_deg: 90.0, radius: 6.0 },
            DrawCmd::StrokeRect { rect, color: [255, 255, 255, 255], width: 2.0, radius: 6.0 },
        ];
        r.submit(&mut fb, &cmds).unwrap();
        assert!(fb.pixel(22, 28)[0] > fb.pixel(58, 28)[0]);
        assert!(fb.pixel(58, 28)[2] > fb.pixel(22, 28)[2]);
        assert_eq!(fb.pixel(40, 12), [255, 255, 255, 255]);
        assert!(fb.pixel(40, 48)[0] < 15);
    }

    #[test]
    fn bgra_surface_matches_rgba_pixels_and_png() {
        let mut r = SoftwareRenderer;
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
    fn dirty_rect_partial_redraw_matches_full_render() {
        let mut r = SoftwareRenderer;
        let vp = Rect { x: 0.0, y: 0.0, w: 120.0, h: 80.0 };
        let prev = vec![
            DrawCmd::Clear([15, 23, 42, 255]),
            DrawCmd::FillRect { rect: Rect { x: 8.0, y: 8.0, w: 40.0, h: 20.0 }, color: [37, 99, 235, 255], radius: 4.0 },
            DrawCmd::FillRect { rect: Rect { x: 60.0, y: 40.0, w: 40.0, h: 20.0 }, color: [51, 65, 85, 255], radius: 4.0 },
        ];
        let next = vec![
            DrawCmd::Clear([15, 23, 42, 255]),
            DrawCmd::FillRect { rect: Rect { x: 8.0, y: 8.0, w: 40.0, h: 20.0 }, color: [37, 99, 235, 255], radius: 4.0 },
            DrawCmd::FillRect { rect: Rect { x: 60.0, y: 40.0, w: 40.0, h: 20.0 }, color: [16, 185, 129, 255], radius: 4.0 },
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
}
