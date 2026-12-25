#![forbid(unsafe_code)]

mod geom;
pub mod media;
pub mod png;
mod raster;
mod scene;
mod svg;

#[cfg(test)]
mod tests;

use apus_gpu::{Color, ComputeBackend, ComputeDeviceInfo, DrawCmd, Rect, Renderer, SurfaceDesc};

use crate::geom::{clip_step, inflate_rect, intersect_rect, union_rect, ClipStack};
pub use crate::png::{adler32, encode_png, Crc32};
use crate::scene::{prepare_and_bin, to_shaping_style, TileScratch};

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
        Self { pixels, ..Self::with_format(width, height, scale, PixelFormat::Rgba) }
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
}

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
pub struct SoftwareRenderer {
    scratch: TileScratch,
    gpu: Option<Box<dyn ComputeBackend>>,
}

impl SoftwareRenderer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a tile-based renderer with the platform's native compute coprocessor enabled when available.
    pub fn with_gpu() -> Self {
        Self { scratch: TileScratch::default(), gpu: apus_gpu::try_create_compute_backend() }
    }

    pub fn gpu_info(&self) -> Option<ComputeDeviceInfo> {
        self.gpu.as_ref().map(|b| b.info())
    }

    pub fn gpu_dispatches(&self) -> u64 {
        self.scratch.gpu_dispatches
    }

    pub fn submit_clipped(
        &mut self,
        surface: &mut Framebuffer,
        commands: &[DrawCmd],
        dirty_clip: Option<Rect>,
    ) -> Result<(), RenderError> {
        surface.opaque = prepare_and_bin(
            &mut self.scratch,
            self.gpu.as_mut().map(|b| &mut **b as &mut dyn ComputeBackend),
            surface.width,
            surface.height,
            surface.scale,
            surface.format,
            commands,
            dirty_clip,
        );
        raster::rasterize_tiles(surface, &self.scratch);
        Ok(())
    }
}

impl Renderer for SoftwareRenderer {
    type Surface = Framebuffer;
    type Error = RenderError;

    fn name(&self) -> &'static str {
        if self.gpu.is_some() {
            "hybrid (CPU tiles + GPU compute)"
        } else {
            "software (CPU tiles)"
        }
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

fn cmd_bounds(cmd: &DrawCmd, viewport: Rect, clip: Option<Rect>) -> Option<Rect> {
    let raw = match cmd {
        DrawCmd::Clear(_) => Some(viewport),
        DrawCmd::PushClip(_) | DrawCmd::PushClipRounded { .. } | DrawCmd::PopClip => None,
        DrawCmd::FillRect { rect, .. } | DrawCmd::FillGradientRect { rect, .. } | DrawCmd::Image { rect, .. } => {
            Some(*rect)
        }
        DrawCmd::StrokeRect { rect, width, .. } => Some(inflate_rect(*rect, width.max(1.0))),
        DrawCmd::BoxShadow { rect, offset_x, offset_y, blur, .. } => {
            let sr = Rect { x: rect.x + *offset_x, y: rect.y + *offset_y, w: rect.w, h: rect.h };
            Some(inflate_rect(sr, blur.max(1.0) + 1.0))
        }
        DrawCmd::Text(run) => {
            let (_, h) = apus_text::measure_text_styled(&run.text, run.font_size, run.max_width, to_shaping_style(run));
            let w = run.max_width.unwrap_or(viewport.w);
            Some(inflate_rect(Rect { x: run.x, y: run.y, w, h }, 2.0))
        }
    }?;
    let clipped = intersect_rect(raw, clip.unwrap_or(viewport));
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
            if clip_step(&mut clips, cmd, 1.0) {
                out.push(None);
            } else {
                out.push(clips.combined_rect());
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
    let expanded = intersect_rect(inflate_rect(r, 2.0), viewport);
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
