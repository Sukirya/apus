use std::collections::HashMap;
use std::sync::Arc;

use apus_gpu::effects::{BoxShadowEffect, ImageEffect, ImageScaleEffect};
use apus_gpu::{
    Color, ComputeBackend, DrawCmd, FontFamily, FontWeight, ObjectFit, Rect, ShadowParams, TextAlign, TextRun,
};
use apus_text::{
    FontFamily as ShapingFamily, FontStyle as ShapingStyle, FontWeight as ShapingWeight, ShapedText,
    TextAlign as ShapingAlign,
};

use crate::geom::{clip_step, inflate_rect, pack_color, scale_rect, BoxGeom, ClipStack, ClipState};
use crate::media::{self, DecodedImage};
use crate::PixelFormat;

pub const TILE_W: usize = 64;
pub const TILE_H: usize = 16;
pub const TILE_PIXELS: usize = TILE_W * TILE_H;
const BLOCK_CAP: usize = 15;
const NONE_BLOCK: u32 = u32::MAX;
const MAX_SHADOW_CACHE_BYTES: usize = 2 * 1024 * 1024;
const GLYPH_CHUNK: usize = 16;
const L1_TEXT_CACHE_CAP: usize = 256;
const L1_IMAGE_CACHE_CAP: usize = 64;

#[derive(Clone, Copy)]
pub struct TileHead {
    pub head: u32,
    pub tail: u32,
    pub tail_len: u16,
    pub count: u16,
    pub base_color: u32,
    pub has_base: bool,
    pub opaque_base: bool,
}

impl TileHead {
    const EMPTY: Self = Self {
        head: NONE_BLOCK,
        tail: NONE_BLOCK,
        tail_len: 0,
        count: 0,
        base_color: 0,
        has_base: false,
        opaque_base: false,
    };

    #[inline(always)]
    fn reset_with_base(&mut self, color: u32, opaque: bool) {
        self.head = NONE_BLOCK;
        self.tail = NONE_BLOCK;
        self.tail_len = 0;
        self.count = 0;
        self.base_color = color;
        self.has_base = true;
        self.opaque_base = opaque;
    }
}

#[derive(Clone, Copy)]
pub struct TileBlock {
    pub next: u32,
    pub cmds: [u32; BLOCK_CAP],
}

impl TileBlock {
    const EMPTY: Self = Self { next: NONE_BLOCK, cmds: [0; BLOCK_CAP] };
}

#[derive(Clone, Copy)]
pub struct GlyphChunkBounds {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
    pub start: u32,
    pub end: u32,
}

#[derive(Clone)]
struct CachedTextRun {
    text: Arc<str>,
    shaped: Arc<ShapedText>,
    chunks: Arc<[GlyphChunkBounds]>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct TextL1Key {
    ptr: usize,
    font_size_bits: u32,
    max_width_bits: Option<u32>,
    align: u8,
    scale_bits: u32,
    style_bits: u8,
}

#[derive(Clone)]
struct CachedImgRef {
    src: Arc<str>,
    img: Option<Arc<DecodedImage>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct ImgL1Key {
    ptr: usize,
    target_w: u32,
    target_h: u32,
}

pub enum PrimKind {
    FillRect {
        color: Color,
        geom: BoxGeom,
        inner: (i32, i32, i32, i32),
    },
    FillGradientRect {
        start: Color,
        end: Color,
        dx: f32,
        dy: f32,
        inv_span: f32,
        geom: BoxGeom,
        inner: (i32, i32, i32, i32),
    },
    StrokeRect {
        color: Color,
        width: f32,
        geom: BoxGeom,
        inner: (i32, i32, i32, i32),
        edge_x: (i32, i32),
        flat_y: (i32, i32),
    },
    BoxShadow {
        blur: f32,
        color: Color,
        geom: BoxGeom,
        inner: (i32, i32, i32, i32),
        occluder: Option<(i32, i32, i32, i32)>,
        precomputed: Option<Arc<ShadowMask>>,
    },
    Image {
        geom: BoxGeom,
        inner: (i32, i32, i32, i32),
        draw_x: f32,
        draw_y: f32,
        inv_dw: f32,
        inv_dh: f32,
        opacity: f32,
        img: Arc<DecodedImage>,
    },
    Text {
        ox: f32,
        oy: f32,
        color: Color,
        shaped: Arc<ShapedText>,
        range: (u32, u32),
    },
}

pub struct Prim {
    pub bounds: (i32, i32, i32, i32),
    pub clip_idx: u16,
    pub kind: PrimKind,
}

pub struct ShadowMask {
    pub origin_x: i32,
    pub origin_y: i32,
    pub width: u32,
    pub height: u32,
    pub alpha: Arc<[u8]>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct ShadowCacheKey {
    w: u32,
    h: u32,
    r_q: u32,
    blur_q: u32,
    alpha: u8,
}

type ResolvedText = (Arc<ShapedText>, Arc<[GlyphChunkBounds]>);

#[derive(Default)]
pub struct TileScratch {
    pub tiles: Vec<TileHead>,
    pub blocks: Vec<TileBlock>,
    pub prims: Vec<Prim>,
    pub clips: Vec<ClipState>,
    resolved_text: Vec<Option<ResolvedText>>,
    text_l1: HashMap<TextL1Key, CachedTextRun>,
    img_l1: HashMap<ImgL1Key, CachedImgRef>,
    pub tiles_x: usize,
    pub tiles_y: usize,
    pub dirty: (i32, i32, i32, i32),
    pub active_tx: (usize, usize),
    pub active_ty: (usize, usize),
    pub active_tiles: usize,
    pub gpu_dispatches: u64,
    shadow_cache: HashMap<ShadowCacheKey, Arc<[u8]>>,
    shadow_cache_bytes: usize,
}

fn compute_glyph_chunks(shaped: &ShapedText) -> Arc<[GlyphChunkBounds]> {
    let total = shaped.glyphs.len();
    let mut out = Vec::with_capacity(total.div_ceil(GLYPH_CHUNK));
    let mut start = 0usize;
    while start < total {
        let end = (start + GLYPH_CHUNK).min(total);
        let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        for g in &shaped.glyphs[start..end] {
            let gx = g.x.floor() as i32;
            let gy = g.y.floor() as i32;
            x0 = x0.min(gx - 1);
            y0 = y0.min(gy - 1);
            x1 = x1.max(gx + g.width as i32 + 2);
            y1 = y1.max(gy + g.height as i32 + 2);
        }
        out.push(GlyphChunkBounds { x0, y0, x1, y1, start: start as u32, end: end as u32 });
        start = end;
    }
    Arc::from(out)
}

#[inline]
fn text_l1_key(run: &TextRun, scale: f32) -> TextL1Key {
    TextL1Key {
        ptr: Arc::as_ptr(&run.text).cast::<u8>() as usize,
        font_size_bits: run.font_size.to_bits(),
        max_width_bits: run.max_width.map(|w| w.max(1.0).round().to_bits()),
        align: match run.align {
            TextAlign::Start => 0,
            TextAlign::Center => 1,
            TextAlign::End => 2,
        },
        scale_bits: scale.to_bits(),
        style_bits: (u8::from(matches!(run.font_family, FontFamily::Monospace)) << 1)
            | u8::from(matches!(run.font_weight, FontWeight::Bold)),
    }
}

impl TileScratch {
    #[inline(always)]
    fn push_to_tile(&mut self, tile_idx: usize, prim_idx: u32) {
        let tile = &mut self.tiles[tile_idx];
        if tile.tail == NONE_BLOCK || tile.tail_len as usize == BLOCK_CAP {
            let new_idx = self.blocks.len() as u32;
            let mut block = TileBlock::EMPTY;
            block.cmds[0] = prim_idx;
            self.blocks.push(block);
            if tile.tail == NONE_BLOCK {
                tile.head = new_idx;
            } else {
                self.blocks[tile.tail as usize].next = new_idx;
            }
            tile.tail = new_idx;
            tile.tail_len = 1;
        } else {
            let slot = tile.tail_len as usize;
            self.blocks[tile.tail as usize].cmds[slot] = prim_idx;
            tile.tail_len += 1;
        }
        tile.count = tile.count.saturating_add(1);
    }

    #[inline(always)]
    pub fn tile_active_rect(&self, tx: usize, ty: usize, fb_w: u32, fb_h: u32) -> (i32, i32, i32, i32) {
        let (dx0, dy0, dx1, dy1) = self.dirty;
        let ax0 = ((tx * TILE_W) as i32).max(dx0);
        let ax1 = (((tx + 1) * TILE_W) as i32).min(fb_w as i32).min(dx1);
        let ay0 = ((ty * TILE_H) as i32).max(dy0);
        let ay1 = (((ty + 1) * TILE_H) as i32).min(fb_h as i32).min(dy1);
        (ax0, ay0, ax1, ay1)
    }

    fn bin_bounds(&mut self, prim_idx: u32, bounds: (i32, i32, i32, i32)) {
        let (xs, xe, ys, ye) = bounds;
        let tx0 = (xs as usize / TILE_W).max(self.active_tx.0);
        let tx1 = (((xe - 1) as usize / TILE_W) + 1).min(self.active_tx.1);
        let ty0 = (ys as usize / TILE_H).max(self.active_ty.0);
        let ty1 = (((ye - 1) as usize / TILE_H) + 1).min(self.active_ty.1);
        let stride = self.tiles_x;
        for ty in ty0..ty1 {
            let row = ty * stride;
            for tx in tx0..tx1 {
                self.push_to_tile(row + tx, prim_idx);
            }
        }
    }

    fn load_image_cached(&mut self, src: &Arc<str>, target_w: u32, target_h: u32) -> Option<Arc<DecodedImage>> {
        let key = ImgL1Key { ptr: Arc::as_ptr(src).cast::<u8>() as usize, target_w, target_h };
        if let Some(hit) = self.img_l1.get(&key) {
            if Arc::ptr_eq(&hit.src, src) {
                return hit.img.clone();
            }
        }
        let loaded = media::load_image(src, target_w, target_h);
        if self.img_l1.len() >= L1_IMAGE_CACHE_CAP {
            self.img_l1.clear();
        }
        self.img_l1.insert(key, CachedImgRef { src: Arc::clone(src), img: loaded.clone() });
        loaded
    }

    fn get_or_compute_shadow_mask(
        &mut self,
        gpu: &mut dyn ComputeBackend,
        sr: Rect,
        radius: f32,
        blur: f32,
        color: Color,
    ) -> Option<Arc<ShadowMask>> {
        let spread = blur.max(1.0);
        let expanded = inflate_rect(sr, spread);
        let ox = expanded.x.floor() as i32;
        let oy = expanded.y.floor() as i32;
        let w = (expanded.right().ceil() as i32 - ox).max(1) as u32;
        let h = (expanded.bottom().ceil() as i32 - oy).max(1) as u32;
        let local_rect = Rect { x: sr.x - ox as f32, y: sr.y - oy as f32, w: sr.w, h: sr.h };
        let effect =
            BoxShadowEffect(ShadowParams { width: w, height: h, rect: local_rect, radius, blur: spread, color });
        if effect.workload_score() < effect.gpu_threshold() {
            return None;
        }
        let key = ShadowCacheKey {
            w,
            h,
            r_q: (radius * 4.0).round() as u32,
            blur_q: (spread * 4.0).round() as u32,
            alpha: color[3],
        };
        if let Some(alpha) = self.shadow_cache.get(&key) {
            return Some(Arc::new(ShadowMask {
                origin_x: ox,
                origin_y: oy,
                width: w,
                height: h,
                alpha: Arc::clone(alpha),
            }));
        }
        let mut rgba = vec![0u8; (w as usize) * (h as usize) * 4];
        if !effect.apply_gpu(gpu, &[], &mut rgba) {
            return None;
        }
        self.gpu_dispatches += 1;
        let alpha: Arc<[u8]> = Arc::from(rgba.as_chunks::<4>().0.iter().map(|px| px[3]).collect::<Vec<u8>>());
        if self.shadow_cache_bytes + alpha.len() > MAX_SHADOW_CACHE_BYTES {
            self.shadow_cache.clear();
            self.shadow_cache_bytes = 0;
        }
        self.shadow_cache_bytes += alpha.len();
        self.shadow_cache.insert(key, Arc::clone(&alpha));
        Some(Arc::new(ShadowMask { origin_x: ox, origin_y: oy, width: w, height: h, alpha }))
    }
}

pub fn to_shaping_align(align: TextAlign) -> ShapingAlign {
    match align {
        TextAlign::Start => ShapingAlign::Start,
        TextAlign::Center => ShapingAlign::Center,
        TextAlign::End => ShapingAlign::End,
    }
}

pub fn to_shaping_style(run: &TextRun) -> ShapingStyle {
    ShapingStyle {
        family: match run.font_family {
            FontFamily::SansSerif => ShapingFamily::SansSerif,
            FontFamily::Monospace => ShapingFamily::Monospace,
        },
        weight: match run.font_weight {
            FontWeight::Normal => ShapingWeight::Normal,
            FontWeight::Bold => ShapingWeight::Bold,
        },
    }
}

#[inline(always)]
fn encode_color(format: PixelFormat, c: Color) -> Color {
    match format {
        PixelFormat::Rgba => c,
        PixelFormat::Bgra => [c[2], c[1], c[0], c[3]],
    }
}

#[allow(clippy::too_many_arguments)]
pub fn prepare_and_bin(
    scratch: &mut TileScratch,
    gpu: Option<&mut (dyn ComputeBackend + '_)>,
    fb_w: u32,
    fb_h: u32,
    scale: f32,
    format: PixelFormat,
    commands: &[DrawCmd],
    dirty_clip: Option<Rect>,
) -> bool {
    let tiles_x = (fb_w as usize).div_ceil(TILE_W);
    let tiles_y = (fb_h as usize).div_ceil(TILE_H);
    let dirty_phys = dirty_clip.map(|r| scale_rect(r, scale));
    let (dx0, dy0, dx1, dy1) = match dirty_phys {
        Some(d) => (
            (d.x.floor() as i32).max(0),
            (d.y.floor() as i32).max(0),
            (d.right().ceil() as i32).min(fb_w as i32),
            (d.bottom().ceil() as i32).min(fb_h as i32),
        ),
        None => (0, 0, fb_w as i32, fb_h as i32),
    };

    scratch.tiles_x = tiles_x;
    scratch.tiles_y = tiles_y;
    scratch.dirty = (dx0, dy0, dx1, dy1);
    scratch.blocks.clear();
    scratch.prims.clear();
    scratch.clips.clear();
    scratch.resolved_text.clear();
    scratch.active_tiles = 0;

    if dx0 >= dx1 || dy0 >= dy1 || tiles_x == 0 || tiles_y == 0 {
        scratch.active_tx = (0, 0);
        scratch.active_ty = (0, 0);
        return false;
    }

    let total_tiles = tiles_x * tiles_y;
    scratch.tiles.clear();
    scratch.tiles.resize(total_tiles, TileHead::EMPTY);

    let atx0 = dx0 as usize / TILE_W;
    let atx1 = (((dx1 - 1) as usize / TILE_W) + 1).min(tiles_x);
    let aty0 = dy0 as usize / TILE_H;
    let aty1 = (((dy1 - 1) as usize / TILE_H) + 1).min(tiles_y);
    scratch.active_tx = (atx0, atx1);
    scratch.active_ty = (aty0, aty1);
    scratch.active_tiles = (atx1 - atx0) * (aty1 - aty0);

    let mut any_text_miss = false;
    scratch.resolved_text.resize(commands.len(), None);
    for (idx, cmd) in commands.iter().enumerate() {
        if let DrawCmd::Text(run) = cmd {
            if run.color[3] > 0 && !run.text.is_empty() {
                let key = text_l1_key(run, scale);
                if let Some(hit) = scratch.text_l1.get(&key) {
                    if Arc::ptr_eq(&hit.text, &run.text) {
                        scratch.resolved_text[idx] = Some((Arc::clone(&hit.shaped), Arc::clone(&hit.chunks)));
                        continue;
                    }
                }
                any_text_miss = true;
            }
        }
    }
    if any_text_miss {
        apus_text::with_shape_batch(|batch| {
            for (idx, cmd) in commands.iter().enumerate() {
                if scratch.resolved_text[idx].is_some() {
                    continue;
                }
                if let DrawCmd::Text(run) = cmd {
                    if run.color[3] > 0 && !run.text.is_empty() {
                        let shaped = batch.shape_styled(
                            &run.text,
                            run.font_size,
                            run.max_width,
                            to_shaping_align(run.align),
                            scale,
                            to_shaping_style(run),
                        );
                        let chunks = compute_glyph_chunks(&shaped);
                        if scratch.text_l1.len() >= L1_TEXT_CACHE_CAP {
                            scratch.text_l1.clear();
                        }
                        let key = text_l1_key(run, scale);
                        scratch.text_l1.insert(
                            key,
                            CachedTextRun {
                                text: Arc::clone(&run.text),
                                shaped: Arc::clone(&shaped),
                                chunks: Arc::clone(&chunks),
                            },
                        );
                        scratch.resolved_text[idx] = Some((shaped, chunks));
                    }
                }
            }
        });
    }

    let mut surface_opaque = false;
    let mut clip_stack = ClipStack::default();
    let mut cur_clip = ClipState::from_stack(&clip_stack, dirty_phys);
    scratch.clips.push(cur_clip);
    let mut cur_clip_idx = 0u16;
    let mut gpu = gpu;

    for (idx, cmd) in commands.iter().enumerate() {
        if clip_step(&mut clip_stack, cmd, scale) {
            cur_clip = ClipState::from_stack(&clip_stack, dirty_phys);
            if scratch.clips.last() != Some(&cur_clip) {
                cur_clip_idx = scratch.clips.len().min(u16::MAX as usize) as u16;
                if (cur_clip_idx as usize) == scratch.clips.len() {
                    scratch.clips.push(cur_clip);
                }
            }
            continue;
        }
        match cmd {
            DrawCmd::Clear(color) => {
                let enc = encode_color(format, *color);
                let packed = pack_color(enc);
                surface_opaque = color[3] == 255;
                for ty in aty0..aty1 {
                    let row = ty * tiles_x;
                    for tx in atx0..atx1 {
                        scratch.tiles[row + tx].reset_with_base(packed, surface_opaque);
                    }
                }
            }
            DrawCmd::PushClip(_) | DrawCmd::PushClipRounded { .. } | DrawCmd::PopClip => {}
            DrawCmd::FillRect { rect, color, radius } => {
                if rect.w <= 0.0 || rect.h <= 0.0 || color[3] == 0 {
                    continue;
                }
                let srect = scale_rect(*rect, scale);
                let Some(bounds) = cur_clip.clip_bounds(fb_w, fb_h, srect) else { continue };
                let enc = encode_color(format, *color);
                let packed = pack_color(enc);
                let geom = BoxGeom::new(srect, *radius * scale);
                let inner = geom.inner_bounds(srect);
                let prim_idx = scratch.prims.len() as u32;
                scratch.prims.push(Prim {
                    bounds,
                    clip_idx: cur_clip_idx,
                    kind: PrimKind::FillRect { color: enc, geom, inner },
                });

                let (xs, xe, ys, ye) = bounds;
                let tx0 = (xs as usize / TILE_W).max(atx0);
                let tx1 = (((xe - 1) as usize / TILE_W) + 1).min(atx1);
                let ty0 = (ys as usize / TILE_H).max(aty0);
                let ty1 = (((ye - 1) as usize / TILE_H) + 1).min(aty1);
                let can_occlude = color[3] == 255 && !cur_clip.has_rounded();

                for ty in ty0..ty1 {
                    let row = ty * tiles_x;
                    for tx in tx0..tx1 {
                        if can_occlude {
                            let (ax0, ay0, ax1, ay1) = scratch.tile_active_rect(tx, ty, fb_w, fb_h);
                            let covered = if geom.r <= 0.0 {
                                ax0 >= xs && ax1 <= xe && ay0 >= ys && ay1 <= ye
                            } else {
                                (ax0 >= inner.0.max(xs) && ax1 <= inner.1.min(xe) && ay0 >= ys && ay1 <= ye)
                                    || (ay0 >= inner.2.max(ys) && ay1 <= inner.3.min(ye) && ax0 >= xs && ax1 <= xe)
                            };
                            if covered {
                                scratch.tiles[row + tx].reset_with_base(packed, true);
                                continue;
                            }
                        }
                        scratch.push_to_tile(row + tx, prim_idx);
                    }
                }
            }
            DrawCmd::FillGradientRect { rect, start_color, end_color, angle_deg, radius } => {
                if rect.w <= 0.0 || rect.h <= 0.0 || (start_color[3] == 0 && end_color[3] == 0) {
                    continue;
                }
                let srect = scale_rect(*rect, scale);
                let Some(bounds) = cur_clip.clip_bounds(fb_w, fb_h, srect) else { continue };
                let geom = BoxGeom::new(srect, *radius * scale);
                let inner = geom.inner_bounds(srect);
                let rad = (*angle_deg - 90.0).to_radians();
                let (dx, dy) = (rad.cos(), rad.sin());
                let inv_span = 1.0 / (dx.abs() * srect.w + dy.abs() * srect.h).max(1.0);
                let prim_idx = scratch.prims.len() as u32;
                scratch.prims.push(Prim {
                    bounds,
                    clip_idx: cur_clip_idx,
                    kind: PrimKind::FillGradientRect {
                        start: encode_color(format, *start_color),
                        end: encode_color(format, *end_color),
                        dx,
                        dy,
                        inv_span,
                        geom,
                        inner,
                    },
                });
                scratch.bin_bounds(prim_idx, bounds);
            }
            DrawCmd::StrokeRect { rect, color, width, radius } => {
                if rect.w <= 0.0 || rect.h <= 0.0 || *width <= 0.0 || color[3] == 0 {
                    continue;
                }
                let srect = scale_rect(*rect, scale);
                let Some(bounds) = cur_clip.clip_bounds(fb_w, fb_h, srect) else { continue };
                let sw = *width * scale;
                let geom = BoxGeom::new(srect, *radius * scale);
                let inner = geom.inner_bounds(srect);
                let edge_pad = sw + 1.0;
                let edge_x = ((srect.x + edge_pad).ceil() as i32, (srect.right() - edge_pad).floor() as i32);
                let y_pad = sw + geom.r + 1.0;
                let flat_y = ((srect.y + y_pad).ceil() as i32, (srect.bottom() - y_pad).floor() as i32);
                let skip_box =
                    ((srect.x + y_pad).ceil() as i32, (srect.right() - y_pad).floor() as i32, flat_y.0, flat_y.1);
                let prim_idx = scratch.prims.len() as u32;
                scratch.prims.push(Prim {
                    bounds,
                    clip_idx: cur_clip_idx,
                    kind: PrimKind::StrokeRect {
                        color: encode_color(format, *color),
                        width: sw,
                        geom,
                        inner,
                        edge_x,
                        flat_y,
                    },
                });
                let (xs, xe, ys, ye) = bounds;
                let tx0 = (xs as usize / TILE_W).max(atx0);
                let tx1 = (((xe - 1) as usize / TILE_W) + 1).min(atx1);
                let ty0 = (ys as usize / TILE_H).max(aty0);
                let ty1 = (((ye - 1) as usize / TILE_H) + 1).min(aty1);
                for ty in ty0..ty1 {
                    let row = ty * tiles_x;
                    for tx in tx0..tx1 {
                        let (ax0, ay0, ax1, ay1) = scratch.tile_active_rect(tx, ty, fb_w, fb_h);
                        let in_hole = (ax0 >= edge_x.0 && ax1 <= edge_x.1 && ay0 >= flat_y.0 && ay1 <= flat_y.1)
                            || (ax0 >= skip_box.0 && ax1 <= skip_box.1 && ay0 >= skip_box.2 && ay1 <= skip_box.3);
                        if in_hole {
                            continue;
                        }
                        scratch.push_to_tile(row + tx, prim_idx);
                    }
                }
            }
            DrawCmd::BoxShadow { rect, offset_x, offset_y, blur, color, radius } => {
                if rect.w <= 0.0 || rect.h <= 0.0 || color[3] == 0 {
                    continue;
                }
                let srect = scale_rect(*rect, scale);
                let srad = *radius * scale;
                let sblur = (*blur * scale).max(1.0);
                let sr =
                    Rect { x: srect.x + *offset_x * scale, y: srect.y + *offset_y * scale, w: srect.w, h: srect.h };
                let expanded = inflate_rect(sr, sblur);
                let Some(bounds) = cur_clip.clip_bounds(fb_w, fb_h, expanded) else { continue };
                let occluder = commands.get(idx + 1).and_then(|next| {
                    let (nr, opaque, nrad) = match next {
                        DrawCmd::FillRect { rect: nr, color: nc, radius: nrad } => (nr, nc[3] == 255, *nrad),
                        DrawCmd::FillGradientRect { rect: nr, start_color, end_color, radius: nrad, .. } => {
                            (nr, start_color[3] == 255 && end_color[3] == 255, *nrad)
                        }
                        _ => return None,
                    };
                    (*nr == *rect && (nrad - *radius).abs() < 0.01 && opaque)
                        .then(|| BoxGeom::new(srect, srad).inner_bounds(srect))
                });
                let precomputed = gpu
                    .as_deref_mut()
                    .and_then(|backend| scratch.get_or_compute_shadow_mask(backend, sr, srad, sblur, *color));
                let geom = BoxGeom::new(sr, srad);
                let inner = geom.inner_bounds(sr);
                let prim_idx = scratch.prims.len() as u32;
                scratch.prims.push(Prim {
                    bounds,
                    clip_idx: cur_clip_idx,
                    kind: PrimKind::BoxShadow {
                        blur: sblur,
                        color: encode_color(format, *color),
                        geom,
                        inner,
                        occluder,
                        precomputed,
                    },
                });
                let (xs, xe, ys, ye) = bounds;
                let tx0 = (xs as usize / TILE_W).max(atx0);
                let tx1 = (((xe - 1) as usize / TILE_W) + 1).min(atx1);
                let ty0 = (ys as usize / TILE_H).max(aty0);
                let ty1 = (((ye - 1) as usize / TILE_H) + 1).min(aty1);
                for ty in ty0..ty1 {
                    let row = ty * tiles_x;
                    for tx in tx0..tx1 {
                        if let Some((ox0, ox1, oy0, oy1)) = occluder {
                            let (ax0, ay0, ax1, ay1) = scratch.tile_active_rect(tx, ty, fb_w, fb_h);
                            if ax0 >= ox0 && ax1 <= ox1 && ay0 >= oy0 && ay1 <= oy1 {
                                continue;
                            }
                        }
                        scratch.push_to_tile(row + tx, prim_idx);
                    }
                }
            }
            DrawCmd::Image { rect, src, radius, object_fit, opacity } => {
                if rect.w <= 0.0 || rect.h <= 0.0 || *opacity <= 0.0 {
                    continue;
                }
                let srect = scale_rect(*rect, scale);
                let Some(bounds) = cur_clip.clip_bounds(fb_w, fb_h, srect) else { continue };
                let target_w = srect.w.ceil().max(1.0) as u32;
                let target_h = srect.h.ceil().max(1.0) as u32;
                let Some(mut img) = scratch.load_image_cached(src, target_w, target_h) else { continue };
                if img.width == 0 || img.height == 0 {
                    continue;
                }
                let (iw, ih) = (img.width as f32, img.height as f32);
                let fit_scale = match object_fit {
                    ObjectFit::Fill => None,
                    ObjectFit::Contain => Some((srect.w / iw).min(srect.h / ih)),
                    ObjectFit::Cover => Some((srect.w / iw).max(srect.h / ih)),
                };
                let (draw_x, draw_y, draw_w, draw_h) = match fit_scale {
                    None => (srect.x, srect.y, srect.w, srect.h),
                    Some(f) => {
                        let (dw, dh) = (iw * f, ih * f);
                        (srect.x + (srect.w - dw) * 0.5, srect.y + (srect.h - dh) * 0.5, dw, dh)
                    }
                };
                if draw_w <= 0.0 || draw_h <= 0.0 {
                    continue;
                }
                let (dw_u, dh_u) = (draw_w.round().max(1.0) as u32, draw_h.round().max(1.0) as u32);
                if (dw_u != img.width || dh_u != img.height) && gpu.is_some() {
                    let effect = ImageScaleEffect { src_w: img.width, src_h: img.height, dst_w: dw_u, dst_h: dh_u };
                    if effect.workload_score() >= effect.gpu_threshold() {
                        if let Some(backend) = gpu.as_deref_mut() {
                            let mut scaled = vec![0u8; (dw_u as usize) * (dh_u as usize) * 4];
                            if effect.apply_gpu(backend, &img.pixels, &mut scaled) {
                                scratch.gpu_dispatches += 1;
                                img = Arc::new(DecodedImage { width: dw_u, height: dh_u, pixels: Arc::from(scaled) });
                            }
                        }
                    }
                }
                let geom = BoxGeom::new(srect, *radius * scale);
                let inner = geom.inner_bounds(srect);
                let prim_idx = scratch.prims.len() as u32;
                scratch.prims.push(Prim {
                    bounds,
                    clip_idx: cur_clip_idx,
                    kind: PrimKind::Image {
                        geom,
                        inner,
                        draw_x,
                        draw_y,
                        inv_dw: img.width as f32 / draw_w,
                        inv_dh: img.height as f32 / draw_h,
                        opacity: opacity.clamp(0.0, 1.0),
                        img,
                    },
                });
                scratch.bin_bounds(prim_idx, bounds);
            }
            DrawCmd::Text(run) => {
                let Some((shaped, chunks)) = scratch.resolved_text.get_mut(idx).and_then(Option::take) else {
                    continue;
                };
                if chunks.is_empty() {
                    continue;
                }
                let full = Rect { x: 0.0, y: 0.0, w: fb_w as f32, h: fb_h as f32 };
                let Some(clip_box) = cur_clip.clip_bounds(fb_w, fb_h, full) else { continue };
                let (ox, oy) = (run.x * scale, run.y * scale);
                let (oxi, oyi) = (ox.round() as i32, oy.round() as i32);
                let enc = encode_color(format, run.color);
                for ch in chunks.iter() {
                    let xs = (oxi + ch.x0).max(clip_box.0);
                    let xe = (oxi + ch.x1).min(clip_box.1);
                    let ys = (oyi + ch.y0).max(clip_box.2);
                    let ye = (oyi + ch.y1).min(clip_box.3);
                    if xs < xe && ys < ye {
                        let prim_idx = scratch.prims.len() as u32;
                        scratch.prims.push(Prim {
                            bounds: (xs, xe, ys, ye),
                            clip_idx: cur_clip_idx,
                            kind: PrimKind::Text {
                                ox,
                                oy,
                                color: enc,
                                shaped: Arc::clone(&shaped),
                                range: (ch.start, ch.end),
                            },
                        });
                        scratch.bin_bounds(prim_idx, (xs, xe, ys, ye));
                    }
                }
            }
        }
    }

    surface_opaque
}
