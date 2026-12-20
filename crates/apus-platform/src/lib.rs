#[cfg(windows)]
mod win32;

use std::fmt;

use apus_gpu::{PhysicalSize, ScaleFactor};

#[derive(Clone, Debug)]
pub struct WindowConfig {
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub visible: bool,
}

impl WindowConfig {
    pub fn new(title: impl Into<String>, width: u32, height: u32) -> Self {
        Self { title: title.into(), width, height, visible: true }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerButton {
    Primary,
    Secondary,
    Middle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonState {
    Pressed,
    Released,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorKind {
    Default,
    Pointer,
    Text,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Backspace,
    Delete,
    Enter,
    InsertNewline,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    Escape,
    Tab,
    ShiftTab,
    SelectAll,
    Copy,
    Cut,
    Paste,
    Undo,
    Redo,
}

#[derive(Clone, Debug, PartialEq)]
pub enum WindowEvent {
    Resized { physical: PhysicalSize, scale: ScaleFactor },
    ScaleFactorChanged { physical: PhysicalSize, scale: ScaleFactor },
    PointerMoved { x: f32, y: f32 },
    PointerButton { button: PointerButton, state: ButtonState, x: f32, y: f32 },
    PointerWheel { x: f32, y: f32, delta_y: f32 },
    KeyDown(Key),
    TextInput(String),
    ImeComposition { text: String, committed: bool },
    TimerTick,
    RedrawRequested,
    CloseRequested,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlFlow {
    Continue,
    Exit,
}

#[derive(Debug)]
pub enum PlatformError {
    UnsupportedPlatform,
    OsError { op: &'static str, code: u32 },
}

impl fmt::Display for PlatformError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PlatformError::UnsupportedPlatform => f.write_str("windowing is unsupported on this platform"),
            PlatformError::OsError { op, code } => {
                write!(f, "platform `{op}` failed with error code {code}")
            }
        }
    }
}

impl std::error::Error for PlatformError {}

#[cfg(windows)]
pub use win32::{system_theme_is_dark, Window, WindowHandle, WindowWaker};

#[cfg(not(windows))]
pub fn system_theme_is_dark() -> bool {
    false
}

#[cfg(not(windows))]
#[derive(Clone)]
pub struct WindowWaker;

#[cfg(not(windows))]
impl WindowWaker {
    pub fn wake(&self) {}
}

#[cfg(not(windows))]
pub struct WindowHandle;

#[cfg(not(windows))]
impl WindowHandle {
    pub fn physical_size(&self) -> PhysicalSize {
        PhysicalSize::default()
    }

    pub fn scale_factor(&self) -> ScaleFactor {
        ScaleFactor(1.0)
    }

    pub fn request_redraw(&self) {}

    pub fn close(&self) {}

    pub fn minimize(&self) {}

    pub fn maximize(&self) {}

    pub fn restore(&self) {}

    pub fn toggle_maximize(&self) {}

    pub fn is_maximized(&self) -> bool {
        false
    }

    pub fn set_title(&self, _title: &str) {}

    pub fn start_drag(&self) {}

    pub fn open_file_dialog(&self, _title: &str) -> Option<String> {
        None
    }

    pub fn save_file_dialog(&self, _title: &str, _default_name: &str) -> Option<String> {
        None
    }

    pub fn open_external_url(&self, _url: &str) -> Result<(), PlatformError> {
        Err(PlatformError::UnsupportedPlatform)
    }

    pub fn reveal_in_folder(&self, _path: &str) -> Result<(), PlatformError> {
        Err(PlatformError::UnsupportedPlatform)
    }

    pub fn present_bgra(&self, _width: u32, _height: u32, _bgra: &[u8]) {}

    pub fn present_bgra_rect(&self, _width: u32, _height: u32, _bgra: &[u8], _dirty: (i32, i32, i32, i32)) {}

    pub fn waker(&self) -> WindowWaker {
        WindowWaker
    }

    pub fn set_cursor(&self, _cursor: CursorKind) {}

    pub fn set_animation_active(&self, _active: bool) {}

    pub fn schedule_wakeup(&self, _delay_ms: Option<u32>) {}

    pub fn get_clipboard_text(&self) -> Option<String> {
        None
    }

    pub fn set_clipboard_text(&self, _text: &str) {}
}

#[cfg(not(windows))]
pub struct Window;

#[cfg(not(windows))]
impl Window {
    pub fn create(_config: WindowConfig) -> Result<Self, PlatformError> {
        Err(PlatformError::UnsupportedPlatform)
    }

    pub fn raw_handle(&self) -> apus_gpu::RawWindowHandle {
        unreachable!()
    }

    pub fn physical_size(&self) -> PhysicalSize {
        PhysicalSize::default()
    }

    pub fn scale_factor(&self) -> ScaleFactor {
        ScaleFactor(1.0)
    }

    pub fn request_redraw(&self) {}

    pub fn close(&self) {}

    pub fn minimize(&self) {}

    pub fn maximize(&self) {}

    pub fn restore(&self) {}

    pub fn toggle_maximize(&self) {}

    pub fn is_maximized(&self) -> bool {
        false
    }

    pub fn set_title(&self, _title: &str) {}

    pub fn start_drag(&self) {}

    pub fn open_file_dialog(&self, _title: &str) -> Option<String> {
        None
    }

    pub fn save_file_dialog(&self, _title: &str, _default_name: &str) -> Option<String> {
        None
    }

    pub fn open_external_url(&self, _url: &str) -> Result<(), PlatformError> {
        Err(PlatformError::UnsupportedPlatform)
    }

    pub fn reveal_in_folder(&self, _path: &str) -> Result<(), PlatformError> {
        Err(PlatformError::UnsupportedPlatform)
    }

    pub fn waker(&self) -> WindowWaker {
        WindowWaker
    }

    pub fn run<F>(self, _handler: F)
    where
        F: FnMut(&WindowHandle, WindowEvent) -> ControlFlow,
    {
    }
}
