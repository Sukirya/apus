pub mod effects;
pub mod pool;

#[cfg(windows)]
pub mod directcompute;

#[cfg(target_os = "macos")]
pub mod metal;

pub type Color = [u8; 4];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PhysicalSize {
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScaleFactor(pub f32);

impl ScaleFactor {
    pub fn as_f32(self) -> f32 {
        self.0
    }

    pub fn logical_width(self, physical: PhysicalSize) -> f32 {
        physical.width as f32 / self.0.max(0.01)
    }

    pub fn logical_height(self, physical: PhysicalSize) -> f32 {
        physical.height as f32 / self.0.max(0.01)
    }
}

#[cfg(windows)]
#[derive(Clone, Copy, Debug)]
pub struct Win32WindowHandle {
    pub hinstance: *mut core::ffi::c_void,
    pub hwnd: *mut core::ffi::c_void,
}

#[derive(Clone, Copy, Debug)]
pub enum RawWindowHandle {
    #[cfg(windows)]
    Win32(Win32WindowHandle),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextAlign {
    Start,
    Center,
    End,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FontFamily {
    #[default]
    SansSerif,
    Monospace,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FontWeight {
    #[default]
    Normal,
    Bold,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ObjectFit {
    #[default]
    Cover,
    Contain,
    Fill,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextRun {
    pub x: f32,
    pub y: f32,
    pub text: std::sync::Arc<str>,
    pub font_size: f32,
    pub font_family: FontFamily,
    pub font_weight: FontWeight,
    pub color: Color,
    pub max_width: Option<f32>,
    pub align: TextAlign,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DrawCmd {
    Clear(Color),
    PushClip(Rect),
    PushClipRounded { rect: Rect, radius: f32 },
    PopClip,
    FillRect { rect: Rect, color: Color, radius: f32 },
    FillGradientRect { rect: Rect, start_color: Color, end_color: Color, angle_deg: f32, radius: f32 },
    StrokeRect { rect: Rect, color: Color, width: f32, radius: f32 },
    BoxShadow { rect: Rect, offset_x: f32, offset_y: f32, blur: f32, color: Color, radius: f32 },
    Image { rect: Rect, src: std::sync::Arc<str>, radius: f32, object_fit: ObjectFit, opacity: f32 },
    Text(TextRun),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceDesc {
    pub width: u32,
    pub height: u32,
    pub scale: f32,
}

#[inline(always)]
pub fn pack_rgba(c: Color) -> u32 {
    u32::from_le_bytes(c)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkgroupSize {
    pub x: u32,
    pub y: u32,
}

impl WorkgroupSize {
    pub fn choose(max_invocations: u32, max_x: u32, max_y: u32) -> Self {
        if max_invocations >= 256 && max_x >= 16 && max_y >= 16 {
            Self { x: 16, y: 16 }
        } else if max_invocations >= 128 && max_x >= 8 && max_y >= 16 {
            Self { x: 8, y: 16 }
        } else {
            Self { x: 8, y: 8 }
        }
    }
}

#[derive(Clone, Debug)]
pub struct ComputeDeviceInfo {
    pub backend: &'static str,
    pub workgroup_size: WorkgroupSize,
}

#[derive(Clone, Debug)]
pub struct ComputeError(pub String);

impl std::fmt::Display for ComputeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ComputeError {}

#[derive(Clone, Copy, Debug)]
pub struct ShadowParams {
    pub width: u32,
    pub height: u32,
    pub rect: Rect,
    pub radius: f32,
    pub blur: f32,
    pub color: Color,
}

/// Platform-native compute coprocessor for compute-dense 2D effects (no swapchain or graphics pipeline).
pub trait ComputeBackend: Send {
    fn info(&self) -> ComputeDeviceInfo;

    fn render_box_shadow(&mut self, params: ShadowParams, out_rgba: &mut [u8]) -> Result<(), ComputeError>;

    fn gaussian_blur(
        &mut self,
        width: u32,
        height: u32,
        radius: u32,
        src_rgba: &[u8],
        out_rgba: &mut [u8],
    ) -> Result<(), ComputeError>;

    fn scale_bilinear(
        &mut self,
        src_w: u32,
        src_h: u32,
        dst_w: u32,
        dst_h: u32,
        src_rgba: &[u8],
        out_rgba: &mut [u8],
    ) -> Result<(), ComputeError>;
}

/// Attempts to initialize the platform's system compute runtime dynamically (`d3d11.dll` on Windows,
/// `Metal.framework` on macOS). Returns `None` if unavailable so callers fall back seamlessly to CPU.
pub fn try_create_compute_backend() -> Option<Box<dyn ComputeBackend>> {
    #[cfg(windows)]
    {
        directcompute::DirectComputeBackend::try_new().map(|b| Box::new(b) as Box<dyn ComputeBackend>)
    }
    #[cfg(target_os = "macos")]
    {
        metal::MetalComputeBackend::try_new().map(|b| Box::new(b) as Box<dyn ComputeBackend>)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        None
    }
}

pub trait Renderer {
    type Surface;
    type Error: std::fmt::Display;

    fn name(&self) -> &'static str;

    fn create_surface(&mut self, desc: SurfaceDesc) -> Result<Self::Surface, Self::Error>;

    fn submit(&mut self, surface: &mut Self::Surface, commands: &[DrawCmd]) -> Result<(), Self::Error>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workgroup_size_degrades_gracefully() {
        assert_eq!(WorkgroupSize::choose(256, 256, 256), WorkgroupSize { x: 16, y: 16 });
        assert_eq!(WorkgroupSize::choose(128, 128, 128), WorkgroupSize { x: 8, y: 16 });
        assert_eq!(WorkgroupSize::choose(128, 128, 8), WorkgroupSize { x: 8, y: 8 });
        assert_eq!(WorkgroupSize::choose(64, 64, 64), WorkgroupSize { x: 8, y: 8 });
    }
}
