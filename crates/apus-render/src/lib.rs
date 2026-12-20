use std::collections::BTreeMap;

use apus_gpu::{
    AlphaAtlas, Color, DrawCmd, GpuFrame, GpuQuad, Rect, Renderer, SurfaceDesc, TextAlign, TextRun,
};

/// RGBA8 (straight alpha) CPU framebuffer.
#[derive(Clone, Debug)]
pub struct Framebuffer {
    pub width: u32,
    pub height: u32,
    /// `width * height * 4` bytes, row-major, RGBA.
    pub pixels: Vec<u8>,
}

impl Framebuffer {
    pub fn new(width: u32, height: u32) -> Self {
        Framebuffer {
            width,
            height,
            pixels: vec![0; (width as usize) * (height as usize) * 4],
        }
    }

    pub fn pixel(&self, x: u32, y: u32) -> Color {
        if x >= self.width || y >= self.height {
            return [0, 0, 0, 0];
        }
        let i = ((y as usize) * (self.width as usize) + x as usize) * 4;
        [
            self.pixels[i],
            self.pixels[i + 1],
            self.pixels[i + 2],
            self.pixels[i + 3],
        ]
    }

    fn blend(&mut self, x: i32, y: i32, color: Color, coverage: f32) {
        if x < 0 || y < 0 || x as u32 >= self.width || y as u32 >= self.height {
            return;
        }
        let sa = (color[3] as f32 / 255.0) * coverage.clamp(0.0, 1.0);
        if sa <= 0.0 {
            return;
        }
        let i = ((y as usize) * (self.width as usize) + x as usize) * 4;
        let da = self.pixels[i + 3] as f32 / 255.0;
        let out_a = sa + da * (1.0 - sa);
        if out_a <= 0.0 {
            self.pixels[i..i + 4].copy_from_slice(&[0, 0, 0, 0]);
            return;
        }
        for c in 0..3 {
            let s = color[c] as f32 / 255.0;
            let d = self.pixels[i + c] as f32 / 255.0;
            let out = (s * sa + d * da * (1.0 - sa)) / out_a;
            self.pixels[i + c] = (out * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
        }
        self.pixels[i + 3] = (out_a * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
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
            RenderError::ZeroSizedSurface => {
                f.write_str("surface width and height must be non-zero")
            }
        }
    }
}

impl std::error::Error for RenderError {}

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
        Ok(Framebuffer::new(desc.width, desc.height))
    }

    fn submit(
        &mut self,
        surface: &mut Framebuffer,
        commands: &[DrawCmd],
    ) -> Result<(), RenderError> {
        let mut clip_stack: Vec<Rect> = Vec::new();
        for cmd in commands {
            let clip = clip_stack.last().copied();
            match cmd {
                DrawCmd::Clear(color) => {
                    for px in surface.pixels.as_chunks_mut::<4>().0 {
                        *px = *color;
                    }
                }
                DrawCmd::PushClip(rect) => clip_stack.push(*rect),
                DrawCmd::PopClip => {
                    clip_stack.pop();
                }
                DrawCmd::FillRect {
                    rect,
                    color,
                    radius,
                } => {
                    fill_rounded_rect(surface, *rect, *color, *radius, clip);
                }
                DrawCmd::Text(run) => draw_text(surface, run, clip),
            }
        }
        Ok(())
    }
}

fn fill_rounded_rect(
    fb: &mut Framebuffer,
    rect: Rect,
    color: Color,
    radius: f32,
    clip: Option<Rect>,
) {
    if rect.w <= 0.0 || rect.h <= 0.0 || color[3] == 0 {
        return;
    }
    let r = radius.max(0.0).min(rect.w / 2.0).min(rect.h / 2.0);
    let mut x0 = rect.x.floor() as i32;
    let mut y0 = rect.y.floor() as i32;
    let mut x1 = rect.right().ceil() as i32;
    let mut y1 = rect.bottom().ceil() as i32;
    if let Some(c) = clip {
        x0 = x0.max(c.x.floor() as i32);
        y0 = y0.max(c.y.floor() as i32);
        x1 = x1.min(c.right().ceil() as i32);
        y1 = y1.min(c.bottom().ceil() as i32);
    }
    let cx = rect.x + rect.w / 2.0;
    let cy = rect.y + rect.h / 2.0;
    let hx = rect.w / 2.0;
    let hy = rect.h / 2.0;

    let sdf = |px: f32, py: f32| -> f32 {
        let qx = (px - cx).abs() - (hx - r);
        let qy = (py - cy).abs() - (hy - r);
        let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
        outside + qx.max(qy).min(0.0) - r
    };

    for y in y0.max(0)..y1.min(fb.height as i32) {
        for x in x0.max(0)..x1.min(fb.width as i32) {
            let coverage = if r == 0.0 {
                1.0
            } else {
                let d = sdf(x as f32 + 0.5, y as f32 + 0.5);
                if d <= -0.75 {
                    1.0
                } else if d >= 0.75 {
                    0.0
                } else {
                    let mut hits = 0;
                    for sy in 0..4 {
                        for sx in 0..4 {
                            let px = x as f32 + (sx as f32 + 0.5) / 4.0;
                            let py = y as f32 + (sy as f32 + 0.5) / 4.0;
                            if sdf(px, py) <= 0.0 {
                                hits += 1;
                            }
                        }
                    }
                    hits as f32 / 16.0
                }
            };
            if coverage > 0.0 {
                fb.blend(x, y, color, coverage);
            }
        }
    }
}

fn draw_text(fb: &mut Framebuffer, run: &TextRun, clip: Option<Rect>) {
    let scale = apus_text::glyph_scale(run.font_size);
    let cell_w = (apus_text::GLYPH_W * scale) as f32;
    let cell_h = (apus_text::GLYPH_H * scale) as f32;
    let lines = apus_text::wrap_text(&run.text, run.font_size, run.max_width);

    for (line_idx, line) in lines.iter().enumerate() {
        let line_w = apus_text::estimate_width(line, run.font_size);
        let offset_x = match (run.align, run.max_width) {
            (TextAlign::Start, _) | (_, None) => 0.0,
            (TextAlign::Center, Some(w)) => ((w - line_w) / 2.0).max(0.0),
            (TextAlign::End, Some(w)) => (w - line_w).max(0.0),
        };
        let base_x = run.x + offset_x;
        let base_y = run.y + line_idx as f32 * cell_h;
        for (col, ch) in line.chars().enumerate() {
            let gx = base_x + col as f32 * cell_w;
            let bitmap = apus_text::glyph(ch);
            for (row, bits) in bitmap.iter().enumerate() {
                if *bits == 0 {
                    continue;
                }
                for bit in 0..8u32 {
                    if bits & (0x80 >> bit) == 0 {
                        continue;
                    }
                    let px0 = (gx + (bit * scale) as f32).round() as i32;
                    let py0 = (base_y + (row as u32 * scale) as f32).round() as i32;
                    for dy in 0..scale as i32 {
                        for dx in 0..scale as i32 {
                            let px = px0 + dx;
                            let py = py0 + dy;
                            if let Some(c) = clip {
                                let fx = px as f32 + 0.5;
                                let fy = py as f32 + 0.5;
                                if fx < c.x || fx > c.right() || fy < c.y || fy > c.bottom() {
                                    continue;
                                }
                            }
                            fb.blend(px, py, run.color, 1.0);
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
        raw.extend_from_slice(&fb.pixels[y * row_len..(y + 1) * row_len]);
    }

    let mut zlib = Vec::with_capacity(raw.len() + raw.len() / 65535 * 5 + 16);
    zlib.extend_from_slice(&[0x78, 0x01]);
    let mut offset = 0usize;
    loop {
        let remaining = raw.len() - offset;
        let len = remaining.min(65535);
        let final_block = offset + len == raw.len();
        zlib.push(if final_block { 0x01 } else { 0x00 });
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
        Crc32 { state: 0xFFFF_FFFF }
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

pub struct LayoutView {
    pub kind: NodeKindView,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub background: Option<Color>,
    pub border_radius: f32,
    pub color: Option<Color>,
    pub font_size: Option<f32>,
    pub text_align: TextAlign,
    pub padding: [f32; 4],
    pub clip: Option<Rect>,
    pub text: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKindView {
    View,
    Text,
}

pub fn build_display_list_from_views(views: &[LayoutView], clear: Color) -> Vec<DrawCmd> {
    let mut cmds = vec![DrawCmd::Clear(clear)];
    let mut active_clip: Option<Rect> = None;
    for v in views {
        if v.clip != active_clip {
            if active_clip.is_some() {
                cmds.push(DrawCmd::PopClip);
            }
            if let Some(c) = v.clip {
                cmds.push(DrawCmd::PushClip(c));
            }
            active_clip = v.clip;
        }
        match v.kind {
            NodeKindView::View => {
                if let Some(bg) = v.background {
                    cmds.push(DrawCmd::FillRect {
                        rect: Rect {
                            x: v.x,
                            y: v.y,
                            w: v.w,
                            h: v.h,
                        },
                        color: bg,
                        radius: v.border_radius,
                    });
                }
            }
            NodeKindView::Text => {
                let color = v.color.unwrap_or([17, 24, 39, 255]);
                cmds.push(DrawCmd::Text(TextRun {
                    x: v.x + v.padding[3],
                    y: v.y + v.padding[0],
                    text: v.text.clone().unwrap_or_default(),
                    font_size: v.font_size.unwrap_or(14.0),
                    color,
                    max_width: Some((v.w - v.padding[1] - v.padding[3]).max(0.0)),
                    align: v.text_align,
                }));
            }
        }
    }
    if active_clip.is_some() {
        cmds.push(DrawCmd::PopClip);
    }
    cmds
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
        GpuFrame {
            clear: self.clear,
            viewport_width,
            viewport_height,
            quads: &self.quads,
            atlas,
        }
    }
}

pub fn lower_display_list(commands: &[DrawCmd]) -> GpuScene {
    let mut ascii_slot = [u16::MAX; 128];
    let mut extra_chars = BTreeMap::<char, usize>::new();
    let mut glyph_list = Vec::<char>::new();
    let mut est_quads = 0usize;

    for cmd in commands {
        match cmd {
            DrawCmd::FillRect { .. } => est_quads += 1,
            DrawCmd::Text(run) => {
                for ch in run.text.chars() {
                    if ch.is_whitespace() {
                        continue;
                    }
                    est_quads += 1;
                    let code = ch as u32;
                    if code < 128 {
                        let slot = &mut ascii_slot[code as usize];
                        if *slot == u16::MAX {
                            *slot = glyph_list.len() as u16;
                            glyph_list.push(ch);
                        }
                    } else if let std::collections::btree_map::Entry::Vacant(e) =
                        extra_chars.entry(ch)
                    {
                        e.insert(glyph_list.len());
                        glyph_list.push(ch);
                    }
                }
            }
            DrawCmd::Clear(_) | DrawCmd::PushClip(_) | DrawCmd::PopClip => {}
        }
    }

    const CELL: u32 = 10;
    const COLS_PER_ROW: u32 = 16;
    let glyph_count = glyph_list.len() as u32;
    let (atlas_width, atlas_height, mut atlas_pixels) = if glyph_count == 0 {
        (0, 0, Vec::new())
    } else {
        let cols = glyph_count.min(COLS_PER_ROW);
        let rows = glyph_count.div_ceil(COLS_PER_ROW);
        let w = cols * CELL;
        let h = rows * CELL;
        (w, h, vec![0u8; (w as usize) * (h as usize)])
    };

    for (idx, &ch) in glyph_list.iter().enumerate() {
        let col = (idx as u32) % COLS_PER_ROW;
        let row = (idx as u32) / COLS_PER_ROW;
        let ox = col * CELL + 1;
        let oy = row * CELL + 1;
        let bitmap = apus_text::glyph(ch);
        for (r, bits) in bitmap.iter().enumerate() {
            if *bits == 0 {
                continue;
            }
            let row_base = (oy + r as u32) as usize * atlas_width as usize + ox as usize;
            for bit in 0..8usize {
                if bits & (0x80 >> bit) != 0 {
                    atlas_pixels[row_base + bit] = 255;
                }
            }
        }
    }

    let lookup_glyph = |ch: char| -> Option<usize> {
        let code = ch as u32;
        if code < 128 {
            let slot = ascii_slot[code as usize];
            (slot != u16::MAX).then_some(slot as usize)
        } else {
            extra_chars.get(&ch).copied()
        }
    };

    let mut clear = [0, 0, 0, 255];
    let mut quads = Vec::with_capacity(est_quads);
    let mut clip_stack: Vec<Rect> = Vec::new();
    for cmd in commands {
        let clip = clip_stack.last().copied();
        match cmd {
            DrawCmd::Clear(c) => {
                clear = *c;
                quads.clear();
            }
            DrawCmd::PushClip(r) => clip_stack.push(*r),
            DrawCmd::PopClip => {
                clip_stack.pop();
            }
            DrawCmd::FillRect {
                rect,
                color,
                radius,
            } => {
                if rect.w > 0.0 && rect.h > 0.0 && color[3] > 0 {
                    quads.push(GpuQuad::solid_rect(*rect, *color, *radius).with_clip(clip));
                }
            }
            DrawCmd::Text(run) => {
                if run.color[3] == 0 || atlas_width == 0 {
                    continue;
                }
                let scale = apus_text::glyph_scale(run.font_size);
                let cell_w = (apus_text::GLYPH_W * scale) as f32;
                let cell_h = (apus_text::GLYPH_H * scale) as f32;
                let inv_aw = 1.0 / atlas_width as f32;
                let inv_ah = 1.0 / atlas_height as f32;
                let lines = apus_text::wrap_text(&run.text, run.font_size, run.max_width);
                for (line_idx, line) in lines.iter().enumerate() {
                    let line_w = apus_text::estimate_width(line, run.font_size);
                    let offset_x = match (run.align, run.max_width) {
                        (TextAlign::Start, _) | (_, None) => 0.0,
                        (TextAlign::Center, Some(w)) => ((w - line_w) / 2.0).max(0.0),
                        (TextAlign::End, Some(w)) => (w - line_w).max(0.0),
                    };
                    let base_x = run.x + offset_x;
                    let base_y = run.y + line_idx as f32 * cell_h;
                    for (col_i, ch) in line.chars().enumerate() {
                        let Some(idx) = lookup_glyph(ch) else {
                            continue;
                        };
                        let gx = base_x + col_i as f32 * cell_w;
                        let ac = (idx as u32) % COLS_PER_ROW;
                        let ar = (idx as u32) / COLS_PER_ROW;
                        let ox = (ac * CELL + 1) as f32;
                        let oy = (ar * CELL + 1) as f32;
                        let uv = [
                            ox * inv_aw,
                            oy * inv_ah,
                            (ox + 8.0) * inv_aw,
                            (oy + 8.0) * inv_ah,
                        ];
                        quads.push(
                            GpuQuad::alpha_mask(
                                Rect {
                                    x: gx,
                                    y: base_y,
                                    w: cell_w,
                                    h: cell_h,
                                },
                                uv,
                                run.color,
                            )
                            .with_clip(clip),
                        );
                    }
                }
            }
        }
    }

    GpuScene {
        clear,
        quads,
        atlas_width,
        atlas_height,
        atlas_pixels,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use apus_gpu::SurfaceDesc;

    #[test]
    fn renders_rect_and_clear() {
        let mut r = SoftwareRenderer;
        let mut fb = r
            .create_surface(SurfaceDesc {
                width: 20,
                height: 10,
                scale: 1.0,
            })
            .unwrap();
        let cmds = vec![
            DrawCmd::Clear([10, 20, 30, 255]),
            DrawCmd::FillRect {
                rect: Rect {
                    x: 5.0,
                    y: 2.0,
                    w: 10.0,
                    h: 6.0,
                },
                color: [255, 0, 0, 255],
                radius: 0.0,
            },
        ];
        r.submit(&mut fb, &cmds).unwrap();
        assert_eq!(fb.pixel(0, 0), [10, 20, 30, 255]);
        assert_eq!(fb.pixel(7, 4), [255, 0, 0, 255]);
        assert_eq!(fb.pixel(16, 4), [10, 20, 30, 255]);
    }

    #[test]
    fn rounded_corner_is_not_filled() {
        let mut fb = Framebuffer::new(40, 40);
        fill_rounded_rect(
            &mut fb,
            Rect {
                x: 0.0,
                y: 0.0,
                w: 40.0,
                h: 40.0,
            },
            [255, 255, 255, 255],
            12.0,
            None,
        );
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
                x: 0.0,
                y: 0.0,
                text: "A".into(),
                font_size: 8.0,
                color: [255, 255, 255, 255],
                max_width: None,
                align: TextAlign::Start,
            },
            None,
        );
        assert_eq!(fb.pixel(2, 0), [255, 255, 255, 255]);
        assert_eq!(fb.pixel(0, 0), [0, 0, 0, 0]);
        assert_eq!(fb.pixel(5, 0), [0, 0, 0, 0]);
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
        let fb = Framebuffer::new(4, 2);
        let png = encode_png(&fb);
        assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
        let mut pos = 8;
        let mut kinds = Vec::new();
        while pos < png.len() {
            let len = u32::from_be_bytes(png[pos..pos + 4].try_into().unwrap()) as usize;
            let kind = &png[pos + 4..pos + 8];
            let data = &png[pos + 8..pos + 8 + len];
            let crc = u32::from_be_bytes(png[pos + 8 + len..pos + 12 + len].try_into().unwrap());
            let mut c = Crc32::new();
            c.update(kind);
            c.update(data);
            assert_eq!(c.finish(), crc, "CRC mismatch for {:?}", kind);
            kinds.push(String::from_utf8_lossy(kind).to_string());
            if kind == b"IHDR" {
                assert_eq!(u32::from_be_bytes(data[0..4].try_into().unwrap()), 4);
                assert_eq!(u32::from_be_bytes(data[4..8].try_into().unwrap()), 2);
                assert_eq!(&data[8..], &[8, 6, 0, 0, 0]);
            }
            if kind == b"IDAT" {
                assert_eq!(&data[..2], &[0x78, 0x01]);
                assert_eq!(data[2], 0x01);
                assert_eq!(u16::from_le_bytes([data[3], data[4]]), 34);
                assert_eq!(u16::from_le_bytes([data[5], data[6]]), !34u16);
                let raw = &data[7..7 + 34];
                assert_eq!(raw[0], 0);
                assert_eq!(raw[17], 0);
                let adler = u32::from_be_bytes(data[41..45].try_into().unwrap());
                assert_eq!(adler32(raw), adler);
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
            DrawCmd::FillRect {
                rect: Rect {
                    x: 4.0,
                    y: 4.0,
                    w: 100.0,
                    h: 40.0,
                },
                color: [255, 0, 0, 255],
                radius: 8.0,
            },
            DrawCmd::Text(TextRun {
                x: 8.0,
                y: 8.0,
                text: "AA".into(),
                font_size: 8.0,
                color: [255, 255, 255, 255],
                max_width: None,
                align: TextAlign::Start,
            }),
        ];
        let scene = lower_display_list(&cmds);
        assert_eq!(scene.clear, [10, 20, 30, 255]);
        assert_eq!(scene.quads.len(), 3);
        assert_eq!(scene.quads[0].params[1], 0.0);
        assert_eq!(scene.quads[1].params[1], 1.0);
        assert_eq!(scene.quads[2].params[1], 1.0);
        assert_eq!(scene.atlas_width, 10);
        assert_eq!(scene.atlas_height, 10);
        assert_eq!(scene.atlas_pixels.len(), 100);
        assert!(scene.atlas_pixels.contains(&255));
    }
}
