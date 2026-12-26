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
    Space,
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

#[derive(Clone, Debug, PartialEq)]
pub enum WindowEvent {
    #[cfg(windows)]
    AccessibilityRequested,
    #[cfg(windows)]
    AccessibilityAction {
        id: u32,
        action: AccessibleAction,
    },
    Resized {
        physical: PhysicalSize,
        scale: ScaleFactor,
    },
    ScaleFactorChanged {
        physical: PhysicalSize,
        scale: ScaleFactor,
    },
    PointerLeft,
    FocusGained,
    FocusLost,
    PointerMoved {
        x: f32,
        y: f32,
    },
    PointerButton {
        button: PointerButton,
        state: ButtonState,
        x: f32,
        y: f32,
    },
    PointerWheel {
        x: f32,
        y: f32,
        delta_y: f32,
    },
    KeyDown(Key),
    TextInput(String),
    ImeComposition {
        text: String,
        committed: bool,
    },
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
pub use win32::uia::{AccessibleAction, AccessibleNode};
#[cfg(windows)]
pub use win32::{system_theme_is_dark, Window, WindowHandle, WindowWaker};

#[cfg(not(windows))]
mod stub {
    use apus_gpu::{PhysicalSize, ScaleFactor};

    use super::{ControlFlow, CursorKind, PlatformError, RawWindowHandle, WindowConfig, WindowEvent};

    pub fn system_theme_is_dark() -> bool {
        false
    }

    #[derive(Clone)]
    pub struct WindowWaker;

    impl WindowWaker {
        pub fn wake(&self) {}
    }

    pub struct WindowHandle;

    impl WindowHandle {
        pub fn create(_config: WindowConfig) -> Result<Self, PlatformError> {
            Err(PlatformError::UnsupportedPlatform)
        }

        pub fn raw_handle(&self) -> RawWindowHandle {
            unreachable!()
        }

        pub fn physical_size(&self) -> PhysicalSize {
            PhysicalSize::default()
        }
    }

    pub type Window = WindowHandle;
}

#[cfg(not(windows))]
pub use stub::{system_theme_is_dark, Window, WindowHandle, WindowWaker};
