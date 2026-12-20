use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ptr::{null, null_mut};
use std::sync::Once;

use apus_gpu::{PhysicalSize, RawWindowHandle, ScaleFactor, Win32WindowHandle};
use windows_sys::Win32::Foundation::{
    GetLastError, ERROR_SUCCESS, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, GetDC, InvalidateRect, ReleaseDC, ScreenToClient, StretchDIBits, UpdateWindow, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, PAINTSTRUCT, SRCCOPY,
};
use windows_sys::Win32::System::Com::{
    CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, GetSaveFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT,
    OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows_sys::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForWindow, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Input::Ime::{
    ImmGetCompositionStringW, ImmGetContext, ImmReleaseContext, GCS_COMPSTR, GCS_RESULTSTR,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME,
    VK_LEFT, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_TAB, VK_UP,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect, GetMessageW, GetWindowLongPtrW,
    IsZoomed, KillTimer, LoadCursorW, PeekMessageW, PostMessageW, PostQuitMessage, RegisterClassExW, SendMessageW,
    SetCursor, SetTimer, SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow, TranslateMessage, CS_HREDRAW,
    CS_VREDRAW, CW_USEDEFAULT, GWLP_USERDATA, HTCAPTION, IDC_ARROW, IDC_HAND, IDC_IBEAM, MSG, PM_REMOVE,
    SWP_NOACTIVATE, SWP_NOZORDER, SW_HIDE, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, SW_SHOW, SW_SHOWNORMAL, WM_APP,
    WM_CAPTURECHANGED, WM_CHAR, WM_CLOSE, WM_DPICHANGED, WM_ERASEBKGND, WM_IME_COMPOSITION, WM_IME_ENDCOMPOSITION,
    WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_NCLBUTTONDOWN, WM_PAINT, WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETCURSOR, WM_SIZE, WM_TIMER, WNDCLASSEXW,
    WS_OVERLAPPEDWINDOW,
};

use crate::{ButtonState, ControlFlow, CursorKind, Key, PlatformError, PointerButton, WindowConfig, WindowEvent};

const CF_UNICODETEXT: u32 = 13;
const ANIM_TIMER_ID: usize = 1;
const JS_TIMER_ID: usize = 2;
const WM_APP_WAKE: u32 = WM_APP + 1;

static REGISTER_CLASS: Once = Once::new();
const CLASS_NAME: &[u16] = &[
    b'A' as u16,
    b'p' as u16,
    b'u' as u16,
    b's' as u16,
    b'W' as u16,
    b'i' as u16,
    b'n' as u16,
    b'd' as u16,
    b'o' as u16,
    b'w' as u16,
    0,
];

fn last_error(op: &'static str) -> PlatformError {
    // SAFETY: `GetLastError` has no preconditions.
    let code = unsafe { GetLastError() };
    PlatformError::OsError { op, code }
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn shell_execute(
    hwnd: HWND,
    verb: Option<&str>,
    file: &str,
    params: Option<&str>,
    op: &'static str,
) -> Result<(), PlatformError> {
    let verb = verb.map(to_wide);
    let file = to_wide(file);
    let params = params.map(to_wide);
    // SAFETY: All pointers are null-terminated UTF-16 buffers live for the call; `ShellExecuteW`
    // returns a value > 32 on success.
    let result = unsafe {
        ShellExecuteW(
            hwnd,
            verb.as_ref().map_or(null(), |v| v.as_ptr()),
            file.as_ptr(),
            params.as_ref().map_or(null(), |p| p.as_ptr()),
            null(),
            SW_SHOWNORMAL,
        )
    };
    if result as isize <= 32 {
        return Err(PlatformError::OsError { op, code: result as usize as u32 });
    }
    Ok(())
}

struct ComScope {
    uninitialize: bool,
}

impl ComScope {
    fn new() -> Self {
        // SAFETY: `CoInitializeEx` accepts a null reserved pointer; S_FALSE means this thread was
        // already initialized and still requires a matching `CoUninitialize`.
        let hr = unsafe { CoInitializeEx(null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32) };
        Self { uninitialize: hr >= 0 }
    }
}

impl Drop for ComScope {
    fn drop(&mut self) {
        if self.uninitialize {
            // SAFETY: Balances the successful `CoInitializeEx` in `ComScope::new`.
            unsafe {
                CoUninitialize();
            }
        }
    }
}

fn file_dialog(owner: HWND, title: &str, default_name: &str, save: bool) -> Option<String> {
    let _com = ComScope::new();
    let mut buffer = vec![0u16; 32 * 1024];
    let initial: Vec<u16> = default_name.encode_utf16().collect();
    let copy_len = initial.len().min(buffer.len() - 1);
    buffer[..copy_len].copy_from_slice(&initial[..copy_len]);
    let title = to_wide(title);
    // SAFETY: `OPENFILENAMEW` is a plain C struct whose all-zero state is valid before fields are
    // assigned below.
    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = owner;
    ofn.lpstrFile = buffer.as_mut_ptr();
    ofn.nMaxFile = buffer.len() as u32;
    ofn.lpstrTitle = title.as_ptr();
    ofn.Flags = OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST;
    ofn.Flags |= if save { OFN_OVERWRITEPROMPT } else { OFN_FILEMUSTEXIST };
    // SAFETY: `ofn` is fully initialized; every pointer field references a local buffer that
    // outlives the synchronous modal call.
    let ok = unsafe {
        if save {
            GetSaveFileNameW(&mut ofn)
        } else {
            GetOpenFileNameW(&mut ofn)
        }
    };
    if ok == 0 {
        return None;
    }
    let len = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    String::from_utf16(&buffer[..len]).ok()
}

pub fn system_theme_is_dark() -> bool {
    let value = registry_dword(
        HKEY_CURRENT_USER,
        "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize",
        "AppsUseLightTheme",
    );
    value == Some(0)
}

fn registry_dword(root: HKEY, subkey: &str, value: &str) -> Option<u32> {
    let subkey = to_wide(subkey);
    let value = to_wide(value);
    let mut data: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    // SAFETY: `subkey`/`value` are null-terminated UTF-16; `data`/`size` describe a writable u32.
    let status = unsafe {
        RegGetValueW(
            root,
            subkey.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            &mut data as *mut u32 as *mut core::ffi::c_void,
            &mut size,
        )
    };
    if status != ERROR_SUCCESS || size != std::mem::size_of::<u32>() as u32 {
        return None;
    }
    Some(data)
}

fn query_client_size(hwnd: HWND) -> PhysicalSize {
    let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: `hwnd` is a valid window handle and `rect` is writable.
    let ok = unsafe { GetClientRect(hwnd, &mut rect) };
    if ok == 0 {
        return PhysicalSize::default();
    }
    PhysicalSize { width: (rect.right - rect.left).max(0) as u32, height: (rect.bottom - rect.top).max(0) as u32 }
}

fn query_scale_factor(hwnd: HWND) -> ScaleFactor {
    // SAFETY: `hwnd` is a valid window handle.
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi == 0 {
        ScaleFactor(1.0)
    } else {
        ScaleFactor(dpi as f32 / 96.0)
    }
}

type CallbackInvoke = unsafe fn(*mut (), &WindowHandle, WindowEvent) -> ControlFlow;

struct WindowState {
    handle: WindowHandle,
    callback: RefCell<Option<*mut ()>>,
    callback_invoke: Cell<Option<CallbackInvoke>>,
    in_callback: Cell<bool>,
    pending: RefCell<VecDeque<WindowEvent>>,
    exited: Cell<bool>,
}

#[derive(Clone)]
pub struct WindowWaker {
    hwnd: isize,
}

impl WindowWaker {
    pub fn wake(&self) {
        if self.hwnd != 0 {
            // SAFETY: `PostMessageW` is thread-safe and ignores stale/destroyed HWNDs harmlessly.
            unsafe {
                PostMessageW(self.hwnd as HWND, WM_APP_WAKE, 0, 0);
            }
        }
    }
}

pub struct WindowHandle {
    hinstance: HINSTANCE,
    hwnd: HWND,
    physical: Cell<PhysicalSize>,
    scale: Cell<ScaleFactor>,
    cursor: Cell<CursorKind>,
    anim_timer_active: Cell<bool>,
}

impl WindowHandle {
    pub fn raw_handle(&self) -> RawWindowHandle {
        RawWindowHandle::Win32(Win32WindowHandle { hinstance: self.hinstance, hwnd: self.hwnd })
    }

    pub fn physical_size(&self) -> PhysicalSize {
        self.physical.get()
    }

    pub fn scale_factor(&self) -> ScaleFactor {
        self.scale.get()
    }

    pub fn request_redraw(&self) {
        // SAFETY: `self.hwnd` is a valid window handle owned by this thread.
        unsafe {
            InvalidateRect(self.hwnd, null(), 0);
        }
    }

    /// Requests closure through the `CloseRequested` event; return `ControlFlow::Exit` from the
    /// event handler to end the message loop.
    pub fn close(&self) {
        // SAFETY: `self.hwnd` is live for the lifetime of this handle.
        unsafe {
            PostMessageW(self.hwnd, WM_CLOSE, 0, 0);
        }
    }

    pub fn minimize(&self) {
        // SAFETY: `self.hwnd` is a live window owned by this thread.
        unsafe {
            ShowWindow(self.hwnd, SW_MINIMIZE);
        }
    }

    pub fn maximize(&self) {
        // SAFETY: `self.hwnd` is a live window owned by this thread.
        unsafe {
            ShowWindow(self.hwnd, SW_MAXIMIZE);
        }
    }

    pub fn restore(&self) {
        // SAFETY: `self.hwnd` is a live window owned by this thread.
        unsafe {
            ShowWindow(self.hwnd, SW_RESTORE);
        }
    }

    pub fn toggle_maximize(&self) {
        if self.is_maximized() {
            self.restore();
        } else {
            self.maximize();
        }
    }

    pub fn is_maximized(&self) -> bool {
        // SAFETY: `IsZoomed` queries a live window handle.
        unsafe { IsZoomed(self.hwnd) != 0 }
    }

    pub fn set_title(&self, title: &str) {
        let wide = to_wide(title);
        // SAFETY: `self.hwnd` is live and `wide` is null-terminated UTF-16.
        unsafe {
            SetWindowTextW(self.hwnd, wide.as_ptr());
        }
    }

    /// Enters the system move loop for custom title bars; call from a pointer-down handler on the
    /// drag region.
    pub fn start_drag(&self) {
        // SAFETY: `ReleaseCapture` releases this thread's capture; `WM_NCLBUTTONDOWN` with
        // `HTCAPTION` enters the system move loop for `self.hwnd`.
        unsafe {
            ReleaseCapture();
            SendMessageW(self.hwnd, WM_NCLBUTTONDOWN, HTCAPTION as WPARAM, 0);
        }
    }

    /// Shows a modal open-file dialog; returns `None` on cancel.
    pub fn open_file_dialog(&self, title: &str) -> Option<String> {
        file_dialog(self.hwnd, title, "", false)
    }

    /// Shows a modal save-file dialog; returns `None` on cancel.
    pub fn save_file_dialog(&self, title: &str, default_name: &str) -> Option<String> {
        file_dialog(self.hwnd, title, default_name, true)
    }

    /// Opens an external URL in the system's registered handler.
    pub fn open_external_url(&self, url: &str) -> Result<(), PlatformError> {
        shell_execute(self.hwnd, Some("open"), url, None, "ShellExecuteW")
    }

    /// Reveals `path` in the system file manager, selecting it when present.
    pub fn reveal_in_folder(&self, path: &str) -> Result<(), PlatformError> {
        let params = format!("/select,\"{}\"", path.replace('"', ""));
        shell_execute(self.hwnd, Some("open"), "explorer.exe", Some(&params), "ShellExecuteW")
    }

    pub fn set_client_size(&self, logical_width: u32, logical_height: u32) {
        let scale = self.scale.get().as_f32();
        let dpi = (scale * 96.0).round() as u32;
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: (logical_width as f32 * scale).round() as i32,
            bottom: (logical_height as f32 * scale).round() as i32,
        };
        // SAFETY: `self.hwnd` is live and `rect` is writable.
        unsafe {
            AdjustWindowRectExForDpi(&mut rect, WS_OVERLAPPEDWINDOW, 0, 0, dpi);
            SetWindowPos(
                self.hwnd,
                null_mut(),
                0,
                0,
                rect.right - rect.left,
                rect.bottom - rect.top,
                SWP_NOZORDER | SWP_NOACTIVATE | 0x0002,
            );
        }
    }

    pub fn waker(&self) -> WindowWaker {
        WindowWaker { hwnd: self.hwnd as isize }
    }

    pub fn present_bgra(&self, width: u32, height: u32, bgra: &[u8]) {
        self.present_bgra_rect(width, height, bgra, (0, 0, width as i32, height as i32));
    }

    pub fn present_bgra_rect(&self, width: u32, height: u32, bgra: &[u8], dirty: (i32, i32, i32, i32)) {
        let expected = (width as usize) * (height as usize) * 4;
        if width == 0 || height == 0 || bgra.len() < expected {
            return;
        }
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [unsafe { std::mem::zeroed() }],
        };
        let client = self.physical.get();
        let dst_w = client.width.max(1) as i32;
        let dst_h = client.height.max(1) as i32;
        let (dx, dy, dw, dh) = dirty;
        let same_size = dst_w == width as i32 && dst_h == height as i32;
        // SAFETY: `self.hwnd` is live; `bgra` has `width * height * 4` bytes matching `bmi`.
        unsafe {
            let hdc = GetDC(self.hwnd);
            if !hdc.is_null() {
                if same_size && dw > 0 && dh > 0 && (dw < dst_w || dh < dst_h) {
                    let x = dx.clamp(0, dst_w);
                    let y = dy.clamp(0, dst_h);
                    let w = dw.min(dst_w - x);
                    let h = dh.min(dst_h - y);
                    if w > 0 && h > 0 {
                        // Win32 StretchDIBits measures ySrc from the bottom of the DIB even when biHeight < 0.
                        let y_src = height as i32 - (y + h);
                        StretchDIBits(
                            hdc,
                            x,
                            y,
                            w,
                            h,
                            x,
                            y_src,
                            w,
                            h,
                            bgra.as_ptr() as *const core::ffi::c_void,
                            &bmi,
                            DIB_RGB_COLORS,
                            SRCCOPY,
                        );
                    }
                } else {
                    StretchDIBits(
                        hdc,
                        0,
                        0,
                        dst_w,
                        dst_h,
                        0,
                        0,
                        width as i32,
                        height as i32,
                        bgra.as_ptr() as *const core::ffi::c_void,
                        &bmi,
                        DIB_RGB_COLORS,
                        SRCCOPY,
                    );
                }
                ReleaseDC(self.hwnd, hdc);
            }
        }
    }

    pub fn set_cursor(&self, cursor: CursorKind) {
        if self.cursor.get() == cursor {
            return;
        }
        self.cursor.set(cursor);
        self.apply_cursor_now(cursor);
    }

    pub fn set_animation_active(&self, active: bool) {
        if self.anim_timer_active.get() == active {
            return;
        }
        self.anim_timer_active.set(active);
        // SAFETY: `self.hwnd` is live on this thread; timer ID 1 drives active animations only.
        unsafe {
            if active {
                SetTimer(self.hwnd, ANIM_TIMER_ID, 16, None);
            } else {
                KillTimer(self.hwnd, ANIM_TIMER_ID);
            }
        }
    }

    pub fn schedule_wakeup(&self, delay_ms: Option<u32>) {
        // SAFETY: `self.hwnd` is live on this thread; timer ID 2 is a one-shot wakeup for JS timers.
        unsafe {
            match delay_ms {
                Some(ms) => {
                    SetTimer(self.hwnd, JS_TIMER_ID, ms.max(1), None);
                }
                None => {
                    KillTimer(self.hwnd, JS_TIMER_ID);
                }
            }
        }
    }

    fn apply_cursor_now(&self, cursor: CursorKind) {
        let id = match cursor {
            CursorKind::Default => IDC_ARROW,
            CursorKind::Pointer => IDC_HAND,
            CursorKind::Text => IDC_IBEAM,
        };
        // SAFETY: Standard Win32 system cursor resource IDs.
        unsafe {
            let hcur = LoadCursorW(null_mut(), id);
            if !hcur.is_null() {
                SetCursor(hcur);
            }
        }
    }

    pub fn get_clipboard_text(&self) -> Option<String> {
        // SAFETY: Opening and reading `CF_UNICODETEXT` from the Win32 clipboard.
        unsafe {
            if OpenClipboard(self.hwnd) == 0 {
                return None;
            }
            let handle = GetClipboardData(CF_UNICODETEXT);
            let result = if !handle.is_null() {
                let ptr = GlobalLock(handle) as *const u16;
                if !ptr.is_null() {
                    let mut len = 0usize;
                    while *ptr.add(len) != 0 {
                        len += 1;
                    }
                    let slice = std::slice::from_raw_parts(ptr, len);
                    let text = String::from_utf16_lossy(slice);
                    GlobalUnlock(handle);
                    Some(text)
                } else {
                    None
                }
            } else {
                None
            };
            CloseClipboard();
            result
        }
    }

    pub fn set_clipboard_text(&self, text: &str) {
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let byte_len = wide.len() * 2;
        // SAFETY: Writing null-terminated UTF-16 text into a `GMEM_MOVEABLE` block for Win32 clipboard.
        unsafe {
            if OpenClipboard(self.hwnd) == 0 {
                return;
            }
            EmptyClipboard();
            let hmem = GlobalAlloc(GMEM_MOVEABLE, byte_len);
            if !hmem.is_null() {
                let ptr = GlobalLock(hmem) as *mut u16;
                if !ptr.is_null() {
                    std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
                    GlobalUnlock(hmem);
                    SetClipboardData(CF_UNICODETEXT, hmem);
                }
            }
            CloseClipboard();
        }
    }
}

pub struct Window {
    state: Box<WindowState>,
}

impl Window {
    pub fn create(config: WindowConfig) -> Result<Self, PlatformError> {
        // SAFETY: Setting Per-Monitor V2 DPI awareness before window creation; failing if already
        // set by manifest or prior call is harmless.
        unsafe {
            SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }

        // SAFETY: `null()` requests the handle of the current executable module.
        let hinstance = unsafe { GetModuleHandleW(null()) };
        if hinstance.is_null() {
            return Err(last_error("GetModuleHandleW"));
        }

        let mut register_err: Option<PlatformError> = None;
        REGISTER_CLASS.call_once(|| {
            // SAFETY: `IDC_ARROW` is a standard Win32 cursor resource.
            let cursor = unsafe { LoadCursorW(null_mut(), IDC_ARROW) };
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinstance,
                hIcon: null_mut(),
                hCursor: cursor,
                hbrBackground: null_mut(),
                lpszMenuName: null(),
                lpszClassName: CLASS_NAME.as_ptr(),
                hIconSm: null_mut(),
            };
            // SAFETY: `wc` is fully initialized with valid static `CLASS_NAME`.
            if unsafe { RegisterClassExW(&wc) } == 0 {
                register_err = Some(last_error("RegisterClassExW"));
            }
        });
        if let Some(err) = register_err {
            return Err(err);
        }

        let title = to_wide(&config.title);
        // SAFETY: Class `CLASS_NAME` was registered above and `title` is null-terminated UTF-16.
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                CLASS_NAME.as_ptr(),
                title.as_ptr(),
                WS_OVERLAPPEDWINDOW,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                config.width as i32,
                config.height as i32,
                null_mut(),
                null_mut(),
                hinstance,
                null(),
            )
        };
        if hwnd.is_null() {
            return Err(last_error("CreateWindowExW"));
        }

        let scale = query_scale_factor(hwnd);
        let dpi = (scale.as_f32() * 96.0).round() as u32;
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: (config.width as f32 * scale.as_f32()).round() as i32,
            bottom: (config.height as f32 * scale.as_f32()).round() as i32,
        };
        // SAFETY: `rect` is writable and `dpi` was queried from `hwnd`.
        unsafe {
            AdjustWindowRectExForDpi(&mut rect, WS_OVERLAPPEDWINDOW, 0, 0, dpi);
            SetWindowPos(
                hwnd,
                null_mut(),
                0,
                0,
                rect.right - rect.left,
                rect.bottom - rect.top,
                SWP_NOZORDER | SWP_NOACTIVATE | 0x0002,
            );
            ShowWindow(hwnd, if config.visible { SW_SHOW } else { SW_HIDE });
        }

        let physical = query_client_size(hwnd);
        let state = Box::new(WindowState {
            handle: WindowHandle {
                hinstance,
                hwnd,
                physical: Cell::new(physical),
                scale: Cell::new(scale),
                cursor: Cell::new(CursorKind::Default),
                anim_timer_active: Cell::new(false),
            },
            callback: RefCell::new(None),
            callback_invoke: Cell::new(None),
            in_callback: Cell::new(false),
            pending: RefCell::new(VecDeque::new()),
            exited: Cell::new(false),
        });

        let state_ptr = &*state as *const WindowState as isize;
        // SAFETY: `state` is heap-allocated via `Box`, stays pinned until `Window::drop`, and
        // `GWLP_USERDATA` is cleared before `DestroyWindow`.
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr);
        }

        Ok(Self { state })
    }

    pub fn raw_handle(&self) -> RawWindowHandle {
        self.state.handle.raw_handle()
    }

    pub fn physical_size(&self) -> PhysicalSize {
        self.state.handle.physical_size()
    }

    pub fn scale_factor(&self) -> ScaleFactor {
        self.state.handle.scale_factor()
    }

    pub fn request_redraw(&self) {
        self.state.handle.request_redraw();
    }

    pub fn waker(&self) -> WindowWaker {
        self.state.handle.waker()
    }

    pub fn set_client_size(&self, logical_width: u32, logical_height: u32) {
        self.state.handle.set_client_size(logical_width, logical_height);
    }

    pub fn close(&self) {
        self.state.handle.close();
    }

    pub fn minimize(&self) {
        self.state.handle.minimize();
    }

    pub fn maximize(&self) {
        self.state.handle.maximize();
    }

    pub fn restore(&self) {
        self.state.handle.restore();
    }

    pub fn toggle_maximize(&self) {
        self.state.handle.toggle_maximize();
    }

    pub fn is_maximized(&self) -> bool {
        self.state.handle.is_maximized()
    }

    pub fn set_title(&self, title: &str) {
        self.state.handle.set_title(title);
    }

    pub fn start_drag(&self) {
        self.state.handle.start_drag();
    }

    pub fn open_file_dialog(&self, title: &str) -> Option<String> {
        self.state.handle.open_file_dialog(title)
    }

    pub fn save_file_dialog(&self, title: &str, default_name: &str) -> Option<String> {
        self.state.handle.save_file_dialog(title, default_name)
    }

    pub fn open_external_url(&self, url: &str) -> Result<(), PlatformError> {
        self.state.handle.open_external_url(url)
    }

    pub fn reveal_in_folder(&self, path: &str) -> Result<(), PlatformError> {
        self.state.handle.reveal_in_folder(path)
    }

    pub fn run<F>(mut self, mut handler: F)
    where
        F: FnMut(&WindowHandle, WindowEvent) -> ControlFlow,
    {
        self.with_callback(&mut handler, || {
            let mut msg: MSG = unsafe { std::mem::zeroed() };
            // SAFETY: `GetMessageW` blocks until a message arrives for this thread's queue.
            while unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } > 0 {
                // SAFETY: `msg` was populated by `GetMessageW`.
                unsafe {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        });
    }

    pub fn pump_pending<F>(&mut self, handler: &mut F) -> bool
    where
        F: FnMut(&WindowHandle, WindowEvent) -> ControlFlow,
    {
        let mut keep_running = true;
        self.with_callback(handler, || {
            let mut msg: MSG = unsafe { std::mem::zeroed() };
            // SAFETY: Non-blocking message drain for this thread's queue.
            while unsafe { PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) } != 0 {
                if msg.message == WM_QUIT {
                    keep_running = false;
                    break;
                }
                // SAFETY: `msg` was populated by `PeekMessageW`.
                unsafe {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        });
        keep_running && !self.state.exited.get()
    }

    fn with_callback<F, R>(&mut self, handler: &mut F, body: impl FnOnce() -> R) -> R
    where
        F: FnMut(&WindowHandle, WindowEvent) -> ControlFlow,
    {
        unsafe fn trampoline<F>(data: *mut (), handle: &WindowHandle, event: WindowEvent) -> ControlFlow
        where
            F: FnMut(&WindowHandle, WindowEvent) -> ControlFlow,
        {
            // SAFETY: `data` points to `handler` which outlives `with_callback`.
            let f = unsafe { &mut *(data as *mut F) };
            f(handle, event)
        }

        let prev_ptr = self.state.callback.replace(Some(handler as *mut F as *mut ()));
        let prev_fn = self.state.callback_invoke.replace(Some(trampoline::<F>));
        let result = body();
        self.state.callback.replace(prev_ptr);
        self.state.callback_invoke.replace(prev_fn);
        result
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: Detach `GWLP_USERDATA` before destroying the window so `wnd_proc` never
        // dereferences `state` during teardown.
        unsafe {
            SetWindowLongPtrW(self.state.handle.hwnd, GWLP_USERDATA, 0);
            DestroyWindow(self.state.handle.hwnd);
        }
    }
}

fn dispatch_event(state: &WindowState, event: WindowEvent) -> ControlFlow {
    state.pending.borrow_mut().push_back(event);
    if state.in_callback.get() {
        return ControlFlow::Continue;
    }
    let Some(data) = *state.callback.borrow() else {
        state.pending.borrow_mut().clear();
        return ControlFlow::Continue;
    };
    let Some(invoke) = state.callback_invoke.get() else {
        state.pending.borrow_mut().clear();
        return ControlFlow::Continue;
    };
    state.in_callback.set(true);
    let mut last_flow = ControlFlow::Continue;
    loop {
        let next = state.pending.borrow_mut().pop_front();
        let Some(ev) = next else {
            break;
        };
        // SAFETY: `data` and `invoke` were installed by `Window::with_callback` on this thread
        // and `in_callback` prevents reentrant `&mut` aliasing.
        last_flow = unsafe { invoke(data, &state.handle, ev) };
        if last_flow == ControlFlow::Exit {
            state.exited.set(true);
            state.pending.borrow_mut().clear();
            // SAFETY: Posts `WM_QUIT` to exit the message loop.
            unsafe { PostQuitMessage(0) };
            break;
        }
    }
    state.in_callback.set(false);
    last_flow
}

fn pointer_coords(lparam: LPARAM, scale: ScaleFactor) -> (f32, f32) {
    let x = (lparam & 0xFFFF) as i16 as f32 / scale.as_f32().max(0.01);
    let y = ((lparam >> 16) & 0xFFFF) as i16 as f32 / scale.as_f32().max(0.01);
    (x, y)
}

fn read_ime_string(hwnd: HWND, index: u32) -> Option<String> {
    // SAFETY: `hwnd` is live; `ImmGetContext` returns a valid HIMC or null.
    let himc = unsafe { ImmGetContext(hwnd) };
    if himc.is_null() {
        return None;
    }
    // SAFETY: Querying composition string byte length with null buffer.
    let byte_len = unsafe { ImmGetCompositionStringW(himc, index, null_mut(), 0) };
    let result = if byte_len > 0 {
        let u16_len = (byte_len as usize) / 2;
        let mut buf = vec![0u16; u16_len];
        // SAFETY: `buf` has `byte_len` bytes of writable space.
        let written = unsafe {
            ImmGetCompositionStringW(himc, index, buf.as_mut_ptr() as *mut core::ffi::c_void, byte_len as u32)
        };
        if written > 0 {
            Some(String::from_utf16_lossy(&buf[..(written as usize) / 2]))
        } else {
            None
        }
    } else {
        None
    };
    // SAFETY: Releasing the HIMC acquired from `ImmGetContext`.
    unsafe { ImmReleaseContext(hwnd, himc) };
    result
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: `GWLP_USERDATA` is either 0 or a live `*const WindowState` cleared in `Window::drop`.
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const WindowState;
    if ptr.is_null() {
        // SAFETY: Forwarding unhandled messages to `DefWindowProcW`.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    // SAFETY: `ptr` is non-null and valid on the window's owning thread.
    let state = unsafe { &*ptr };

    match msg {
        WM_ERASEBKGND => 1,
        WM_APP_WAKE => {
            dispatch_event(state, WindowEvent::TimerTick);
            0
        }
        WM_TIMER => {
            if wparam == ANIM_TIMER_ID {
                state.handle.request_redraw();
            } else if wparam == JS_TIMER_ID {
                // SAFETY: Cancel one-shot JS wakeup timer before dispatching so idle windows have 0 wakeups.
                unsafe {
                    KillTimer(hwnd, JS_TIMER_ID);
                }
                dispatch_event(state, WindowEvent::TimerTick);
            }
            0
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = unsafe { std::mem::zeroed() };
            // SAFETY: Validating the Win32 update region prevents continuous idle WM_PAINT loops.
            unsafe {
                BeginPaint(hwnd, &mut ps);
                EndPaint(hwnd, &ps);
            }
            dispatch_event(state, WindowEvent::RedrawRequested);
            0
        }
        WM_SIZE => {
            let physical = PhysicalSize { width: (lparam & 0xFFFF) as u32, height: ((lparam >> 16) & 0xFFFF) as u32 };
            let scale = state.handle.scale.get();
            state.handle.physical.set(physical);
            dispatch_event(state, WindowEvent::Resized { physical, scale });
            // SAFETY: Request and flush repaint immediately so live resize does not starve WM_PAINT.
            unsafe {
                InvalidateRect(hwnd, null(), 0);
                if !state.in_callback.get() {
                    UpdateWindow(hwnd);
                }
            }
            0
        }
        WM_DPICHANGED => {
            let dpi = ((wparam >> 16) & 0xFFFF) as u32;
            let scale = ScaleFactor(if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 });
            state.handle.scale.set(scale);
            // SAFETY: Win32 guarantees `lparam` points to a valid suggested `RECT` for `WM_DPICHANGED`.
            let suggested = unsafe { &*(lparam as *const RECT) };
            // SAFETY: Repositioning window to the OS-suggested DPI rect.
            unsafe {
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    suggested.left,
                    suggested.top,
                    suggested.right - suggested.left,
                    suggested.bottom - suggested.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            let physical = query_client_size(hwnd);
            state.handle.physical.set(physical);
            dispatch_event(state, WindowEvent::ScaleFactorChanged { physical, scale });
            // SAFETY: Request and flush repaint at the new DPI scale.
            unsafe {
                InvalidateRect(hwnd, null(), 0);
                if !state.in_callback.get() {
                    UpdateWindow(hwnd);
                }
            }
            0
        }
        WM_MOUSEMOVE => {
            let (x, y) = pointer_coords(lparam, state.handle.scale.get());
            dispatch_event(state, WindowEvent::PointerMoved { x, y });
            0
        }
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_MBUTTONDOWN | WM_MBUTTONUP => {
            let (button, btn_state) = match msg {
                WM_LBUTTONDOWN => (PointerButton::Primary, ButtonState::Pressed),
                WM_LBUTTONUP => (PointerButton::Primary, ButtonState::Released),
                WM_RBUTTONDOWN => (PointerButton::Secondary, ButtonState::Pressed),
                WM_RBUTTONUP => (PointerButton::Secondary, ButtonState::Released),
                WM_MBUTTONDOWN => (PointerButton::Middle, ButtonState::Pressed),
                WM_MBUTTONUP => (PointerButton::Middle, ButtonState::Released),
                _ => unreachable!(),
            };
            let (x, y) = pointer_coords(lparam, state.handle.scale.get());
            // SAFETY: `hwnd` is live; capture keeps drag moves and release delivered outside the client area.
            unsafe {
                if btn_state == ButtonState::Pressed {
                    SetCapture(hwnd);
                } else {
                    ReleaseCapture();
                }
            }
            dispatch_event(state, WindowEvent::PointerButton { button, state: btn_state, x, y });
            0
        }
        WM_CAPTURECHANGED => {
            if lparam as HWND != hwnd {
                dispatch_event(
                    state,
                    WindowEvent::PointerButton {
                        button: PointerButton::Primary,
                        state: ButtonState::Released,
                        x: 0.0,
                        y: 0.0,
                    },
                );
            }
            0
        }
        WM_MOUSEWHEEL => {
            let mut pt = POINT { x: (lparam & 0xFFFF) as i16 as i32, y: ((lparam >> 16) & 0xFFFF) as i16 as i32 };
            // SAFETY: `hwnd` is live and `pt` is writable.
            unsafe { ScreenToClient(hwnd, &mut pt) };
            let scale = state.handle.scale.get().as_f32().max(0.01);
            let raw_delta = ((wparam >> 16) & 0xFFFF) as i16 as f32;
            let delta_y = -(raw_delta / 120.0) * 36.0;
            dispatch_event(
                state,
                WindowEvent::PointerWheel { x: pt.x as f32 / scale, y: pt.y as f32 / scale, delta_y },
            );
            0
        }
        WM_SETCURSOR => {
            if (lparam & 0xFFFF) as u32 == 1 {
                state.handle.apply_cursor_now(state.handle.cursor.get());
                return 1;
            }
            // SAFETY: Non-client hit-test areas fall back to default resize cursors.
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_KEYDOWN => {
            // SAFETY: `GetKeyState` queries current thread's virtual key state.
            let ctrl = (unsafe { GetKeyState(VK_CONTROL as i32) } as u16 & 0x8000) != 0;
            // SAFETY: `GetKeyState` queries current thread's virtual key state.
            let shift = (unsafe { GetKeyState(VK_SHIFT as i32) } as u16 & 0x8000) != 0;
            let key = if ctrl {
                match wparam as u32 {
                    0x41 => Some(Key::SelectAll),
                    0x43 => Some(Key::Copy),
                    0x58 => Some(Key::Cut),
                    0x56 => Some(Key::Paste),
                    0x5A if shift => Some(Key::Redo),
                    0x5A => Some(Key::Undo),
                    0x59 => Some(Key::Redo),
                    _ => None,
                }
            } else {
                match wparam as u16 {
                    VK_BACK => Some(Key::Backspace),
                    VK_DELETE => Some(Key::Delete),
                    VK_RETURN if shift => Some(Key::InsertNewline),
                    VK_RETURN => Some(Key::Enter),
                    VK_LEFT => Some(Key::Left),
                    VK_RIGHT => Some(Key::Right),
                    VK_UP => Some(Key::Up),
                    VK_DOWN => Some(Key::Down),
                    VK_HOME => Some(Key::Home),
                    VK_END => Some(Key::End),
                    VK_ESCAPE => Some(Key::Escape),
                    VK_TAB if shift => Some(Key::ShiftTab),
                    VK_TAB => Some(Key::Tab),
                    _ => None,
                }
            };
            if let Some(k) = key {
                dispatch_event(state, WindowEvent::KeyDown(k));
                return 0;
            }
            // SAFETY: Forwarding unhandled key messages to `DefWindowProcW`.
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_CHAR => {
            let code = wparam as u32;
            if code >= 0x20 && code != 0x7F {
                if let Some(ch) = char::from_u32(code) {
                    dispatch_event(state, WindowEvent::TextInput(ch.to_string()));
                }
            }
            0
        }
        WM_IME_COMPOSITION => {
            let flags = lparam as u32;
            if (flags & GCS_RESULTSTR) != 0 {
                if let Some(text) = read_ime_string(hwnd, GCS_RESULTSTR) {
                    dispatch_event(state, WindowEvent::ImeComposition { text, committed: true });
                }
                return 0;
            }
            if (flags & GCS_COMPSTR) != 0 {
                let text = read_ime_string(hwnd, GCS_COMPSTR).unwrap_or_default();
                dispatch_event(state, WindowEvent::ImeComposition { text, committed: false });
                return 0;
            }
            // SAFETY: Forwarding other IME composition flags to `DefWindowProcW`.
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_IME_ENDCOMPOSITION => {
            dispatch_event(state, WindowEvent::ImeComposition { text: String::new(), committed: false });
            // SAFETY: Forwarding `WM_IME_ENDCOMPOSITION` to `DefWindowProcW`.
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_CLOSE => {
            dispatch_event(state, WindowEvent::CloseRequested);
            0
        }
        _ => {
            // SAFETY: Forwarding unhandled messages to `DefWindowProcW`.
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
    }
}

#[cfg(all(test, feature = "vulkan"))]
mod tests {
    use super::*;
    use std::time::Duration;

    use apus_gpu::vulkan::{PresentOutcome, VulkanContext};
    use apus_gpu::{GpuFrame, GpuQuad, Rect};

    #[test]
    fn win32_window_renders_vulkan_resizes_and_idles_with_zero_frames() {
        let mut window =
            Window::create(WindowConfig { title: "apus-platform-test".into(), width: 320, height: 240, visible: true })
                .expect("create Win32 window");

        let mut vk = match VulkanContext::new(true) {
            Ok(c) => c,
            Err(apus_gpu::vulkan::VulkanError::Loader(_) | apus_gpu::vulkan::VulkanError::NoSuitableDevice)
                if std::env::var("APUS_REQUIRE_GPU").is_err() =>
            {
                eprintln!("skipping Win32 Vulkan window test: no Vulkan 1.3+ device available");
                return;
            }
            Err(err) => panic!("Vulkan 1.3+ with Win32 surface required: {err}"),
        };
        let mut target =
            vk.create_window_target(window.raw_handle(), window.physical_size()).expect("create Vulkan WindowTarget");

        let redraws = Cell::new(0u32);
        let resizes = Cell::new(0u32);
        let resize_requested = Cell::new(false);

        let mut handle_event = |wh: &WindowHandle, ev: WindowEvent| -> ControlFlow {
            match ev {
                WindowEvent::Resized { physical, .. } | WindowEvent::ScaleFactorChanged { physical, .. } => {
                    resizes.set(resizes.get() + 1);
                    target.resize(physical);
                }
                WindowEvent::RedrawRequested => {
                    redraws.set(redraws.get() + 1);
                    let scale = wh.scale_factor();
                    let phys = wh.physical_size();
                    let quads =
                        [GpuQuad::solid_rect(Rect { x: 16.0, y: 16.0, w: 120.0, h: 64.0 }, [59, 130, 246, 255], 8.0)];
                    let outcome = vk
                        .render_window(
                            &mut target,
                            &GpuFrame {
                                clear: [236, 238, 242, 255],
                                viewport_width: scale.logical_width(phys),
                                viewport_height: scale.logical_height(phys),
                                quads: &quads,
                                atlas: None,
                            },
                        )
                        .expect("render_window");
                    assert_eq!(outcome, PresentOutcome::Presented);
                    if resize_requested.replace(false) {
                        wh.set_client_size(480, 360);
                    }
                }
                WindowEvent::CloseRequested => return ControlFlow::Exit,
                WindowEvent::PointerMoved { .. }
                | WindowEvent::PointerButton { .. }
                | WindowEvent::PointerWheel { .. }
                | WindowEvent::KeyDown(_)
                | WindowEvent::TextInput(_)
                | WindowEvent::ImeComposition { .. }
                | WindowEvent::TimerTick => {}
            }
            ControlFlow::Continue
        };

        window.request_redraw();
        window.pump_pending(&mut handle_event);
        assert!(redraws.get() >= 1, "expected initial redraw");

        let after_initial = redraws.get();
        std::thread::sleep(Duration::from_millis(100));
        window.pump_pending(&mut handle_event);
        assert_eq!(redraws.get(), after_initial, "idle window must not emit extra redraws");

        resize_requested.set(true);
        window.request_redraw();
        window.pump_pending(&mut handle_event);
        window.pump_pending(&mut handle_event);
        assert!(resizes.get() >= 1, "expected resize event");
        assert!(redraws.get() > after_initial + 1, "expected redraw after resize");

        let after_resize = redraws.get();
        std::thread::sleep(Duration::from_millis(100));
        window.pump_pending(&mut handle_event);
        assert_eq!(redraws.get(), after_resize, "idle window after resize must not emit extra redraws");
    }

    #[test]
    fn win32_window_software_present_wakeup_and_idle_zero_frames() {
        let mut window =
            Window::create(WindowConfig { title: "apus-software-test".into(), width: 240, height: 180, visible: true })
                .expect("create Win32 window");

        let redraws = Cell::new(0u32);
        let timer_ticks = Cell::new(0u32);
        let mut handle_event = |wh: &WindowHandle, ev: WindowEvent| -> ControlFlow {
            match ev {
                WindowEvent::RedrawRequested => {
                    let phys = wh.physical_size();
                    if phys.width > 0 && phys.height > 0 {
                        let px = vec![0x22u8; (phys.width * phys.height * 4) as usize];
                        wh.present_bgra(phys.width, phys.height, &px);
                    }
                    redraws.set(redraws.get() + 1);
                }
                WindowEvent::TimerTick => {
                    timer_ticks.set(timer_ticks.get() + 1);
                }
                WindowEvent::CloseRequested => return ControlFlow::Exit,
                _ => {}
            }
            ControlFlow::Continue
        };

        window.request_redraw();
        window.pump_pending(&mut handle_event);
        assert!(redraws.get() >= 1);

        let after_initial = redraws.get();
        window.state.handle.schedule_wakeup(Some(15));
        std::thread::sleep(Duration::from_millis(40));
        window.pump_pending(&mut handle_event);
        assert!(timer_ticks.get() >= 1, "expected TimerTick from schedule_wakeup");

        let after_wakeup = redraws.get();
        std::thread::sleep(Duration::from_millis(80));
        window.pump_pending(&mut handle_event);
        assert_eq!(redraws.get(), after_wakeup);
        assert_eq!(redraws.get(), after_initial);
    }
}

#[cfg(test)]
mod host_tests {
    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowTextW, IsIconic};

    #[test]
    fn system_theme_is_dark_reads_registry_without_panic() {
        let first = system_theme_is_dark();
        let second = system_theme_is_dark();
        assert_eq!(first, second);
    }

    #[test]
    fn win32_window_controls_update_title_state_and_emit_close_requested() {
        let mut window =
            Window::create(WindowConfig { title: "apus-controls-test".into(), width: 200, height: 150, visible: true })
                .expect("create Win32 window");
        let handle = &window.state.handle;

        handle.set_title("apus-controls-renamed");
        let mut title_buf = [0u16; 64];
        // SAFETY: `handle.hwnd` is live and `title_buf` is writable for its full length.
        let title_len = unsafe { GetWindowTextW(handle.hwnd, title_buf.as_mut_ptr(), title_buf.len() as i32) };
        assert_eq!(String::from_utf16_lossy(&title_buf[..title_len as usize]), "apus-controls-renamed");

        assert!(!handle.is_maximized());
        handle.maximize();
        assert!(handle.is_maximized());
        handle.toggle_maximize();
        assert!(!handle.is_maximized());
        handle.toggle_maximize();
        assert!(handle.is_maximized());
        handle.restore();
        assert!(!handle.is_maximized());

        handle.minimize();
        // SAFETY: `handle.hwnd` is live.
        assert!(unsafe { IsIconic(handle.hwnd) } != 0);
        handle.restore();
        // SAFETY: `handle.hwnd` is live.
        assert!(unsafe { IsIconic(handle.hwnd) } == 0);

        let closed = Cell::new(false);
        let mut handler = |_wh: &WindowHandle, ev: WindowEvent| -> ControlFlow {
            if let WindowEvent::CloseRequested = ev {
                closed.set(true);
                return ControlFlow::Exit;
            }
            ControlFlow::Continue
        };
        window.request_redraw();
        window.pump_pending(&mut handler);
        window.state.handle.close();
        window.pump_pending(&mut handler);
        assert!(closed.get());
    }
}
