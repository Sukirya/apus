#[cfg(feature = "vulkan")]
pub mod vulkan;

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
    PopClip,
    FillRect {
        rect: Rect,
        color: Color,
        radius: f32,
    },
    FillGradientRect {
        rect: Rect,
        start_color: Color,
        end_color: Color,
        angle_deg: f32,
        radius: f32,
    },
    StrokeRect {
        rect: Rect,
        color: Color,
        width: f32,
        radius: f32,
    },
    BoxShadow {
        rect: Rect,
        offset_x: f32,
        offset_y: f32,
        blur: f32,
        color: Color,
        radius: f32,
    },
    Image {
        rect: Rect,
        src: std::sync::Arc<str>,
        radius: f32,
        object_fit: ObjectFit,
        opacity: f32,
    },
    Text(TextRun),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceDesc {
    pub width: u32,
    pub height: u32,
    pub scale: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GpuQuad {
    pub rect: [f32; 4],
    pub color: [f32; 4],
    pub uv: [f32; 4],
    pub params: [f32; 4],
    pub clip: [f32; 4],
}

impl GpuQuad {
    pub fn solid_rect(rect: Rect, color: Color, radius: f32) -> Self {
        Self {
            rect: [rect.x, rect.y, rect.w, rect.h],
            color: color_to_f32(color),
            uv: [0.0; 4],
            params: [radius, 0.0, 0.0, 0.0],
            clip: [0.0; 4],
        }
    }

    pub fn alpha_mask(rect: Rect, uv: [f32; 4], color: Color) -> Self {
        Self {
            rect: [rect.x, rect.y, rect.w, rect.h],
            color: color_to_f32(color),
            uv,
            params: [0.0, 1.0, 0.0, 0.0],
            clip: [0.0; 4],
        }
    }

    pub fn with_clip(mut self, clip: Option<Rect>) -> Self {
        if let Some(c) = clip {
            self.clip = [c.x, c.y, c.right(), c.bottom()];
        }
        self
    }
}

pub fn color_to_f32(c: Color) -> [f32; 4] {
    [
        c[0] as f32 / 255.0,
        c[1] as f32 / 255.0,
        c[2] as f32 / 255.0,
        c[3] as f32 / 255.0,
    ]
}

#[derive(Clone, Copy, Debug)]
pub struct AlphaAtlas<'a> {
    pub width: u32,
    pub height: u32,
    pub pixels: &'a [u8],
}

#[derive(Clone, Copy, Debug)]
pub struct GpuFrame<'a> {
    pub clear: Color,
    pub viewport_width: f32,
    pub viewport_height: f32,
    pub quads: &'a [GpuQuad],
    pub atlas: Option<AlphaAtlas<'a>>,
}

pub trait Renderer {
    type Surface;
    type Error: std::fmt::Display;

    fn name(&self) -> &'static str;

    fn create_surface(&mut self, desc: SurfaceDesc) -> Result<Self::Surface, Self::Error>;

    fn submit(
        &mut self,
        surface: &mut Self::Surface,
        commands: &[DrawCmd],
    ) -> Result<(), Self::Error>;
}
