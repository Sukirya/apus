use apus_gpu::Color;

use crate::geom::{
    blend_opaque_swar, blend_pixel_over, blend_u32_any, div255, pack_color, swap_rb_u32, swar_premul, ClipState,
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

    let fb_w = fb.width;
    let fb_h = fb.height;
    let format = fb.format;
    let band_bytes = TILE_H * (fb_w as usize) * 4;
    let first_byte = aty0 * band_bytes;
    let end_byte = (aty1 * band_bytes).min(fb.pixels.len());
    let active_pixels = &mut fb.pixels[first_byte..end_byte];

    if scratch.active_tiles >= PARALLEL_ACTIVE_TILES && (aty1 - aty0) >= 4 {
        apus_gpu::pool::parallel_chunks_mut(active_pixels, band_bytes, |local_band, band_px| {
            let mut tile_buf = [0u32; TILE_PIXELS];
            rasterize_band(band_px, aty0 + local_band, fb_w, fb_h, format, scratch, &mut tile_buf);
        });
    } else {
        let mut tile_buf = [0u32; TILE_PIXELS];
        for (local_band, band_px) in active_pixels.chunks_mut(band_bytes).enumerate() {
            rasterize_band(band_px, aty0 + local_band, fb_w, fb_h, format, scratch, &mut tile_buf);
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
    let band_y0 = (ty * TILE_H) as i32;
    let row_stride = (fb_w as usize) * 4;
    let tile_row_idx = ty * scratch.tiles_x;

    let mut tx = atx0;
    while tx < atx1 {
        let tile = scratch.tiles[tile_row_idx + tx];
        let (ax0, ay0, ax1, ay1) = scratch.tile_active_rect(tx, ty, fb_w, fb_h);
        if ax0 >= ax1 || ay0 >= ay1 {
            tx += 1;
            continue;
        }
        let ah = (ay1 - ay0) as usize;

        if tile.count == 0 {
            if tile.has_base {
                let mut end_x = ax1;
                let mut next_tx = tx + 1;
                while next_tx < atx1 {
                    let nt = scratch.tiles[tile_row_idx + next_tx];
                    if nt.count != 0 || !nt.has_base || nt.base_color != tile.base_color {
                        break;
                    }
                    let (nax0, nay0, nax1, nay1) = scratch.tile_active_rect(next_tx, ty, fb_w, fb_h);
                    if nax0 != end_x || nay0 != ay0 || nay1 != ay1 {
                        break;
                    }
                    end_x = nax1;
                    next_tx += 1;
                }
                let run_w = (end_x - ax0) as usize;
                let x_byte_off = (ax0 as usize) * 4;
                let bytes = tile.base_color.to_ne_bytes();
                for ly in 0..ah {
                    let fb_row = ((ay0 - band_y0) as usize + ly) * row_stride + x_byte_off;
                    band_px[fb_row..fb_row + run_w * 4].as_chunks_mut::<4>().0.fill(bytes);
                }
                tx = next_tx;
                continue;
            }
            tx += 1;
            continue;
        }

        let aw = (ax1 - ax0) as usize;
        let x_byte_off = (ax0 as usize) * 4;

        if tile.has_base {
            tile_buf[..ah * TILE_W].fill(tile.base_color);
        } else {
            for ly in 0..ah {
                let fb_row = ((ay0 - band_y0) as usize + ly) * row_stride + x_byte_off;
                let src_chunks = band_px[fb_row..fb_row + aw * 4].as_chunks::<4>().0;
                let dst = &mut tile_buf[ly * TILE_W..ly * TILE_W + aw];
                for (d, &s) in dst.iter_mut().zip(src_chunks.iter()) {
                    *d = u32::from_ne_bytes(s);
                }
            }
        }

        let mut ctx = TileCanvas { buf: tile_buf, ax0, ay0, ax1, ay1, opaque: tile.opaque_base, format };

        let mut blk_idx = tile.head;
        let mut remaining = tile.count as usize;
        while blk_idx != u32::MAX && remaining > 0 {
            let blk = &scratch.blocks[blk_idx as usize];
            let take = remaining.min(blk.cmds.len());
            for &prim_idx in &blk.cmds[..take] {
                let prim = &scratch.prims[prim_idx as usize];
                let clip = &scratch.clips[prim.clip_idx as usize];
                draw_prim_in_tile(&mut ctx, prim, clip);
            }
            remaining -= take;
            blk_idx = blk.next;
        }

        if aw == TILE_W {
            for ly in 0..ah {
                let fb_row = ((ay0 - band_y0) as usize + ly) * row_stride + x_byte_off;
                let dst_chunks = band_px[fb_row..fb_row + TILE_W * 4].as_chunks_mut::<4>().0;
                let src = &tile_buf[ly * TILE_W..(ly + 1) * TILE_W];
                for i in 0..TILE_W {
                    dst_chunks[i] = src[i].to_ne_bytes();
                }
            }
        } else {
            for ly in 0..ah {
                let fb_row = ((ay0 - band_y0) as usize + ly) * row_stride + x_byte_off;
                let dst_chunks = band_px[fb_row..fb_row + aw * 4].as_chunks_mut::<4>().0;
                let src = &tile_buf[ly * TILE_W..ly * TILE_W + aw];
                for (d, &s) in dst_chunks.iter_mut().zip(src.iter()) {
                    *d = s.to_ne_bytes();
                }
            }
        }
        tx += 1;
    }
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
        if a == 0 || y < self.ay0 || y >= self.ay1 {
            return;
        }
        let sx = x0.max(self.ax0);
        let ex = x1.min(self.ax1);
        if sx >= ex {
            return;
        }
        let lx0 = (sx - self.ax0) as usize;
        let lx1 = (ex - self.ax0) as usize;
        let opaque = self.opaque;
        let span = &mut self.row_mut(y)[lx0..lx1];
        if a == 255 {
            span.fill(pack_color(color));
        } else if opaque {
            let (rb, g, inv) = swar_premul(color, a as u32);
            for px in span {
                *px = blend_opaque_swar(*px, rb, g, inv);
            }
        } else {
            let (rb, g, inv) = swar_premul(color, a as u32);
            for px in span {
                if px.to_ne_bytes()[3] == 255 {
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
        let sx = x0.max(self.ax0);
        let ex = x1.min(self.ax1);
        if sx >= ex || color[3] == 0 {
            return;
        }
        if !clip.has_rounded() {
            self.fill_span(y, sx, ex, color);
            return;
        }
        let py = y as f32 + 0.5;
        let (lo, hi) = clip.full_x_range(py);
        let mid0 = sx.max(lo);
        let mid1 = ex.min(hi);
        if mid0 < mid1 {
            self.fill_span(y, mid0, mid1, color);
        }
        for x in (sx..mid0.min(ex)).chain(mid1.max(sx)..ex) {
            let cov = clip.coverage(x, py);
            if cov > 0.0 {
                let a = (color[3] as f32 * cov + 0.5) as u8;
                self.blend_px(x, y, color, a);
            }
        }
    }
}

fn draw_prim_in_tile(tile: &mut TileCanvas<'_>, prim: &Prim, clip: &ClipState) {
    let xs = prim.bounds.0.max(tile.ax0);
    let xe = prim.bounds.1.min(tile.ax1);
    let ys = prim.bounds.2.max(tile.ay0);
    let ye = prim.bounds.3.min(tile.ay1);
    if xs >= xe || ys >= ye {
        return;
    }

    match &prim.kind {
        PrimKind::FillRect { color, geom, inner } => {
            if geom.r <= 0.0 {
                for y in ys..ye {
                    tile.fill_span_clipped(clip, y, xs, xe, *color);
                }
                return;
            }
            let (il, ir, _, _) = *inner;
            let base_a = color[3] as f32;
            for y in ys..ye {
                if geom.flat_y(y, *inner) {
                    tile.fill_span_clipped(clip, y, xs, xe, *color);
                    continue;
                }
                let (ml, mr, py) = (xs.max(il), xe.min(ir), y as f32 + 0.5);
                if ml < mr {
                    tile.fill_span_clipped(clip, y, ml, mr, *color);
                }
                for x in (xs..ml.min(xe)).chain(mr.max(xs)..xe) {
                    let cov = geom.corner_coverage(x as f32 + 0.5, py);
                    if cov > 0.0 {
                        let a = if cov >= 1.0 { color[3] } else { (base_a * cov + 0.5) as u8 };
                        tile.blend_clipped(clip, x, y, *color, a);
                    }
                }
            }
        }
        PrimKind::FillGradientRect { start, end, dx, dy, inv_span, geom, inner } => {
            let step_x = dx * inv_span;
            let (il, ir) = (inner.0, inner.1);
            let opaque = start[3] == 255 && end[3] == 255;
            let (dr, dg, db) =
                (end[0] as f32 - start[0] as f32, end[1] as f32 - start[1] as f32, end[2] as f32 - start[2] as f32);
            for y in ys..ye {
                let py = y as f32 + 0.5;
                let flat_y = geom.flat_y(y, *inner);
                let mut t = ((xs as f32 + 0.5 - geom.cx) * dx + (py - geom.cy) * dy) * inv_span + 0.5;
                if flat_y && opaque && !clip.has_rounded() {
                    let lx0 = (xs - tile.ax0) as usize;
                    let lx1 = (xe - tile.ax0) as usize;
                    let span = &mut tile.row_mut(y)[lx0..lx1];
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
                            *px = pack_color([(r >> 16) as u8, (g_ch >> 16) as u8, (b >> 16) as u8, 255]);
                            r += sr;
                            g_ch += sg;
                            b += sb;
                        }
                    } else {
                        for px in span {
                            let u = t.clamp(0.0, 1.0);
                            *px = pack_color([
                                (start[0] as f32 + dr * u + 0.5) as u8,
                                (start[1] as f32 + dg * u + 0.5) as u8,
                                (start[2] as f32 + db * u + 0.5) as u8,
                                255,
                            ]);
                            t += step_x;
                        }
                    }
                    continue;
                }
                for x in xs..xe {
                    let cov =
                        if flat_y || (x >= il && x < ir) { 1.0 } else { geom.corner_coverage(x as f32 + 0.5, py) };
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
                        tile.blend_clipped(clip, x, y, col, a);
                    }
                    t += step_x;
                }
            }
        }
        PrimKind::StrokeRect { color, width, geom, inner, edge_x, flat_y } => {
            let (half_w, base_a) = (*width * 0.5, color[3] as f32);
            let (ex0, ex1) = *edge_x;
            let (sy0, sy1) = *flat_y;
            let (il, ir) = (inner.0, inner.1);
            for y in ys..ye {
                let py = y as f32 + 0.5;
                if y >= sy0 && y < sy1 {
                    let left_end = ex0.min(xe);
                    let right_start = ex1.max(left_end).max(xs);
                    for x in (xs..left_end).chain(right_start..xe) {
                        let d = ((x as f32 + 0.5 - geom.cx).abs() - geom.hx + half_w).abs() - half_w;
                        let a = (base_a * (0.5 - d).clamp(0.0, 1.0) + 0.5) as u8;
                        if a > 0 {
                            tile.blend_clipped(clip, x, y, *color, a);
                        }
                    }
                    continue;
                }
                let (ml, mr) = (xs.max(il), xe.min(ir));
                if ml < mr {
                    let row_d = ((py - geom.cy).abs() - geom.hy + half_w).abs() - half_w;
                    let a = (base_a * (0.5 - row_d).clamp(0.0, 1.0) + 0.5) as u8;
                    if a > 0 {
                        tile.fill_span_clipped(clip, y, ml, mr, [color[0], color[1], color[2], a]);
                    }
                }
                for x in (xs..ml.min(xe)).chain(mr.max(xs)..xe) {
                    let ring_d = (geom.sdf(x as f32 + 0.5, py) + half_w).abs() - half_w;
                    let a = (base_a * (0.5 - ring_d).clamp(0.0, 1.0) + 0.5) as u8;
                    if a > 0 {
                        tile.blend_clipped(clip, x, y, *color, a);
                    }
                }
            }
        }
        PrimKind::BoxShadow { blur, color, geom, inner, occluder, precomputed } => {
            if let Some(mask) = precomputed {
                let (mw, mh) = (mask.width as i32, mask.height as i32);
                let (rounded, opaque) = (clip.has_rounded(), tile.opaque);
                for y in ys..ye {
                    let my = y - mask.origin_y;
                    if my < 0 || my >= mh {
                        continue;
                    }
                    let occ = occluder.filter(|&(_, _, oy0, oy1)| y >= oy0 && y < oy1);
                    let mrow = (my as usize) * (mw as usize);
                    for x in xs..xe {
                        if let Some((ox0, ox1, _, _)) = occ {
                            if x >= ox0 && x < ox1 {
                                continue;
                            }
                        }
                        let mx = x - mask.origin_x;
                        if mx < 0 || mx >= mw {
                            continue;
                        }
                        let a = mask.alpha[mrow + mx as usize];
                        if a == 0 {
                            continue;
                        }
                        if rounded {
                            tile.blend_clipped(clip, x, y, *color, a);
                        } else {
                            let idx = (y - tile.ay0) as usize * TILE_W + (x - tile.ax0) as usize;
                            tile.buf[idx] = blend_u32_any(tile.buf[idx], *color, a, opaque);
                        }
                    }
                }
                return;
            }
            let spread = *blur;
            let (base_a, inv_blur) = (color[3] as f32, 1.0 / spread);
            let (fl, fr) = (inner.0, inner.1);
            let alpha_for = |d: f32| -> u8 {
                if d >= spread {
                    return 0;
                }
                let t = (1.0 - d.max(0.0) * inv_blur).clamp(0.0, 1.0);
                (base_a * (t * t * (3.0 - 2.0 * t)) + 0.5) as u8
            };
            for y in ys..ye {
                let (py, ml, mr) = (y as f32 + 0.5, fl.clamp(xs, xe), fr.clamp(xs, xe));
                let flat_y = geom.flat_y(y, *inner);
                let occ = occluder.filter(|&(_, _, oy0, oy1)| y >= oy0 && y < oy1);
                if ml < mr {
                    let row_d = if flat_y { 0.0 } else { ((py - geom.cy).abs() - geom.hy).max(0.0) };
                    let a = alpha_for(row_d);
                    if a > 0 {
                        let col = [color[0], color[1], color[2], a];
                        if let Some((ox0, ox1, _, _)) = occ {
                            if ml < ox0 {
                                tile.fill_span_clipped(clip, y, ml, mr.min(ox0), col);
                            }
                            if mr > ox1 {
                                tile.fill_span_clipped(clip, y, ml.max(ox1), mr, col);
                            }
                        } else {
                            tile.fill_span_clipped(clip, y, ml, mr, col);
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
                        ((x as f32 + 0.5 - geom.cx).abs() - geom.hx).max(0.0)
                    } else {
                        geom.sdf(x as f32 + 0.5, py)
                    };
                    let a = alpha_for(d);
                    if a > 0 {
                        tile.blend_clipped(clip, x, y, *color, a);
                    }
                }
            }
        }
        PrimKind::Image { geom, inner, draw_x, draw_y, inv_dw, inv_dh, opacity, img } => {
            let (src_w, src_h) = (img.width as usize, img.height as usize);
            let (iw, ih) = (src_w as f32, src_h as f32);
            let (il, ir) = (inner.0, inner.1);
            let bgra = tile.format == PixelFormat::Bgra;
            let rounded_clip = clip.has_rounded();
            let full_op = *opacity >= 0.999;
            let opaque_dst = tile.opaque;
            let src_u32 = img.pixels.as_chunks::<4>().0;
            let fast_1to1 = geom.r <= 0.0
                && !rounded_clip
                && full_op
                && (*inv_dw - 1.0).abs() < 1e-4
                && (*inv_dh - 1.0).abs() < 1e-4;

            for y in ys..ye {
                let py = y as f32 + 0.5;
                let fy = (py - draw_y) * inv_dh;
                if fy < 0.0 || fy >= ih {
                    continue;
                }
                let sy = (fy as usize).min(src_h - 1);
                let src_row = sy * src_w;
                let lx0 = (xs - tile.ax0) as usize;
                let row = tile.row_mut(y);

                if fast_1to1 {
                    let fx0 = (xs as f32 + 0.5 - draw_x).floor() as i32;
                    for (i, x) in (xs..xe).enumerate() {
                        let sx = fx0 + (x - xs);
                        if sx < 0 || sx as usize >= src_w {
                            continue;
                        }
                        let raw = u32::from_ne_bytes(src_u32[src_row + sx as usize]);
                        let a = raw.to_ne_bytes()[3];
                        if a == 0 {
                            continue;
                        }
                        let enc = if bgra { swap_rb_u32(raw) } else { raw };
                        if a == 255 {
                            row[lx0 + i] = enc;
                        } else {
                            row[lx0 + i] = blend_u32_any(row[lx0 + i], enc.to_ne_bytes(), a, opaque_dst);
                        }
                    }
                    continue;
                }

                let flat_y = geom.flat_y(y, *inner);
                let mut fx = (xs as f32 + 0.5 - draw_x) * inv_dw;
                for x in xs..xe {
                    if fx >= 0.0 && fx < iw {
                        let cov =
                            if flat_y || (x >= il && x < ir) { 1.0 } else { geom.corner_coverage(x as f32 + 0.5, py) };
                        if cov > 0.0 {
                            let clip_cov = if rounded_clip { clip.coverage(x, py) } else { 1.0 };
                            if clip_cov > 0.0 {
                                let sx = (fx as usize).min(src_w - 1);
                                let raw = u32::from_ne_bytes(src_u32[src_row + sx]);
                                let enc = if bgra { swap_rb_u32(raw) } else { raw };
                                let col = enc.to_ne_bytes();
                                if col[3] > 0 {
                                    let alpha = if cov >= 0.999 && clip_cov >= 0.999 && full_op {
                                        col[3]
                                    } else {
                                        (col[3] as f32 * cov * clip_cov * opacity + 0.5) as u8
                                    };
                                    if alpha > 0 {
                                        let slot = lx0 + (x - xs) as usize;
                                        row[slot] = blend_u32_any(row[slot], col, alpha, opaque_dst);
                                    }
                                }
                            }
                        }
                    }
                    fx += inv_dw;
                }
            }
        }
        PrimKind::Text { ox, oy, color, shaped, range } => {
            let color_a = color[3] as u32;
            let rounded = clip.has_rounded();
            let opaque_dst = tile.opaque;
            let packed_full = pack_color([color[0], color[1], color[2], 255]);
            let src_rb_unit = color[0] as u32 | ((color[2] as u32) << 16);
            let src_g_unit = color[1] as u32;

            for g in &shaped.glyphs[range.0 as usize..range.1 as usize] {
                let bx = (ox + g.x).round() as i32;
                let by = (oy + g.y).round() as i32;
                let gw = g.width as i32;
                let gh = g.height as i32;
                if bx + gw <= xs || bx >= xe || by + gh <= ys || by >= ye {
                    continue;
                }
                let r0 = (ys - by).max(0) as usize;
                let r1 = (ye - by).min(gh).max(0) as usize;
                let c0 = (xs - bx).max(0) as usize;
                let c1 = (xe - bx).min(gw).max(0) as usize;
                let g_stride = g.width as usize;

                for row_i in r0..r1 {
                    let dy = by + row_i as i32;
                    let mask_span = &g.pixels[row_i * g_stride + c0..row_i * g_stride + c1];
                    let lx0 = (bx + c0 as i32 - tile.ax0) as usize;
                    let dst_span = &mut tile.row_mut(dy)[lx0..lx0 + (c1 - c0)];

                    if rounded {
                        let py = dy as f32 + 0.5;
                        for (i, (dpx, &mask)) in dst_span.iter_mut().zip(mask_span.iter()).enumerate() {
                            if mask == 0 {
                                continue;
                            }
                            let x = bx + c0 as i32 + i as i32;
                            let cov = clip.coverage(x, py);
                            if cov <= 0.0 {
                                continue;
                            }
                            let base = if color_a == 255 { mask as f32 } else { mask as f32 * color_a as f32 / 255.0 };
                            *dpx = blend_u32_any(*dpx, *color, (base * cov + 0.5) as u8, opaque_dst);
                        }
                        continue;
                    }

                    if opaque_dst {
                        for (dpx, &mask) in dst_span.iter_mut().zip(mask_span.iter()) {
                            if mask == 0 {
                                continue;
                            }
                            let a = if color_a == 255 { mask as u32 } else { div255(mask as u32 * color_a) as u32 };
                            if a == 255 {
                                *dpx = packed_full;
                            } else if a > 0 {
                                *dpx = blend_opaque_swar(*dpx, src_rb_unit * a, src_g_unit * a, 255 - a);
                            }
                        }
                    } else {
                        for (dpx, &mask) in dst_span.iter_mut().zip(mask_span.iter()) {
                            if mask == 0 {
                                continue;
                            }
                            let a = if color_a == 255 { mask } else { div255(mask as u32 * color_a) };
                            *dpx = blend_u32_any(*dpx, *color, a, false);
                        }
                    }
                }
            }
        }
    }
}
