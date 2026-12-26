use apus_gpu::Color;

use crate::geom::{
    blend_opaque_swar, blend_pixel_over, blend_u32_any, div255, pack_color, swap_rb_u32, swar_premul, BoxGeom,
    ClipState,
};
use crate::scene::{Prim, PrimKind, TileScratch, TILE_H, TILE_PIXELS, TILE_W};
use crate::{Framebuffer, PixelFormat};

const PARALLEL_ACTIVE_TILES: usize = 64;

pub fn rasterize_tiles(fb: &mut Framebuffer, scratch: &TileScratch) {
    let (atx0, atx1) = scratch.active_tx;
    let (aty0, aty1) = scratch.active_ty;
    if atx0 >= atx1 || aty0 >= aty1 {
        return;
    }
    let (fb_w, fb_h, format) = (fb.width, fb.height, fb.format);
    let band_bytes = TILE_H * (fb_w as usize) * 4;
    let end_byte = (aty1 * band_bytes).min(fb.pixels.len());
    let active = &mut fb.pixels[aty0 * band_bytes..end_byte];
    let raster = |local_band: usize, band_px: &mut [u8], buf: &mut [u32; TILE_PIXELS]| {
        rasterize_band(band_px, aty0 + local_band, fb_w, fb_h, format, scratch, buf);
    };
    if scratch.active_tiles >= PARALLEL_ACTIVE_TILES && (aty1 - aty0) >= 4 {
        apus_gpu::pool::parallel_chunks_mut(active, band_bytes, |b, px| raster(b, px, &mut [0; TILE_PIXELS]));
    } else {
        let mut tile_buf = [0u32; TILE_PIXELS];
        for (b, px) in active.chunks_mut(band_bytes).enumerate() {
            raster(b, px, &mut tile_buf);
        }
    }
}

fn rasterize_band(
    band_px: &mut [u8],
    ty: usize,
    fb_w: u32,
    fb_h: u32,
    format: PixelFormat,
    scratch: &TileScratch,
    tile_buf: &mut [u32; TILE_PIXELS],
) {
    let (atx0, atx1) = scratch.active_tx;
    let (band_y0, row_stride) = ((ty * TILE_H) as i32, fb_w as usize * 4);
    let tile_row_idx = ty * scratch.tiles_x;
    let mut tx = atx0;
    while tx < atx1 {
        let tile = scratch.tiles[tile_row_idx + tx];
        let (ax0, ay0, ax1, ay1) = scratch.tile_active_rect(tx, ty, fb_w, fb_h);
        if ax0 >= ax1 || ay0 >= ay1 {
            tx += 1;
            continue;
        }
        let (aw, ah, x_off) = ((ax1 - ax0) as usize, (ay1 - ay0) as usize, (ax0 as usize) * 4);
        let row_at = |ly: usize| ((ay0 - band_y0) as usize + ly) * row_stride + x_off;
        if tile.count == 0 {
            if !tile.has_base {
                tx += 1;
                continue;
            }
            let mut end_x = ax1;
            let mut next_tx = tx + 1;
            while next_tx < atx1 {
                let nt = scratch.tiles[tile_row_idx + next_tx];
                let (nax0, nay0, nax1, nay1) = scratch.tile_active_rect(next_tx, ty, fb_w, fb_h);
                if nt.count != 0
                    || !nt.has_base
                    || nt.base_color != tile.base_color
                    || nax0 != end_x
                    || nay0 != ay0
                    || nay1 != ay1
                {
                    break;
                }
                end_x = nax1;
                next_tx += 1;
            }
            let bytes = tile.base_color.to_ne_bytes();
            for ly in 0..ah {
                let r = row_at(ly);
                band_px[r..r + (end_x - ax0) as usize * 4].as_chunks_mut::<4>().0.fill(bytes);
            }
            tx = next_tx;
            continue;
        }
        if tile.has_base {
            tile_buf[..ah * TILE_W].fill(tile.base_color);
        } else {
            for ly in 0..ah {
                let r = row_at(ly);
                for (d, &s) in
                    tile_buf[ly * TILE_W..ly * TILE_W + aw].iter_mut().zip(band_px[r..r + aw * 4].as_chunks::<4>().0)
                {
                    *d = u32::from_ne_bytes(s);
                }
            }
        }
        let mut ctx = TileCanvas { buf: tile_buf, ax0, ay0, ax1, ay1, opaque: tile.opaque_base, format };
        let (mut blk_idx, mut remaining) = (tile.head, tile.count as usize);
        while blk_idx != u32::MAX && remaining > 0 {
            let blk = &scratch.blocks[blk_idx as usize];
            let take = remaining.min(blk.cmds.len());
            for &prim_idx in &blk.cmds[..take] {
                let prim = &scratch.prims[prim_idx as usize];
                ctx.draw(prim, &scratch.clips[prim.clip_idx as usize]);
            }
            remaining -= take;
            blk_idx = blk.next;
        }
        for ly in 0..ah {
            let r = row_at(ly);
            for (d, &s) in
                band_px[r..r + aw * 4].as_chunks_mut::<4>().0.iter_mut().zip(&tile_buf[ly * TILE_W..ly * TILE_W + aw])
            {
                *d = s.to_ne_bytes();
            }
        }
        tx += 1;
    }
}

#[derive(Clone, Copy)]
struct RectPx {
    xs: i32,
    xe: i32,
    ys: i32,
    ye: i32,
}

struct TileCanvas<'a> {
    buf: &'a mut [u32; TILE_PIXELS],
    ax0: i32,
    ay0: i32,
    ax1: i32,
    ay1: i32,
    opaque: bool,
    format: PixelFormat,
}

impl TileCanvas<'_> {
    #[inline(always)]
    fn row_mut(&mut self, y: i32) -> &mut [u32] {
        let ly = (y - self.ay0) as usize;
        &mut self.buf[ly * TILE_W..ly * TILE_W + (self.ax1 - self.ax0) as usize]
    }

    #[inline(always)]
    fn blend_px(&mut self, x: i32, y: i32, color: Color, alpha: u8) {
        if alpha == 0 || x < self.ax0 || x >= self.ax1 || y < self.ay0 || y >= self.ay1 {
            return;
        }
        let idx = (y - self.ay0) as usize * TILE_W + (x - self.ax0) as usize;
        self.buf[idx] = blend_u32_any(self.buf[idx], color, alpha, self.opaque);
    }

    #[inline(always)]
    fn blend_clipped(&mut self, clip: &ClipState, x: i32, y: i32, color: Color, alpha: u8) {
        if alpha == 0 {
            return;
        }
        if clip.has_rounded() {
            let cov = clip.coverage(x, y as f32 + 0.5);
            if cov <= 0.0 {
                return;
            }
            if cov < 1.0 {
                let a = (alpha as f32 * cov + 0.5) as u8;
                if a == 0 {
                    return;
                }
                self.blend_px(x, y, color, a);
                return;
            }
        }
        self.blend_px(x, y, color, alpha);
    }

    #[inline]
    fn fill_span(&mut self, y: i32, x0: i32, x1: i32, color: Color) {
        let a = color[3];
        let (sx, ex) = (x0.max(self.ax0), x1.min(self.ax1));
        if a == 0 || y < self.ay0 || y >= self.ay1 || sx >= ex {
            return;
        }
        let (lx0, lx1) = ((sx - self.ax0) as usize, (ex - self.ax0) as usize);
        let opaque = self.opaque;
        let span = &mut self.row_mut(y)[lx0..lx1];
        if a == 255 {
            span.fill(pack_color(color));
        } else {
            let (rb, g, inv) = swar_premul(color, a as u32);
            for px in span {
                if opaque || px.to_ne_bytes()[3] == 255 {
                    *px = blend_opaque_swar(*px, rb, g, inv);
                } else {
                    let mut b = px.to_ne_bytes();
                    blend_pixel_over(&mut b, color, a);
                    *px = u32::from_ne_bytes(b);
                }
            }
        }
    }

    #[inline]
    fn fill_span_clipped(&mut self, clip: &ClipState, y: i32, x0: i32, x1: i32, color: Color) {
        let (sx, ex) = (x0.max(self.ax0), x1.min(self.ax1));
        if sx >= ex || color[3] == 0 {
            return;
        }
        if !clip.has_rounded() {
            self.fill_span(y, sx, ex, color);
            return;
        }
        let py = y as f32 + 0.5;
        let (lo, hi) = clip.full_x_range(py);
        let (mid0, mid1) = (sx.max(lo), ex.min(hi));
        if mid0 < mid1 {
            self.fill_span(y, mid0, mid1, color);
        }
        for x in (sx..mid0.min(ex)).chain(mid1.max(sx)..ex) {
            let cov = clip.coverage(x, py);
            if cov > 0.0 {
                self.blend_px(x, y, color, (color[3] as f32 * cov + 0.5) as u8);
            }
        }
    }

    fn fill_rect(&mut self, clip: &ClipState, color: Color, geom: BoxGeom, inner: (i32, i32, i32, i32), r: RectPx) {
        for y in r.ys..r.ye {
            if geom.r <= 0.0 || geom.flat_y(y, inner) {
                self.fill_span_clipped(clip, y, r.xs, r.xe, color);
                continue;
            }
            let (ml, mr, py) = (r.xs.max(inner.0), r.xe.min(inner.1), y as f32 + 0.5);
            self.fill_span_clipped(clip, y, ml, mr, color);
            for x in (r.xs..ml.min(r.xe)).chain(mr.max(r.xs)..r.xe) {
                let cov = geom.corner_coverage(x as f32 + 0.5, py);
                if cov > 0.0 {
                    let a = if cov >= 1.0 { color[3] } else { (color[3] as f32 * cov + 0.5) as u8 };
                    self.blend_clipped(clip, x, y, color, a);
                }
            }
        }
    }

    fn gradient_rect(&mut self, clip: &ClipState, p: &PrimKind, inner: (i32, i32, i32, i32), r: RectPx) {
        let PrimKind::FillGradientRect { start, end, dx, dy, inv_span, geom, .. } = p else { return };
        let (step_x, opaque) = (dx * inv_span, start[3] == 255 && end[3] == 255);
        let d = [end[0] as f32 - start[0] as f32, end[1] as f32 - start[1] as f32, end[2] as f32 - start[2] as f32];
        for y in r.ys..r.ye {
            let py = y as f32 + 0.5;
            let flat_y = geom.flat_y(y, inner);
            let mut t = ((r.xs as f32 + 0.5 - geom.cx) * dx + (py - geom.cy) * dy) * inv_span + 0.5;
            if flat_y && opaque && !clip.has_rounded() {
                let (lx0, lx1) = ((r.xs - self.ax0) as usize, (r.xe - self.ax0) as usize);
                let span = &mut self.row_mut(y)[lx0..lx1];
                let t_end = t + step_x * (span.len().saturating_sub(1) as f32);
                if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&t_end) {
                    let mut c = [
                        ((start[0] as f32 + d[0] * t) * 65536.0 + 32768.0) as i32,
                        ((start[1] as f32 + d[1] * t) * 65536.0 + 32768.0) as i32,
                        ((start[2] as f32 + d[2] * t) * 65536.0 + 32768.0) as i32,
                    ];
                    let step = [
                        (d[0] * step_x * 65536.0) as i32,
                        (d[1] * step_x * 65536.0) as i32,
                        (d[2] * step_x * 65536.0) as i32,
                    ];
                    for px in span {
                        *px = pack_color([(c[0] >> 16) as u8, (c[1] >> 16) as u8, (c[2] >> 16) as u8, 255]);
                        for i in 0..3 {
                            c[i] += step[i];
                        }
                    }
                } else {
                    for px in span {
                        let u = t.clamp(0.0, 1.0);
                        *px = pack_color([
                            (start[0] as f32 + d[0] * u + 0.5) as u8,
                            (start[1] as f32 + d[1] * u + 0.5) as u8,
                            (start[2] as f32 + d[2] * u + 0.5) as u8,
                            255,
                        ]);
                        t += step_x;
                    }
                }
                continue;
            }
            for x in r.xs..r.xe {
                let cov = if flat_y || (x >= inner.0 && x < inner.1) {
                    1.0
                } else {
                    geom.corner_coverage(x as f32 + 0.5, py)
                };
                if cov > 0.0 {
                    let u = t.clamp(0.0, 1.0);
                    let inv = 1.0 - u;
                    let mut col = [0u8; 4];
                    for i in 0..4 {
                        col[i] = (start[i] as f32 * inv + end[i] as f32 * u + 0.5) as u8;
                    }
                    self.blend_clipped(clip, x, y, col, (col[3] as f32 * cov + 0.5) as u8);
                }
                t += step_x;
            }
        }
    }

    fn stroke_rect(&mut self, clip: &ClipState, p: &PrimKind, inner: (i32, i32, i32, i32), r: RectPx) {
        let PrimKind::StrokeRect { color, width, geom, edge_x, flat_y, .. } = p else { return };
        let (half_w, base_a) = (*width * 0.5, color[3] as f32);
        let (ex0, ex1) = *edge_x;
        let (sy0, sy1) = *flat_y;
        let ring_a = |d: f32| (base_a * (0.5 - d).clamp(0.0, 1.0) + 0.5) as u8;
        for y in r.ys..r.ye {
            let py = y as f32 + 0.5;
            if y >= sy0 && y < sy1 {
                let left_end = ex0.min(r.xe);
                let right_start = ex1.max(left_end).max(r.xs);
                for x in (r.xs..left_end).chain(right_start..r.xe) {
                    let a = ring_a(((x as f32 + 0.5 - geom.cx).abs() - geom.hx + half_w).abs() - half_w);
                    self.blend_clipped(clip, x, y, *color, a);
                }
                continue;
            }
            let (ml, mr) = (r.xs.max(inner.0), r.xe.min(inner.1));
            if ml < mr {
                let a = ring_a(((py - geom.cy).abs() - geom.hy + half_w).abs() - half_w);
                if a > 0 {
                    self.fill_span_clipped(clip, y, ml, mr, [color[0], color[1], color[2], a]);
                }
            }
            for x in (r.xs..ml.min(r.xe)).chain(mr.max(r.xs)..r.xe) {
                let a = ring_a((geom.sdf(x as f32 + 0.5, py) + half_w).abs() - half_w);
                self.blend_clipped(clip, x, y, *color, a);
            }
        }
    }

    fn box_shadow(&mut self, clip: &ClipState, p: &PrimKind, inner: (i32, i32, i32, i32), r: RectPx) {
        let PrimKind::BoxShadow { blur, color, geom, occluder, precomputed, .. } = p else { return };
        if let Some(mask) = precomputed {
            let (mw, mh) = (mask.width as i32, mask.height as i32);
            let (rounded, opaque) = (clip.has_rounded(), self.opaque);
            for y in r.ys..r.ye {
                let my = y - mask.origin_y;
                if my < 0 || my >= mh {
                    continue;
                }
                let occ = occluder.filter(|&(_, _, oy0, oy1)| y >= oy0 && y < oy1);
                for x in r.xs..r.xe {
                    let mx = x - mask.origin_x;
                    if mx < 0 || mx >= mw || occ.is_some_and(|(ox0, ox1, _, _)| x >= ox0 && x < ox1) {
                        continue;
                    }
                    let a = mask.alpha[(my * mw + mx) as usize];
                    if a == 0 {
                        continue;
                    }
                    if rounded {
                        self.blend_clipped(clip, x, y, *color, a);
                    } else {
                        let idx = (y - self.ay0) as usize * TILE_W + (x - self.ax0) as usize;
                        self.buf[idx] = blend_u32_any(self.buf[idx], *color, a, opaque);
                    }
                }
            }
            return;
        }
        let spread = *blur;
        let (base_a, inv_blur) = (color[3] as f32, 1.0 / spread);
        let alpha_for = |d: f32| -> u8 {
            if d >= spread {
                return 0;
            }
            let t = (1.0 - d.max(0.0) * inv_blur).clamp(0.0, 1.0);
            (base_a * (t * t * (3.0 - 2.0 * t)) + 0.5) as u8
        };
        for y in r.ys..r.ye {
            let (py, ml, mr) = (y as f32 + 0.5, inner.0.clamp(r.xs, r.xe), inner.1.clamp(r.xs, r.xe));
            let flat_y = geom.flat_y(y, inner);
            let occ = occluder.filter(|&(_, _, oy0, oy1)| y >= oy0 && y < oy1);
            if ml < mr {
                let row_d = if flat_y { 0.0 } else { ((py - geom.cy).abs() - geom.hy).max(0.0) };
                let a = alpha_for(row_d);
                if a > 0 {
                    let col = [color[0], color[1], color[2], a];
                    match occ {
                        Some((ox0, ox1, _, _)) => {
                            if ml < ox0 {
                                self.fill_span_clipped(clip, y, ml, mr.min(ox0), col);
                            }
                            if mr > ox1 {
                                self.fill_span_clipped(clip, y, ml.max(ox1), mr, col);
                            }
                        }
                        None => self.fill_span_clipped(clip, y, ml, mr, col),
                    }
                }
            }
            for x in (r.xs..ml).chain(mr.max(r.xs)..r.xe) {
                if occ.is_some_and(|(ox0, ox1, _, _)| x >= ox0 && x < ox1) {
                    continue;
                }
                let d = if flat_y {
                    ((x as f32 + 0.5 - geom.cx).abs() - geom.hx).max(0.0)
                } else {
                    geom.sdf(x as f32 + 0.5, py)
                };
                self.blend_clipped(clip, x, y, *color, alpha_for(d));
            }
        }
    }

    fn image(&mut self, clip: &ClipState, p: &PrimKind, inner: (i32, i32, i32, i32), r: RectPx) {
        let PrimKind::Image { geom, draw_x, draw_y, inv_dw, inv_dh, opacity, img, .. } = p else { return };
        let (draw_x, draw_y, inv_dw, inv_dh, opacity) = (*draw_x, *draw_y, *inv_dw, *inv_dh, *opacity);
        let (src_w, src_h) = (img.width as usize, img.height as usize);
        let (iw, ih) = (src_w as f32, src_h as f32);
        let (bgra, rounded_clip, full_op, opaque_dst) =
            (self.format == PixelFormat::Bgra, clip.has_rounded(), opacity >= 0.999, self.opaque);
        let src_u32 = img.pixels.as_chunks::<4>().0;
        let fast =
            geom.r <= 0.0 && !rounded_clip && full_op && (inv_dw - 1.0).abs() < 1e-4 && (inv_dh - 1.0).abs() < 1e-4;
        for y in r.ys..r.ye {
            let (py, fy) = (y as f32 + 0.5, (y as f32 + 0.5 - draw_y) * inv_dh);
            if fy < 0.0 || fy >= ih {
                continue;
            }
            let src_row = (fy as usize).min(src_h - 1) * src_w;
            let lx0 = (r.xs - self.ax0) as usize;
            let row = self.row_mut(y);
            if fast {
                let fx0 = (r.xs as f32 + 0.5 - draw_x).floor() as i32;
                for (i, x) in (r.xs..r.xe).enumerate() {
                    let sx = fx0 + (x - r.xs);
                    if sx < 0 || sx as usize >= src_w {
                        continue;
                    }
                    let raw = u32::from_ne_bytes(src_u32[src_row + sx as usize]);
                    let a = raw.to_ne_bytes()[3];
                    let enc = if bgra { swap_rb_u32(raw) } else { raw };
                    if a > 0 {
                        row[lx0 + i] =
                            if a == 255 { enc } else { blend_u32_any(row[lx0 + i], enc.to_ne_bytes(), a, opaque_dst) };
                    }
                }
                continue;
            }
            let flat_y = geom.flat_y(y, inner);
            let mut fx = (r.xs as f32 + 0.5 - draw_x) * inv_dw;
            for x in r.xs..r.xe {
                if fx >= 0.0 && fx < iw {
                    let cov = if flat_y || (x >= inner.0 && x < inner.1) {
                        1.0
                    } else {
                        geom.corner_coverage(x as f32 + 0.5, py)
                    };
                    let clip_cov = if rounded_clip { clip.coverage(x, py) } else { 1.0 };
                    if cov > 0.0 && clip_cov > 0.0 {
                        let raw = u32::from_ne_bytes(src_u32[src_row + (fx as usize).min(src_w - 1)]);
                        let enc = if bgra { swap_rb_u32(raw) } else { raw };
                        let col = enc.to_ne_bytes();
                        if col[3] > 0 {
                            let alpha = if cov >= 0.999 && clip_cov >= 0.999 && full_op {
                                col[3]
                            } else {
                                (col[3] as f32 * cov * clip_cov * opacity + 0.5) as u8
                            };
                            if alpha > 0 {
                                let slot = lx0 + (x - r.xs) as usize;
                                row[slot] = blend_u32_any(row[slot], col, alpha, opaque_dst);
                            }
                        }
                    }
                }
                fx += inv_dw;
            }
        }
    }

    fn text(&mut self, clip: &ClipState, p: &PrimKind, r: RectPx) {
        let PrimKind::Text { ox, oy, color, shaped, range, slant } = p else { return };
        let (ox, oy, range) = (*ox, *oy, *range);
        let color_a = color[3] as u32;
        let (rounded, opaque_dst) = (clip.has_rounded(), self.opaque);
        let packed = pack_color([color[0], color[1], color[2], 255]);
        let (src_rb, src_g) = (color[0] as u32 | ((color[2] as u32) << 16), color[1] as u32);
        for g in &shaped.glyphs[range.0 as usize..range.1 as usize] {
            let (bx, by) = ((ox + g.x).round() as i32, (oy + g.y).round() as i32);
            let (gw, gh) = (g.width as i32, g.height as i32);
            if bx + gw + slant <= r.xs || bx >= r.xe || by + gh <= r.ys || by >= r.ye {
                continue;
            }
            let (r0, r1) = ((r.ys - by).max(0) as usize, (r.ye - by).min(gh).max(0) as usize);
            let stride = g.width as usize;
            for row_i in r0..r1 {
                let bx = bx + ((gh - row_i as i32) / 5).min(*slant);
                let c0 = (r.xs - bx).max(0) as usize;
                let c1 = (r.xe - bx).clamp(0, gw) as usize;
                if c0 >= c1 {
                    continue;
                }
                let dy = by + row_i as i32;
                let mask = &g.pixels[row_i * stride + c0..row_i * stride + c1];
                let lx0 = (bx + c0 as i32 - self.ax0) as usize;
                let dst = &mut self.row_mut(dy)[lx0..lx0 + (c1 - c0)];
                if rounded {
                    let py = dy as f32 + 0.5;
                    for (i, (dpx, &m)) in dst.iter_mut().zip(mask).enumerate() {
                        let cov = if m == 0 { 0.0 } else { clip.coverage(bx + c0 as i32 + i as i32, py) };
                        if cov > 0.0 {
                            let base = if color_a == 255 { m as f32 } else { m as f32 * color_a as f32 / 255.0 };
                            *dpx = blend_u32_any(*dpx, *color, (base * cov + 0.5) as u8, opaque_dst);
                        }
                    }
                } else {
                    for (dpx, &m) in dst.iter_mut().zip(mask) {
                        if m == 0 {
                            continue;
                        }
                        if opaque_dst {
                            let a = if color_a == 255 { m as u32 } else { div255(m as u32 * color_a) as u32 };
                            if a == 255 {
                                *dpx = packed;
                            } else if a > 0 {
                                *dpx = blend_opaque_swar(*dpx, src_rb * a, src_g * a, 255 - a);
                            }
                        } else {
                            let a = if color_a == 255 { m } else { div255(m as u32 * color_a) };
                            *dpx = blend_u32_any(*dpx, *color, a, false);
                        }
                    }
                }
            }
        }
    }

    fn draw(&mut self, prim: &Prim, clip: &ClipState) {
        let r = RectPx {
            xs: prim.bounds.0.max(self.ax0),
            xe: prim.bounds.1.min(self.ax1),
            ys: prim.bounds.2.max(self.ay0),
            ye: prim.bounds.3.min(self.ay1),
        };
        if r.xs >= r.xe || r.ys >= r.ye {
            return;
        }
        match &prim.kind {
            PrimKind::FillRect { color, geom, inner } => self.fill_rect(clip, *color, *geom, *inner, r),
            PrimKind::FillGradientRect { inner, .. } => self.gradient_rect(clip, &prim.kind, *inner, r),
            PrimKind::StrokeRect { inner, .. } => self.stroke_rect(clip, &prim.kind, *inner, r),
            PrimKind::BoxShadow { inner, .. } => self.box_shadow(clip, &prim.kind, *inner, r),
            PrimKind::Image { inner, .. } => self.image(clip, &prim.kind, *inner, r),
            PrimKind::Text { .. } => self.text(clip, &prim.kind, r),
        }
    }
}
