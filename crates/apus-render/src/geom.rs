use apus_gpu::{Color, DrawCmd, Rect};

#[inline(always)]
pub fn div255(x: u32) -> u8 {
    ((x + 1 + (x >> 8)) >> 8) as u8
}

#[inline(always)]
pub fn pack_color(c: Color) -> u32 {
    u32::from_ne_bytes(c)
}

#[inline(always)]
pub fn swap_rb_u32(p: u32) -> u32 {
    #[cfg(target_endian = "little")]
    {
        (p & 0xFF00_FF00) | ((p & 0x00FF_0000) >> 16) | ((p & 0x0000_00FF) << 16)
    }
    #[cfg(not(target_endian = "little"))]
    {
        let c = p.to_ne_bytes();
        u32::from_ne_bytes([c[2], c[1], c[0], c[3]])
    }
}

#[inline(always)]
pub fn blend_opaque_swar(dst: u32, src_rb_a: u32, src_g_a: u32, inv_a: u32) -> u32 {
    #[cfg(target_endian = "little")]
    {
        let d_rb = dst & 0x00FF_00FF;
        let d_g = (dst >> 8) & 0x00FF;
        let rb = d_rb * inv_a + src_rb_a;
        let g = d_g * inv_a + src_g_a;
        let rb_out = ((rb + 0x0001_0001 + ((rb >> 8) & 0x00FF_00FF)) >> 8) & 0x00FF_00FF;
        let g_out = ((g + 1 + (g >> 8)) >> 8) & 0x00FF;
        rb_out | (g_out << 8) | 0xFF00_0000
    }
    #[cfg(not(target_endian = "little"))]
    {
        let mut px = dst.to_ne_bytes();
        let sr = src_rb_a & 0xFFFF;
        let sb = src_rb_a >> 16;
        px[0] = div255(sr + px[0] as u32 * inv_a);
        px[1] = div255(src_g_a + px[1] as u32 * inv_a);
        px[2] = div255(sb + px[2] as u32 * inv_a);
        px[3] = 255;
        u32::from_ne_bytes(px)
    }
}

#[inline(always)]
pub fn swar_premul(color: Color, a: u32) -> (u32, u32, u32) {
    let rb = (color[0] as u32 | ((color[2] as u32) << 16)) * a;
    let g = color[1] as u32 * a;
    (rb, g, 255 - a)
}

#[inline(always)]
pub fn blend_pixel_over(px: &mut [u8; 4], color: Color, alpha: u8) {
    let (sa, da) = (alpha as f32 / 255.0, px[3] as f32 / 255.0);
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 0.0 {
        return;
    }
    let inv = 1.0 - sa;
    for c in 0..3 {
        let out = ((color[c] as f32 / 255.0) * sa + (px[c] as f32 / 255.0) * da * inv) / out_a;
        px[c] = (out * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
    }
    px[3] = (out_a * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
}

#[inline(always)]
pub fn blend_u32_any(dst: u32, color: Color, alpha: u8, opaque_dst: bool) -> u32 {
    if alpha == 0 {
        return dst;
    }
    if alpha == 255 {
        return pack_color([color[0], color[1], color[2], 255]);
    }
    if opaque_dst || (dst.to_ne_bytes()[3] == 255) {
        let (rb, g, inv) = swar_premul(color, alpha as u32);
        return blend_opaque_swar(dst, rb, g, inv);
    }
    let mut px = dst.to_ne_bytes();
    blend_pixel_over(&mut px, color, alpha);
    u32::from_ne_bytes(px)
}

#[inline(always)]
pub fn scale_rect(r: Rect, s: f32) -> Rect {
    Rect { x: r.x * s, y: r.y * s, w: r.w * s, h: r.h * s }
}

#[inline(always)]
pub fn inflate_rect(r: Rect, pad: f32) -> Rect {
    Rect { x: r.x - pad, y: r.y - pad, w: r.w + pad * 2.0, h: r.h + pad * 2.0 }
}

#[inline(always)]
pub fn intersect_rect(a: Rect, b: Rect) -> Rect {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = a.right().min(b.right());
    let y1 = a.bottom().min(b.bottom());
    Rect { x: x0, y: y0, w: (x1 - x0).max(0.0), h: (y1 - y0).max(0.0) }
}

#[inline(always)]
pub fn intersect_opt_rect(a: Option<Rect>, b: Option<Rect>) -> Option<Rect> {
    match (a, b) {
        (Some(a), Some(b)) => Some(intersect_rect(a, b)),
        (a, b) => a.or(b),
    }
}

pub fn union_rect(a: Option<Rect>, b: Rect) -> Option<Rect> {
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

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BoxGeom {
    pub cx: f32,
    pub cy: f32,
    pub hx: f32,
    pub hy: f32,
    pub r: f32,
}

impl BoxGeom {
    pub const EMPTY: Self = Self { cx: 0.0, cy: 0.0, hx: 0.0, hy: 0.0, r: 0.0 };

    #[inline]
    pub fn new(rect: Rect, radius: f32) -> Self {
        let hx = rect.w * 0.5;
        let hy = rect.h * 0.5;
        Self { cx: rect.x + hx, cy: rect.y + hy, hx, hy, r: radius.max(0.0).min(hx).min(hy) }
    }

    #[inline]
    pub fn inner_bounds(self, rect: Rect) -> (i32, i32, i32, i32) {
        (
            (rect.x + self.r).ceil() as i32,
            (rect.right() - self.r).floor() as i32,
            (rect.y + self.r).ceil() as i32,
            (rect.bottom() - self.r).floor() as i32,
        )
    }

    #[inline(always)]
    pub fn flat_y(self, y: i32, inner: (i32, i32, i32, i32)) -> bool {
        self.r <= 0.0 || (y >= inner.2 && y < inner.3)
    }

    #[inline(always)]
    pub fn flat_x_range(self) -> (f32, f32) {
        (self.cx - self.hx + self.r, self.cx + self.hx - self.r)
    }

    #[inline(always)]
    pub fn row_is_flat(self, y: f32) -> bool {
        self.r <= 0.0 || (y >= self.cy - self.hy + self.r && y < self.cy + self.hy - self.r)
    }

    #[inline(always)]
    pub fn corner_coverage(self, px: f32, py: f32) -> f32 {
        let qx = (px - self.cx).abs() - (self.hx - self.r);
        let qy = (py - self.cy).abs() - (self.hy - self.r);
        if qx > 0.0 && qy > 0.0 {
            let d2 = qx * qx + qy * qy;
            let outer = self.r + 0.5;
            if d2 >= outer * outer {
                return 0.0;
            }
            if self.r > 0.5 {
                let inner = self.r - 0.5;
                if d2 <= inner * inner {
                    return 1.0;
                }
            }
            return (0.5 - (d2.sqrt() - self.r)).clamp(0.0, 1.0);
        }
        let d = qx.max(qy) - self.r;
        (0.5 - d).clamp(0.0, 1.0)
    }

    #[inline(always)]
    pub fn coverage(self, x: i32, y: f32) -> f32 {
        if self.r <= 0.0 {
            return 1.0;
        }
        let px = x as f32 + 0.5;
        let (l, r) = self.flat_x_range();
        if (px >= l && px < r) || self.row_is_flat(y) {
            return 1.0;
        }
        self.corner_coverage(px, y)
    }

    #[inline(always)]
    pub fn sdf(self, px: f32, py: f32) -> f32 {
        let qx = (px - self.cx).abs() - (self.hx - self.r);
        let qy = (py - self.cy).abs() - (self.hy - self.r);
        let qxp = qx.max(0.0);
        let qyp = qy.max(0.0);
        (qxp * qxp + qyp * qyp).sqrt() + qx.max(qy).min(0.0) - self.r
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Clip {
    pub rect: Rect,
    pub radius: f32,
}

#[derive(Default)]
pub struct ClipStack {
    inline: [Clip; 8],
    len: usize,
    overflow: Vec<Clip>,
}

impl ClipStack {
    #[inline]
    pub fn push(&mut self, clip: Clip) {
        if self.len < self.inline.len() {
            self.inline[self.len] = clip;
            self.len += 1;
        } else {
            self.overflow.push(clip);
        }
    }

    #[inline]
    pub fn pop(&mut self) {
        if !self.overflow.is_empty() {
            self.overflow.pop();
        } else if self.len > 0 {
            self.len -= 1;
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = Clip> + '_ {
        self.inline[..self.len].iter().copied().chain(self.overflow.iter().copied())
    }

    pub fn combined_rect(&self) -> Option<Rect> {
        self.iter().map(|c| c.rect).reduce(intersect_rect)
    }
}

#[inline]
pub fn clip_step(clips: &mut ClipStack, cmd: &DrawCmd, scale: f32) -> bool {
    match cmd {
        DrawCmd::PushClip(r) => {
            clips.push(Clip { rect: scale_rect(*r, scale), radius: 0.0 });
            true
        }
        DrawCmd::PushClipRounded { rect, radius } => {
            clips.push(Clip { rect: scale_rect(*rect, scale), radius: radius * scale });
            true
        }
        DrawCmd::PopClip => {
            clips.pop();
            true
        }
        _ => false,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ClipState {
    pub bounds: Option<Rect>,
    pub rounded: [BoxGeom; 8],
    pub rounded_len: usize,
}

impl ClipState {
    pub const NONE: Self = Self { bounds: None, rounded: [BoxGeom::EMPTY; 8], rounded_len: 0 };

    pub fn from_stack(stack: &ClipStack, extra: Option<Rect>) -> Self {
        let mut state = ClipState { bounds: extra, ..Self::NONE };
        for clip in stack.iter() {
            state.bounds = intersect_opt_rect(state.bounds, Some(clip.rect));
            if clip.radius > 0.0 && state.rounded_len < state.rounded.len() {
                state.rounded[state.rounded_len] = BoxGeom::new(clip.rect, clip.radius);
                state.rounded_len += 1;
            }
        }
        state
    }

    #[inline(always)]
    pub fn has_rounded(&self) -> bool {
        self.rounded_len > 0
    }

    #[inline(always)]
    pub fn coverage(&self, x: i32, y: f32) -> f32 {
        if self.rounded_len == 0 {
            return 1.0;
        }
        let mut cov = 1.0f32;
        for mask in &self.rounded[..self.rounded_len] {
            cov *= mask.coverage(x, y);
            if cov <= 0.0 {
                return 0.0;
            }
        }
        cov
    }

    #[inline]
    pub fn full_x_range(&self, y: f32) -> (i32, i32) {
        let mut lo = i32::MIN;
        let mut hi = i32::MAX;
        for mask in &self.rounded[..self.rounded_len] {
            if mask.row_is_flat(y) {
                continue;
            }
            let (l, r) = mask.flat_x_range();
            lo = lo.max((l - 0.5).ceil() as i32);
            hi = hi.min((r - 0.5).ceil() as i32);
        }
        (lo, hi)
    }

    #[inline]
    pub fn clip_bounds(&self, fb_w: u32, fb_h: u32, bounds: Rect) -> Option<(i32, i32, i32, i32)> {
        let (mut x0, mut y0) = (bounds.x.floor() as i32, bounds.y.floor() as i32);
        let (mut x1, mut y1) = (bounds.right().ceil() as i32, bounds.bottom().ceil() as i32);
        if let Some(c) = self.bounds {
            x0 = x0.max(c.x.floor() as i32);
            y0 = y0.max(c.y.floor() as i32);
            x1 = x1.min(c.right().ceil() as i32);
            y1 = y1.min(c.bottom().ceil() as i32);
        }
        let (xs, xe, ys, ye) = (x0.max(0), x1.min(fb_w as i32), y0.max(0), y1.min(fb_h as i32));
        (xs < xe && ys < ye).then_some((xs, xe, ys, ye))
    }
}
