use crate::{ComputeBackend, ShadowParams};

/// Minimum pixel workload before offloading an effect to the GPU compute coprocessor.
pub const GPU_SHADOW_MIN_PIXELS: u64 = 160 * 160;
pub const GPU_BLUR_MIN_WORK: u64 = 256 * 256 * 8;
pub const GPU_SCALE_MIN_PIXELS: u64 = 512 * 512;

/// Compute-dense 2D image effect that runs on `ComputeBackend` when worthwhile and falls back to CPU.
pub trait ImageEffect {
    fn workload_score(&self) -> u64;
    fn gpu_threshold(&self) -> u64;
    fn apply_cpu(&self, input: &[u8], out: &mut [u8]);
    fn apply_gpu(&self, backend: &mut dyn ComputeBackend, input: &[u8], out: &mut [u8]) -> bool;

    fn apply(&self, backend: Option<&mut dyn ComputeBackend>, input: &[u8], out: &mut [u8]) -> bool {
        if self.workload_score() >= self.gpu_threshold() {
            if let Some(gpu) = backend {
                if self.apply_gpu(gpu, input, out) {
                    return true;
                }
            }
        }
        self.apply_cpu(input, out);
        false
    }
}

#[derive(Clone, Copy, Debug)]
pub struct BoxShadowEffect(pub ShadowParams);

impl ImageEffect for BoxShadowEffect {
    fn workload_score(&self) -> u64 {
        (self.0.width as u64) * (self.0.height as u64)
    }

    fn gpu_threshold(&self) -> u64 {
        GPU_SHADOW_MIN_PIXELS
    }

    fn apply_cpu(&self, _input: &[u8], out: &mut [u8]) {
        cpu_box_shadow(self.0, out);
    }

    fn apply_gpu(&self, backend: &mut dyn ComputeBackend, _input: &[u8], out: &mut [u8]) -> bool {
        backend.render_box_shadow(self.0, out).is_ok()
    }
}

#[derive(Clone, Copy, Debug)]
pub struct GaussianBlurEffect {
    pub width: u32,
    pub height: u32,
    pub radius: u32,
}

impl ImageEffect for GaussianBlurEffect {
    fn workload_score(&self) -> u64 {
        (self.width as u64) * (self.height as u64) * (self.radius.max(1) as u64)
    }

    fn gpu_threshold(&self) -> u64 {
        GPU_BLUR_MIN_WORK
    }

    fn apply_cpu(&self, input: &[u8], out: &mut [u8]) {
        cpu_gaussian_blur(self.width, self.height, self.radius, input, out);
    }

    fn apply_gpu(&self, backend: &mut dyn ComputeBackend, input: &[u8], out: &mut [u8]) -> bool {
        backend.gaussian_blur(self.width, self.height, self.radius, input, out).is_ok()
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ImageScaleEffect {
    pub src_w: u32,
    pub src_h: u32,
    pub dst_w: u32,
    pub dst_h: u32,
}

impl ImageEffect for ImageScaleEffect {
    fn workload_score(&self) -> u64 {
        (self.dst_w as u64) * (self.dst_h as u64)
    }

    fn gpu_threshold(&self) -> u64 {
        GPU_SCALE_MIN_PIXELS
    }

    fn apply_cpu(&self, input: &[u8], out: &mut [u8]) {
        cpu_scale_bilinear(self.src_w, self.src_h, self.dst_w, self.dst_h, input, out);
    }

    fn apply_gpu(&self, backend: &mut dyn ComputeBackend, input: &[u8], out: &mut [u8]) -> bool {
        backend.scale_bilinear(self.src_w, self.src_h, self.dst_w, self.dst_h, input, out).is_ok()
    }
}

pub fn cpu_box_shadow(params: ShadowParams, out_rgba: &mut [u8]) {
    let w = params.width as usize;
    let h = params.height as usize;
    if w == 0 || h == 0 || out_rgba.len() < w * h * 4 {
        return;
    }
    let hx = params.rect.w * 0.5;
    let hy = params.rect.h * 0.5;
    let cx = params.rect.x + hx;
    let cy = params.rect.y + hy;
    let r = params.radius.max(0.0).min(hx).min(hy);
    let spread = params.blur.max(1.0);
    let inv_blur = 1.0 / spread;
    let color = params.color;
    let base_a = color[3] as f32;

    for y in 0..h {
        let py = y as f32 + 0.5;
        let qy = (py - cy).abs() - (hy - r);
        let qy_pos = qy.max(0.0);
        let qy2 = qy_pos * qy_pos;
        let row = &mut out_rgba[y * w * 4..(y + 1) * w * 4];
        for x in 0..w {
            let px = x as f32 + 0.5;
            let qx = (px - cx).abs() - (hx - r);
            let qx_pos = qx.max(0.0);
            let d = (qx_pos * qx_pos + qy2).sqrt() + qx.max(qy).min(0.0) - r;
            let a = if d >= spread {
                0
            } else {
                let t = (1.0 - d.max(0.0) * inv_blur).clamp(0.0, 1.0);
                (base_a * (t * t * (3.0 - 2.0 * t)) + 0.5) as u8
            };
            let i = x * 4;
            row[i] = color[0];
            row[i + 1] = color[1];
            row[i + 2] = color[2];
            row[i + 3] = a;
        }
    }
}

pub fn gaussian_weights(radius: u32) -> Vec<f32> {
    let r = radius.min(32) as usize;
    let sigma = (r as f32 * 0.5).max(1.0);
    let inv_two_sigma2 = 1.0 / (2.0 * sigma * sigma);
    let mut weights = Vec::with_capacity(r + 1);
    let mut sum = 0.0f32;
    for i in 0..=r {
        let w = (-((i * i) as f32) * inv_two_sigma2).exp();
        weights.push(w);
        sum += if i == 0 { w } else { 2.0 * w };
    }
    let inv_sum = 1.0 / sum;
    for w in &mut weights {
        *w *= inv_sum;
    }
    weights
}

pub fn cpu_gaussian_blur(width: u32, height: u32, radius: u32, src_rgba: &[u8], out_rgba: &mut [u8]) {
    let (w, h) = (width as usize, height as usize);
    let len = w * h * 4;
    if len == 0 || src_rgba.len() < len || out_rgba.len() < len {
        return;
    }
    if radius == 0 {
        out_rgba[..len].copy_from_slice(&src_rgba[..len]);
        return;
    }
    let r = radius.min(32) as i32;
    let weights = gaussian_weights(radius);
    let mut tmp = vec![0u8; len];

    for y in 0..h {
        let row_off = y * w * 4;
        for x in 0..w {
            let mut acc = [0.0f32; 4];
            for dx in -r..=r {
                let sx = (x as i32 + dx).clamp(0, w as i32 - 1) as usize;
                let wt = weights[dx.unsigned_abs() as usize];
                let si = row_off + sx * 4;
                for c in 0..4 {
                    acc[c] += src_rgba[si + c] as f32 * wt;
                }
            }
            let di = row_off + x * 4;
            for c in 0..4 {
                tmp[di + c] = (acc[c] + 0.5).clamp(0.0, 255.0) as u8;
            }
        }
    }

    for y in 0..h {
        for x in 0..w {
            let mut acc = [0.0f32; 4];
            for dy in -r..=r {
                let sy = (y as i32 + dy).clamp(0, h as i32 - 1) as usize;
                let wt = weights[dy.unsigned_abs() as usize];
                let si = (sy * w + x) * 4;
                for c in 0..4 {
                    acc[c] += tmp[si + c] as f32 * wt;
                }
            }
            let di = (y * w + x) * 4;
            for c in 0..4 {
                out_rgba[di + c] = (acc[c] + 0.5).clamp(0.0, 255.0) as u8;
            }
        }
    }
}

pub fn cpu_scale_bilinear(src_w: u32, src_h: u32, dst_w: u32, dst_h: u32, src_rgba: &[u8], out_rgba: &mut [u8]) {
    let (sw, sh, dw, dh) = (src_w as usize, src_h as usize, dst_w as usize, dst_h as usize);
    if sw == 0 || sh == 0 || dw == 0 || dh == 0 || src_rgba.len() < sw * sh * 4 || out_rgba.len() < dw * dh * 4 {
        return;
    }
    let scale_x = sw as f32 / dw as f32;
    let scale_y = sh as f32 / dh as f32;

    for y in 0..dh {
        let fy = ((y as f32 + 0.5) * scale_y - 0.5).clamp(0.0, (sh - 1) as f32);
        let y0 = fy.floor() as usize;
        let y1 = (y0 + 1).min(sh - 1);
        let wy = fy - y0 as f32;
        let inv_wy = 1.0 - wy;
        for x in 0..dw {
            let fx = ((x as f32 + 0.5) * scale_x - 0.5).clamp(0.0, (sw - 1) as f32);
            let x0 = fx.floor() as usize;
            let x1 = (x0 + 1).min(sw - 1);
            let wx = fx - x0 as f32;
            let inv_wx = 1.0 - wx;
            let i00 = (y0 * sw + x0) * 4;
            let i10 = (y0 * sw + x1) * 4;
            let i01 = (y1 * sw + x0) * 4;
            let i11 = (y1 * sw + x1) * 4;
            let di = (y * dw + x) * 4;
            for c in 0..4 {
                let top = src_rgba[i00 + c] as f32 * inv_wx + src_rgba[i10 + c] as f32 * wx;
                let bot = src_rgba[i01 + c] as f32 * inv_wx + src_rgba[i11 + c] as f32 * wx;
                out_rgba[di + c] = (top * inv_wy + bot * wy + 0.5).clamp(0.0, 255.0) as u8;
            }
        }
    }
}
