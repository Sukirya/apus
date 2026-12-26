use std::sync::Arc;

use apus_gpu::effects::{BoxShadowEffect, ImageEffect, ImageScaleEffect};
use apus_gpu::{
    Color, ComputeBackend, DrawCmd, FontFamily, FontWeight, ObjectFit, Rect, ShadowParams, TextAlign, TextRun,
};
use apus_text::{
    FontFamily as ShapingFamily, FontStyle as ShapingStyle, FontWeight as ShapingWeight, ShapedText,
    TextAlign as ShapingAlign,
};

use crate::cache::LruCache;
use crate::geom::{clip_step, inflate_rect, pack_color, scale_rect, BoxGeom, ClipStack, ClipState};
use crate::media::{self, DecodedImage};
use crate::{encode_color, PixelFormat};

pub const TILE_W: usize = 64;
pub const TILE_H: usize = 16;
pub const TILE_PIXELS: usize = TILE_W * TILE_H;
const BLOCK_CAP: usize = 15;
const NONE_BLOCK: u32 = u32::MAX;
const MAX_SHADOW_CACHE_BYTES: usize = 2 * 1024 * 1024;
const GLYPH_CHUNK: usize = 16;
const L1_TEXT_CACHE_CAP: usize = 256;
const L1_IMAGE_CACHE_CAP: usize = 64;
const MAX_SCALED_IMAGE_BYTES: usize = 16 * 1024 * 1024;
const MAX_SCALED_IMAGE_ENTRIES: usize = 64;

type PxBounds = (i32, i32, i32, i32);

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
        *self = Self { base_color: color, has_base: true, opaque_base: opaque, ..Self::EMPTY };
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
    style: ShapingStyle,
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
        inner: PxBounds,
    },
    FillGradientRect {
        start: Color,
        end: Color,
        dx: f32,
        dy: f32,
        inv_span: f32,
        geom: BoxGeom,
        inner: PxBounds,
    },
    StrokeRect {
        color: Color,
        width: f32,
        geom: BoxGeom,
        inner: PxBounds,
        edge_x: (i32, i32),
        flat_y: (i32, i32),
    },
    BoxShadow {
        blur: f32,
        color: Color,
        geom: BoxGeom,
        inner: PxBounds,
        occluder: Option<PxBounds>,
        precomputed: Option<Arc<ShadowMask>>,
    },
    Image {
        geom: BoxGeom,
        inner: PxBounds,
        draw_x: f32,
        draw_y: f32,
        inv_dw: f32,
        inv_dh: f32,
        opacity: f32,
        img: Arc<DecodedImage>,
    },
    Text {
        slant: i32,
        ox: f32,
        oy: f32,
        color: Color,
        shaped: Arc<ShapedText>,
        range: (u32, u32),
    },
}

pub struct Prim {
    pub bounds: PxBounds,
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

#[derive(Clone)]
struct CachedShadowMask {
    gpu: bool,
    alpha: Arc<[u8]>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct ScaledImageKey {
    src_ptr: usize,
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
}

#[derive(Clone)]
struct CachedScaledImage {
    src: Arc<DecodedImage>,
    img: Option<Arc<DecodedImage>>,
}

type ResolvedText = (Arc<ShapedText>, Arc<[GlyphChunkBounds]>);

pub struct TileScratch {
    pub tiles: Vec<TileHead>,
    pub blocks: Vec<TileBlock>,
    pub prims: Vec<Prim>,
    pub clips: Vec<ClipState>,
    resolved_text: Vec<Option<ResolvedText>>,
    text_l1: LruCache<TextL1Key, CachedTextRun>,
    img_l1: LruCache<ImgL1Key, CachedImgRef>,
    scaled_images: LruCache<ScaledImageKey, CachedScaledImage>,
    pub tiles_x: usize,
    pub tiles_y: usize,
    pub dirty: PxBounds,
    pub active_tx: (usize, usize),
    pub active_ty: (usize, usize),
    pub active_tiles: usize,
    pub gpu_dispatches: u64,
    shadow_cache: LruCache<ShadowCacheKey, CachedShadowMask>,
}

impl Default for TileScratch {
    fn default() -> Self {
        Self {
            tiles: Vec::new(),
            blocks: Vec::new(),
            prims: Vec::new(),
            clips: Vec::new(),
            resolved_text: Vec::new(),
            text_l1: LruCache::new(L1_TEXT_CACHE_CAP, usize::MAX),
            img_l1: LruCache::new(L1_IMAGE_CACHE_CAP, usize::MAX),
            scaled_images: LruCache::new(MAX_SCALED_IMAGE_ENTRIES, MAX_SCALED_IMAGE_BYTES),
            tiles_x: 0,
            tiles_y: 0,
            dirty: (0, 0, 0, 0),
            active_tx: (0, 0),
            active_ty: (0, 0),
            active_tiles: 0,
            gpu_dispatches: 0,
            shadow_cache: LruCache::new(usize::MAX, MAX_SHADOW_CACHE_BYTES),
        }
    }
}

fn compute_glyph_chunks(shaped: &ShapedText) -> Arc<[GlyphChunkBounds]> {
    let total = shaped.glyphs.len();
    let mut out = Vec::with_capacity(total.div_ceil(GLYPH_CHUNK));
    for (chunk, glyphs) in shaped.glyphs.chunks(GLYPH_CHUNK).enumerate() {
        let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        for g in glyphs {
            let (gx, gy) = (g.x.floor() as i32, g.y.floor() as i32);
            x0 = x0.min(gx - 1);
            y0 = y0.min(gy - 1);
            x1 = x1.max(gx + g.width as i32 + 2);
            y1 = y1.max(gy + g.height as i32 + 2);
        }
        let start = (chunk * GLYPH_CHUNK) as u32;
        out.push(GlyphChunkBounds { x0, y0, x1, y1, start, end: start + glyphs.len() as u32 });
    }
    Arc::from(out)
}

#[inline]
fn text_l1_key(run: &TextRun, scale: f32) -> TextL1Key {
    TextL1Key {
        ptr: Arc::as_ptr(&run.text).cast::<u8>() as usize,
        font_size_bits: run.font_size.to_bits(),
        max_width_bits: run.max_width.map(|w| w.max(1.0).to_bits()),
        align: match run.align {
            TextAlign::Start => 0,
            TextAlign::Center => 1,
            TextAlign::End => 2,
        },
        scale_bits: scale.to_bits(),
        style: to_shaping_style(run),
    }
}

#[derive(Clone, Copy)]
struct TileSpan {
    tx0: usize,
    tx1: usize,
    ty0: usize,
    ty1: usize,
    stride: usize,
}

impl TileSpan {
    fn indices(self) -> impl Iterator<Item = (usize, usize, usize)> {
        (self.ty0..self.ty1).flat_map(move |ty| (self.tx0..self.tx1).map(move |tx| (ty * self.stride + tx, tx, ty)))
    }
}

enum TileBin {
    Push,
    Cover(u32),
    Skip,
}

fn tile_rect(dirty: PxBounds, tx: usize, ty: usize, fb_w: u32, fb_h: u32) -> PxBounds {
    let (dx0, dy0, dx1, dy1) = dirty;
    (
        ((tx * TILE_W) as i32).max(dx0),
        ((ty * TILE_H) as i32).max(dy0),
        (((tx + 1) * TILE_W) as i32).min(fb_w as i32).min(dx1),
        (((ty + 1) * TILE_H) as i32).min(fb_h as i32).min(dy1),
    )
}

fn translate_align(align: TextAlign) -> ShapingAlign {
    match align {
        TextAlign::Start => ShapingAlign::Start,
        TextAlign::Center => ShapingAlign::Center,
        TextAlign::End => ShapingAlign::End,
    }
}

pub fn to_shaping_style(run: &TextRun) -> ShapingStyle {
    ShapingStyle {
        typography: apus_text::Typography::new(run.line_height, run.letter_spacing, run.truncate),
        family: match run.font_family {
            FontFamily::SansSerif => ShapingFamily::SansSerif,
            FontFamily::Monospace => ShapingFamily::Monospace,
        },
        weight: match run.font_weight {
            FontWeight::Normal => ShapingWeight::Normal,
            FontWeight::Medium => ShapingWeight::Medium,
            FontWeight::Bold => ShapingWeight::Bold,
        },
    }
}

impl TileScratch {
    fn tile_span(&self, bounds: PxBounds) -> TileSpan {
        let (xs, xe, ys, ye) = bounds;
        TileSpan {
            tx0: (xs as usize / TILE_W).max(self.active_tx.0),
            tx1: (((xe - 1) as usize / TILE_W) + 1).min(self.active_tx.1),
            ty0: (ys as usize / TILE_H).max(self.active_ty.0),
            ty1: (((ye - 1) as usize / TILE_H) + 1).min(self.active_ty.1),
            stride: self.tiles_x,
        }
    }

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
            self.blocks[tile.tail as usize].cmds[tile.tail_len as usize] = prim_idx;
            tile.tail_len += 1;
        }
        tile.count = tile.count.saturating_add(1);
    }

    #[inline(always)]
    pub fn tile_active_rect(&self, tx: usize, ty: usize, fb_w: u32, fb_h: u32) -> PxBounds {
        tile_rect(self.dirty, tx, ty, fb_w, fb_h)
    }

    fn push_prim(&mut self, bounds: PxBounds, clip_idx: u16, kind: PrimKind) -> u32 {
        let idx = self.prims.len() as u32;
        self.prims.push(Prim { bounds, clip_idx, kind });
        idx
    }

    fn bin_each(
        &mut self,
        prim_idx: u32,
        bounds: PxBounds,
        fb_w: u32,
        fb_h: u32,
        mut decide: impl FnMut(usize, usize, PxBounds) -> TileBin,
    ) {
        let span = self.tile_span(bounds);
        let dirty = self.dirty;
        for (tile_idx, tx, ty) in span.indices() {
            match decide(tx, ty, tile_rect(dirty, tx, ty, fb_w, fb_h)) {
                TileBin::Push => self.push_to_tile(tile_idx, prim_idx),
                TileBin::Cover(packed) => self.tiles[tile_idx].reset_with_base(packed, true),
                TileBin::Skip => {}
            }
        }
    }

    fn bin_bounds(&mut self, prim_idx: u32, bounds: PxBounds, fb_w: u32, fb_h: u32) {
        self.bin_each(prim_idx, bounds, fb_w, fb_h, |_, _, _| TileBin::Push);
    }

    fn load_image_cached(&mut self, src: &Arc<str>, target_w: u32, target_h: u32) -> Option<Arc<DecodedImage>> {
        let key = ImgL1Key { ptr: Arc::as_ptr(src).cast::<u8>() as usize, target_w, target_h };
        if let Some(hit) = self.img_l1.get(&key).filter(|hit| Arc::ptr_eq(&hit.src, src)) {
            return hit.img.clone();
        }
        let loaded = media::load_image(src, target_w, target_h);
        self.img_l1.insert(
            key,
            CachedImgRef { src: Arc::clone(src), img: loaded.clone() },
            media::image_weight(&loaded),
        );
        loaded
    }

    fn load_scaled_image(
        &mut self,
        backend: &mut dyn ComputeBackend,
        src_img: &Arc<DecodedImage>,
        dst_w: u32,
        dst_h: u32,
    ) -> Option<Arc<DecodedImage>> {
        let key = ScaledImageKey {
            src_ptr: Arc::as_ptr(src_img) as *const u8 as usize,
            src_w: src_img.width,
            src_h: src_img.height,
            dst_w,
            dst_h,
        };
        if let Some(hit) = self.scaled_images.get(&key).filter(|hit| Arc::ptr_eq(&hit.src, src_img)) {
            return hit.img.clone();
        }
        let effect = ImageScaleEffect { src_w: src_img.width, src_h: src_img.height, dst_w, dst_h };
        let mut img = None;
        if effect.workload_score() >= effect.gpu_threshold() {
            let mut scaled = vec![0u8; (dst_w as usize) * (dst_h as usize) * 4];
            if effect.apply_gpu(backend, &src_img.pixels, &mut scaled) {
                self.gpu_dispatches += 1;
                img = Some(Arc::new(DecodedImage { width: dst_w, height: dst_h, pixels: Arc::from(scaled) }));
            }
        }
        let weight = media::image_weight(&img);
        self.scaled_images.insert(key, CachedScaledImage { src: Arc::clone(src_img), img: img.clone() }, weight);
        img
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
        let (ox, oy) = (expanded.x.floor() as i32, expanded.y.floor() as i32);
        let (w, h) =
            ((expanded.right().ceil() as i32 - ox).max(1) as u32, (expanded.bottom().ceil() as i32 - oy).max(1) as u32);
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
        let mask =
            |alpha: Arc<[u8]>| Some(Arc::new(ShadowMask { origin_x: ox, origin_y: oy, width: w, height: h, alpha }));
        if let Some(entry) = self.shadow_cache.get(&key) {
            return entry.gpu.then(|| mask(Arc::clone(&entry.alpha))).flatten();
        }
        let mut rgba = vec![0u8; (w as usize) * (h as usize) * 4];
        if !effect.apply_gpu(gpu, &[], &mut rgba) {
            self.shadow_cache.insert(key, CachedShadowMask { gpu: false, alpha: Arc::from([]) }, 8);
            return None;
        }
        self.gpu_dispatches += 1;
        let alpha: Arc<[u8]> = Arc::from(rgba.as_chunks::<4>().0.iter().map(|px| px[3]).collect::<Vec<u8>>());
        self.shadow_cache.insert(key, CachedShadowMask { gpu: true, alpha: Arc::clone(&alpha) }, alpha.len().max(8));
        mask(alpha)
    }

    fn store_text(&mut self, idx: usize, run: &TextRun, shaped: Arc<ShapedText>, scale: f32) {
        let chunks = compute_glyph_chunks(&shaped);
        self.text_l1.insert(
            text_l1_key(run, scale),
            CachedTextRun { text: Arc::clone(&run.text), shaped: Arc::clone(&shaped), chunks: Arc::clone(&chunks) },
            1,
        );
        self.resolved_text[idx] = Some((shaped, chunks));
    }

    fn resolve_texts(&mut self, commands: &[DrawCmd], scale: f32) {
        self.resolved_text.resize(commands.len(), None);
        let mut misses = Vec::new();
        for (idx, cmd) in commands.iter().enumerate() {
            let DrawCmd::Text(run) = cmd else { continue };
            if run.color[3] == 0 || run.text.is_empty() {
                continue;
            }
            let hit = self.text_l1.get(&text_l1_key(run, scale)).filter(|h| Arc::ptr_eq(&h.text, &run.text));
            match hit {
                Some(hit) => self.resolved_text[idx] = Some((Arc::clone(&hit.shaped), Arc::clone(&hit.chunks))),
                None => misses.push(idx),
            }
        }
        if misses.is_empty() {
            return;
        }
        apus_text::with_shape_batch(|batch| {
            for idx in misses {
                let DrawCmd::Text(run) = &commands[idx] else { continue };
                let shaped = batch.shape_styled(
                    &run.text,
                    run.font_size,
                    run.max_width,
                    translate_align(run.align),
                    scale,
                    to_shaping_style(run),
                );
                self.store_text(idx, run, shaped, scale);
            }
        });
    }

    fn clear_clip(&mut self, clip_stack: &ClipStack, dirty_phys: Option<Rect>, cur_clip_idx: &mut u16) -> ClipState {
        let clip = ClipState::from_stack(clip_stack, dirty_phys);
        if self.clips.last() != Some(&clip) {
            *cur_clip_idx = self.clips.len().min(u16::MAX as usize) as u16;
            if (*cur_clip_idx as usize) == self.clips.len() {
                self.clips.push(clip);
            }
        }
        clip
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
    let (tiles_x, tiles_y) = ((fb_w as usize).div_ceil(TILE_W), (fb_h as usize).div_ceil(TILE_H));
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
    scratch.tiles.clear();
    scratch.tiles.resize(tiles_x * tiles_y, TileHead::EMPTY);
    let (atx0, atx1) = (dx0 as usize / TILE_W, (((dx1 - 1) as usize / TILE_W) + 1).min(tiles_x));
    let (aty0, aty1) = (dy0 as usize / TILE_H, (((dy1 - 1) as usize / TILE_H) + 1).min(tiles_y));
    scratch.active_tx = (atx0, atx1);
    scratch.active_ty = (aty0, aty1);
    scratch.active_tiles = (atx1 - atx0) * (aty1 - aty0);
    scratch.resolve_texts(commands, scale);

    let mut surface_opaque = false;
    let mut clip_stack = ClipStack::default();
    let mut cur_clip = ClipState::from_stack(&clip_stack, dirty_phys);
    scratch.clips.push(cur_clip);
    let mut cur_clip_idx = 0u16;
    let mut gpu = gpu;
    for (idx, cmd) in commands.iter().enumerate() {
        if clip_step(&mut clip_stack, cmd, scale) {
            cur_clip = scratch.clear_clip(&clip_stack, dirty_phys, &mut cur_clip_idx);
            continue;
        }
        match cmd {
            DrawCmd::Clear(color) => {
                let packed = pack_color(encode_color(format, *color));
                surface_opaque = color[3] == 255;
                for ty in aty0..aty1 {
                    for tx in atx0..atx1 {
                        scratch.tiles[ty * tiles_x + tx].reset_with_base(packed, surface_opaque);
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
                let prim_idx = scratch.push_prim(bounds, cur_clip_idx, PrimKind::FillRect { color: enc, geom, inner });
                let (xs, xe, ys, ye) = bounds;
                let can_occlude = color[3] == 255 && !cur_clip.has_rounded();
                scratch.bin_each(prim_idx, bounds, fb_w, fb_h, |_, _, (ax0, ay0, ax1, ay1)| {
                    let covered = if geom.r <= 0.0 {
                        ax0 >= xs && ax1 <= xe && ay0 >= ys && ay1 <= ye
                    } else {
                        (ax0 >= inner.0.max(xs) && ax1 <= inner.1.min(xe) && ay0 >= ys && ay1 <= ye)
                            || (ay0 >= inner.2.max(ys) && ay1 <= inner.3.min(ye) && ax0 >= xs && ax1 <= xe)
                    };
                    if can_occlude && covered {
                        TileBin::Cover(packed)
                    } else {
                        TileBin::Push
                    }
                });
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
                let kind = PrimKind::FillGradientRect {
                    start: encode_color(format, *start_color),
                    end: encode_color(format, *end_color),
                    dx,
                    dy,
                    inv_span,
                    geom,
                    inner,
                };
                let prim_idx = scratch.push_prim(bounds, cur_clip_idx, kind);
                scratch.bin_bounds(prim_idx, bounds, fb_w, fb_h);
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
                let edge_x = ((srect.x + sw + 1.0).ceil() as i32, (srect.right() - sw - 1.0).floor() as i32);
                let y_pad = sw + geom.r + 1.0;
                let flat_y = ((srect.y + y_pad).ceil() as i32, (srect.bottom() - y_pad).floor() as i32);
                let skip_box =
                    ((srect.x + y_pad).ceil() as i32, (srect.right() - y_pad).floor() as i32, flat_y.0, flat_y.1);
                let kind = PrimKind::StrokeRect {
                    color: encode_color(format, *color),
                    width: sw,
                    geom,
                    inner,
                    edge_x,
                    flat_y,
                };
                let prim_idx = scratch.push_prim(bounds, cur_clip_idx, kind);
                scratch.bin_each(prim_idx, bounds, fb_w, fb_h, |_, _, (ax0, ay0, ax1, ay1)| {
                    let in_hole = (ax0 >= edge_x.0 && ax1 <= edge_x.1 && ay0 >= flat_y.0 && ay1 <= flat_y.1)
                        || (ax0 >= skip_box.0 && ax1 <= skip_box.1 && ay0 >= skip_box.2 && ay1 <= skip_box.3);
                    if in_hole {
                        TileBin::Skip
                    } else {
                        TileBin::Push
                    }
                });
            }
            DrawCmd::BoxShadow { rect, offset_x, offset_y, blur, color, radius } => {
                if rect.w <= 0.0 || rect.h <= 0.0 || color[3] == 0 {
                    continue;
                }
                let srect = scale_rect(*rect, scale);
                let (srad, sblur) = (*radius * scale, (*blur * scale).max(1.0));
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
                let kind = PrimKind::BoxShadow {
                    blur: sblur,
                    color: encode_color(format, *color),
                    geom,
                    inner,
                    occluder,
                    precomputed,
                };
                let prim_idx = scratch.push_prim(bounds, cur_clip_idx, kind);
                scratch.bin_each(prim_idx, bounds, fb_w, fb_h, |_, _, (ax0, ay0, ax1, ay1)| match occluder {
                    Some((ox0, ox1, oy0, oy1)) if ax0 >= ox0 && ax1 <= ox1 && ay0 >= oy0 && ay1 <= oy1 => TileBin::Skip,
                    _ => TileBin::Push,
                });
            }
            DrawCmd::Image { rect, src, radius, object_fit, opacity } => {
                if rect.w <= 0.0 || rect.h <= 0.0 || *opacity <= 0.0 {
                    continue;
                }
                let srect = scale_rect(*rect, scale);
                let Some(bounds) = cur_clip.clip_bounds(fb_w, fb_h, srect) else { continue };
                let (target_w, target_h) = (srect.w.ceil().max(1.0) as u32, srect.h.ceil().max(1.0) as u32);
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
                if let Some(backend) = gpu.as_deref_mut() {
                    if dw_u != img.width || dh_u != img.height {
                        if let Some(scaled) = scratch.load_scaled_image(backend, &img, dw_u, dh_u) {
                            img = scaled;
                        }
                    }
                }
                let geom = BoxGeom::new(srect, *radius * scale);
                let inner = geom.inner_bounds(srect);
                let kind = PrimKind::Image {
                    geom,
                    inner,
                    draw_x,
                    draw_y,
                    inv_dw: img.width as f32 / draw_w,
                    inv_dh: img.height as f32 / draw_h,
                    opacity: opacity.clamp(0.0, 1.0),
                    img,
                };
                let prim_idx = scratch.push_prim(bounds, cur_clip_idx, kind);
                scratch.bin_bounds(prim_idx, bounds, fb_w, fb_h);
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
                let slant = if run.italic { (run.font_size * scale * 0.25).ceil() as i32 } else { 0 };
                for ch in chunks.iter() {
                    let xs = (oxi + ch.x0).max(clip_box.0);
                    let xe = (oxi + ch.x1 + slant).min(clip_box.1);
                    let ys = (oyi + ch.y0).max(clip_box.2);
                    let ye = (oyi + ch.y1).min(clip_box.3);
                    if xs < xe && ys < ye {
                        let kind = PrimKind::Text {
                            slant,
                            ox,
                            oy,
                            color: enc,
                            shaped: Arc::clone(&shaped),
                            range: (ch.start, ch.end),
                        };
                        let prim_idx = scratch.push_prim((xs, xe, ys, ye), cur_clip_idx, kind);
                        scratch.bin_bounds(prim_idx, (xs, xe, ys, ye), fb_w, fb_h);
                    }
                }
            }
        }
    }
    surface_opaque
}
