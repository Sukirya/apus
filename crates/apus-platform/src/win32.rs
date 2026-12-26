mod accessibility;
mod ime;
mod preferences;
pub(crate) mod uia;

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ptr::{null, null_mut};
use std::sync::Once;

use apus_gpu::{PhysicalSize, ScaleFactor};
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
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForWindow, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Input::Ime::{ImmGetCompositionStringW, ImmGetContext, ImmReleaseContext};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_BACK, VK_CONTROL,
    VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect, GetMessageW, GetWindowLongPtrW,
    IsZoomed, KillTimer, LoadCursorW, PeekMessageW, PostMessageW, PostQuitMessage, RegisterClassExW, SendMessageW,
    SetCursor, SetTimer, SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow, TranslateMessage, CS_HREDRAW,
    CS_VREDRAW, CW_USEDEFAULT, GWLP_USERDATA, HTCAPTION, IDC_ARROW, IDC_HAND, IDC_IBEAM, MSG, PM_REMOVE,
    SWP_NOACTIVATE, SWP_NOZORDER, SW_HIDE, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, SW_SHOW, SW_SHOWNORMAL, WM_APP,
    WM_CAPTURECHANGED, WM_CHAR, WM_CLOSE, WM_DPICHANGED, WM_ERASEBKGND, WM_IME_COMPOSITION, WM_IME_ENDCOMPOSITION,
    WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_NCLBUTTONDOWN, WM_PAINT, WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETCURSOR, WM_SIZE, WM_TIMER, WNDCLASSEXW,
    WS_OVERLAPPEDWINDOW,
};

use crate::{
    ButtonState, ControlFlow, CursorKind, Key, PlatformError, PointerButton, RawWindowHandle, Win32WindowHandle,
    WindowConfig, WindowEvent,
};

const CF_UNICODETEXT: u32 = 13;
const ANIM_TIMER_ID: usize = 1;
const JS_TIMER_ID: usize = 2;
const WM_APP_WAKE: u32 = WM_APP + 1;
const SWP_NOSIZE_DEFERRED: u32 = 0x0002;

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
    PlatformError::OsError { op, code: unsafe { GetLastError() } }
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn shell_execute(hwnd: HWND, file: &str, params: Option<&str>, op: &'static str) -> Result<(), PlatformError> {
    let (verb, file, params) = (to_wide("open"), to_wide(file), params.map(to_wide));
    let params_ptr = params.as_deref().map_or(null(), |p| p.as_ptr());
    // SAFETY: All pointers are null-terminated UTF-16 buffers live for the call; `ShellExecuteW`
    // returns a value > 32 on success.
    let result = unsafe { ShellExecuteW(hwnd, verb.as_ptr(), file.as_ptr(), params_ptr, null(), SW_SHOWNORMAL) };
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
            unsafe { CoUninitialize() };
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
    let (subkey, value) = (to_wide(subkey), to_wide(value));
    let (mut data, mut size) = (0u32, std::mem::size_of::<u32>() as u32);
    // SAFETY: `subkey`/`value` are null-terminated UTF-16; `data`/`size` describe a writable u32.
    let status = unsafe {
        RegGetValueW(
            root,
            subkey.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&mut data as *mut u32).cast(),
            &mut size,
        )
    };
    (status == ERROR_SUCCESS && size == std::mem::size_of::<u32>() as u32).then_some(data)
}

fn query_client_size(hwnd: HWND) -> PhysicalSize {
    let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: `hwnd` is a valid window handle and `rect` is writable.
    if unsafe { GetClientRect(hwnd, &mut rect) } == 0 {
        return PhysicalSize::default();
    }
    PhysicalSize { width: (rect.right - rect.left).max(0) as u32, height: (rect.bottom - rect.top).max(0) as u32 }
}

fn dpi_to_scale(dpi: u32) -> ScaleFactor {
    ScaleFactor(if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 })
}

fn resize_client(hwnd: HWND, scale: ScaleFactor, width: u32, height: u32) {
    let scale_f = scale.as_f32();
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: (width as f32 * scale_f).round() as i32,
        bottom: (height as f32 * scale_f).round() as i32,
    };
    // SAFETY: `hwnd` is live and `rect` is writable.
    unsafe {
        AdjustWindowRectExForDpi(&mut rect, WS_OVERLAPPEDWINDOW, 0, 0, (scale_f * 96.0).round() as u32);
        SetWindowPos(
            hwnd,
            null_mut(),
            0,
            0,
            rect.right - rect.left,
            rect.bottom - rect.top,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSIZE_DEFERRED,
        );
    }
}

fn invalidate_and_flush(hwnd: HWND, in_callback: bool) {
    // SAFETY: Request and flush repaint immediately so live resize does not starve WM_PAINT.
    unsafe {
        InvalidateRect(hwnd, null(), 0);
        if !in_callback {
            UpdateWindow(hwnd);
        }
    }
}

fn userdata_ptr(hwnd: HWND) -> *const WindowState {
    // SAFETY: `GWLP_USERDATA` is either 0 or a live `*const WindowState` cleared in `Window::drop`.
    unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const WindowState }
}

type CallbackInvoke = unsafe fn(*mut (), &WindowHandle, WindowEvent) -> ControlFlow;

struct WindowState {
    high_surrogate: Cell<Option<u16>>,
    handle: WindowHandle,
    callback: RefCell<Option<*mut ()>>,
    callback_invoke: Cell<Option<CallbackInvoke>>,
    in_callback: Cell<bool>,
    pending: RefCell<VecDeque<PendingEvent>>,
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
            unsafe { PostMessageW(self.hwnd as HWND, WM_APP_WAKE, 0, 0) };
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
    accessible_name: RefCell<Option<String>>,
    automation: uia::Automation,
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
        unsafe { InvalidateRect(self.hwnd, null(), 0) };
    }

    /// Requests closure through the `CloseRequested` event; return `ControlFlow::Exit` from the
    /// event handler to end the message loop.
    pub fn close(&self) {
        // SAFETY: `self.hwnd` is live for the lifetime of this handle.
        unsafe { PostMessageW(self.hwnd, WM_CLOSE, 0, 0) };
    }

    fn show(&self, cmd: i32) {
        // SAFETY: `self.hwnd` is a live window owned by this thread.
        unsafe { ShowWindow(self.hwnd, cmd) };
    }

    pub fn minimize(&self) {
        self.show(SW_MINIMIZE);
    }

    pub fn maximize(&self) {
        self.show(SW_MAXIMIZE);
    }

    pub fn restore(&self) {
        self.show(SW_RESTORE);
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
        unsafe { SetWindowTextW(self.hwnd, wide.as_ptr()) };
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
        shell_execute(self.hwnd, url, None, "ShellExecuteW")
    }

    /// Reveals `path` in the system file manager, selecting it when present.
    pub fn reveal_in_folder(&self, path: &str) -> Result<(), PlatformError> {
        let params = format!("/select,\"{}\"", path.replace('"', ""));
        shell_execute(self.hwnd, "explorer.exe", Some(&params), "ShellExecuteW")
    }

    pub fn set_client_size(&self, logical_width: u32, logical_height: u32) {
        resize_client(self.hwnd, self.scale.get(), logical_width, logical_height);
    }

    pub fn waker(&self) -> WindowWaker {
        WindowWaker { hwnd: self.hwnd as isize }
    }

    pub fn present_bgra(&self, width: u32, height: u32, bgra: &[u8]) {
        self.present_bgra_rect(width, height, bgra, (0, 0, width as i32, height as i32));
    }

    pub fn present_bgra_rect(&self, width: u32, height: u32, bgra: &[u8], dirty: (i32, i32, i32, i32)) {
        if width == 0 || height == 0 || bgra.len() < (width as usize) * (height as usize) * 4 {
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
        let (dst_w, dst_h) = (client.width.max(1) as i32, client.height.max(1) as i32);
        let (dx, dy, dw, dh) = dirty;
        let partial = dst_w == width as i32 && dst_h == height as i32 && dw > 0 && dh > 0 && (dw < dst_w || dh < dst_h);
        let (x, y, w, h, sx, sy, sw, sh) = if partial {
            let (x, y) = (dx.clamp(0, dst_w), dy.clamp(0, dst_h));
            let (w, h) = (dw.min(dst_w - x), dh.min(dst_h - y));
            // Win32 StretchDIBits measures ySrc from the bottom of the DIB even when biHeight < 0.
            (x, y, w, h, x, height as i32 - (y + h), w, h)
        } else {
            (0, 0, dst_w, dst_h, 0, 0, width as i32, height as i32)
        };
        // SAFETY: `self.hwnd` is live, `bgra` covers the DIB described by `bmi`, and `w`/`h` are clipped to the client.
        unsafe {
            let hdc = GetDC(self.hwnd);
            if !hdc.is_null() {
                if w > 0 && h > 0 {
                    StretchDIBits(hdc, x, y, w, h, sx, sy, sw, sh, bgra.as_ptr().cast(), &bmi, DIB_RGB_COLORS, SRCCOPY);
                }
                ReleaseDC(self.hwnd, hdc);
            }
        }
    }

    pub fn set_cursor(&self, cursor: CursorKind) {
        if self.cursor.get() != cursor {
            self.cursor.set(cursor);
            self.apply_cursor_now(cursor);
        }
    }

    pub fn set_animation_active(&self, active: bool) {
        if self.anim_timer_active.get() != active {
            self.anim_timer_active.set(active);
            self.set_timer(ANIM_TIMER_ID, active.then_some(16));
        }
    }

    pub fn caret_interval(&self) -> Option<std::time::Duration> {
        // SAFETY: GetCaretBlinkTime takes no arguments and returns the system interval in milliseconds.
        let ms = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetCaretBlinkTime() };
        match ms {
            u32::MAX => None,
            0 => Some(std::time::Duration::from_millis(500)),
            _ => Some(std::time::Duration::from_millis(ms.into())),
        }
    }

    pub fn schedule_wakeup(&self, delay_ms: Option<u32>) {
        self.set_timer(JS_TIMER_ID, delay_ms.map(|ms| ms.max(1)));
    }

    fn set_timer(&self, id: usize, delay: Option<u32>) {
        // SAFETY: `self.hwnd` is live on this thread; timer IDs 1 (animations) and 2 (one-shot JS wakeup).
        unsafe {
            match delay {
                Some(ms) => {
                    SetTimer(self.hwnd, id, ms, None);
                }
                None => {
                    KillTimer(self.hwnd, id);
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

    fn with_clipboard<R>(&self, f: impl FnOnce() -> R) -> Option<R> {
        // SAFETY: `OpenClipboard` acquires the clipboard for this thread; `CloseClipboard` always
        // pairs with the successful open before returning.
        unsafe {
            if OpenClipboard(self.hwnd) == 0 {
                return None;
            }
            let result = f();
            CloseClipboard();
            Some(result)
        }
    }

    pub fn get_clipboard_text(&self) -> Option<String> {
        self.with_clipboard(|| {
            // SAFETY: The clipboard is open on this thread, and `CF_UNICODETEXT` data is global
            // memory owned by the clipboard until the next `OpenClipboard`.
            unsafe {
                let handle = GetClipboardData(CF_UNICODETEXT);
                if handle.is_null() {
                    return None;
                }
                let ptr = GlobalLock(handle) as *const u16;
                if ptr.is_null() {
                    return None;
                }
                let mut len = 0usize;
                while *ptr.add(len) != 0 {
                    len += 1;
                }
                let text = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
                GlobalUnlock(handle);
                Some(text)
            }
        })?
    }

    pub fn set_clipboard_text(&self, text: &str) {
        let wide = to_wide(text);
        self.with_clipboard(|| {
            // SAFETY: Writing null-terminated UTF-16 text into a `GMEM_MOVEABLE` block while the
            // clipboard is open on this thread.
            unsafe {
                EmptyClipboard();
                let hmem = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2);
                if !hmem.is_null() {
                    let ptr = GlobalLock(hmem) as *mut u16;
                    if !ptr.is_null() {
                        std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
                        GlobalUnlock(hmem);
                        SetClipboardData(CF_UNICODETEXT, hmem);
                    }
                }
            }
        });
    }
}

pub struct Window {
    state: Box<WindowState>,
}

impl std::ops::Deref for Window {
    type Target = WindowHandle;

    fn deref(&self) -> &WindowHandle {
        &self.state.handle
    }
}

fn register_class(hinstance: HINSTANCE) -> Option<PlatformError> {
    let mut register_err = None;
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
    register_err
}

impl Window {
    pub fn create(config: WindowConfig) -> Result<Self, PlatformError> {
        // SAFETY: Setting Per-Monitor V2 DPI awareness before window creation; failing if already
        // set by manifest or prior call is harmless.
        unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };

        // SAFETY: `null()` requests the handle of the current executable module.
        let hinstance = unsafe { GetModuleHandleW(null()) };
        if hinstance.is_null() {
            return Err(last_error("GetModuleHandleW"));
        }
        if let Some(err) = register_class(hinstance) {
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

        // SAFETY: `hwnd` is a live window handle.
        let scale = dpi_to_scale(unsafe { GetDpiForWindow(hwnd) });
        resize_client(hwnd, scale, config.width, config.height);
        // SAFETY: `hwnd` is live on this thread.
        unsafe { ShowWindow(hwnd, if config.visible { SW_SHOW } else { SW_HIDE }) };

        let physical = query_client_size(hwnd);
        let state = Box::new(WindowState {
            high_surrogate: Cell::new(None),
            handle: WindowHandle {
                hinstance,
                hwnd,
                physical: Cell::new(physical),
                scale: Cell::new(scale),
                cursor: Cell::new(CursorKind::Default),
                anim_timer_active: Cell::new(false),
                accessible_name: RefCell::new(None),
                automation: uia::Automation::new(hwnd),
            },
            callback: RefCell::new(None),
            callback_invoke: Cell::new(None),
            in_callback: Cell::new(false),
            pending: RefCell::new(VecDeque::new()),
            exited: Cell::new(false),
        });

        // SAFETY: `state` is heap-allocated via `Box`, stays pinned until `Window::drop`, and
        // `GWLP_USERDATA` is cleared before `DestroyWindow`.
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, &*state as *const WindowState as isize) };
        Ok(Self { state })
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
        self.state.handle.clear_accessible_name();
        self.state.handle.automation.disconnect();
        // SAFETY: Detach `GWLP_USERDATA` before destroying the window so `wnd_proc` never
        // dereferences `state` during teardown.
        unsafe {
            SetWindowLongPtrW(self.state.handle.hwnd, GWLP_USERDATA, 0);
            DestroyWindow(self.state.handle.hwnd);
        }
    }
}

enum PendingEvent {
    Window(WindowEvent),
    Automation(usize),
}

fn dispatch_event(state: &WindowState, event: WindowEvent) -> ControlFlow {
    dispatch_pending(state, PendingEvent::Window(event))
}

fn dispatch_pending(state: &WindowState, event: PendingEvent) -> ControlFlow {
    state.pending.borrow_mut().push_back(event);
    if state.in_callback.get() {
        return ControlFlow::Continue;
    }
    let (Some(data), Some(invoke)) = (*state.callback.borrow(), state.callback_invoke.get()) else {
        state.pending.borrow_mut().clear();
        return ControlFlow::Continue;
    };
    state.in_callback.set(true);
    let mut last_flow = ControlFlow::Continue;
    loop {
        let next = state.pending.borrow_mut().pop_front();
        let ev = match next {
            None => break,
            Some(PendingEvent::Window(event)) => event,
            Some(PendingEvent::Automation(token)) => {
                let Some(event) = state.handle.automation.take_action(token) else { continue };
                event
            }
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
    let s = scale.as_f32().max(0.01);
    ((lparam & 0xFFFF) as i16 as f32 / s, ((lparam >> 16) & 0xFFFF) as i16 as f32 / s)
}

fn translate_key(wparam: u32, ctrl: bool, shift: bool) -> Option<Key> {
    if ctrl {
        return match wparam {
            0x41 => Some(Key::SelectAll),
            0x43 => Some(Key::Copy),
            0x58 => Some(Key::Cut),
            0x56 => Some(Key::Paste),
            0x5A if shift => Some(Key::Redo),
            0x5A => Some(Key::Undo),
            0x59 => Some(Key::Redo),
            _ => None,
        };
    }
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
        VK_SPACE => Some(Key::Space),
        _ => None,
    }
}

fn read_ime_string(hwnd: HWND, index: u32) -> Option<String> {
    // SAFETY: `hwnd` is live; `ImmGetContext` returns a valid HIMC or null.
    let himc = unsafe { ImmGetContext(hwnd) };
    if himc.is_null() {
        return None;
    }
    // SAFETY: Querying composition string byte length with null buffer.
    let byte_len = unsafe { ImmGetCompositionStringW(himc, index, null_mut(), 0) };
    let mut result = (byte_len == 0).then(String::new);
    if byte_len > 0 && byte_len % 2 == 0 {
        let mut buf = vec![0u16; (byte_len as usize) / 2];
        // SAFETY: `buf` has `byte_len` bytes of writable space.
        let written = unsafe { ImmGetCompositionStringW(himc, index, buf.as_mut_ptr().cast(), byte_len as u32) };
        if (0..=byte_len).contains(&written) && written % 2 == 0 {
            result = Some(String::from_utf16_lossy(&buf[..(written as usize) / 2]));
        }
    }
    // SAFETY: Releasing the HIMC acquired from `ImmGetContext`.
    unsafe { ImmReleaseContext(hwnd, himc) };
    result
}

fn def_window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: Forwarding unhandled or default-processed messages to `DefWindowProcW`.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn key_pressed(vk: u16) -> bool {
    // SAFETY: `GetKeyState` queries current thread's virtual key state.
    (unsafe { GetKeyState(vk as i32) } as u16 & 0x8000) != 0
}

fn mouse_button(msg: u32) -> Option<(PointerButton, ButtonState)> {
    Some(match msg {
        WM_LBUTTONDOWN => (PointerButton::Primary, ButtonState::Pressed),
        WM_LBUTTONUP => (PointerButton::Primary, ButtonState::Released),
        WM_RBUTTONDOWN => (PointerButton::Secondary, ButtonState::Pressed),
        WM_RBUTTONUP => (PointerButton::Secondary, ButtonState::Released),
        WM_MBUTTONDOWN => (PointerButton::Middle, ButtonState::Pressed),
        WM_MBUTTONUP => (PointerButton::Middle, ButtonState::Released),
        _ => return None,
    })
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let ptr = userdata_ptr(hwnd);
    if ptr.is_null() {
        return def_window_proc(hwnd, msg, wparam, lparam);
    }
    // SAFETY: `ptr` is non-null and valid on the window's owning thread.
    let state = unsafe { &*ptr };

    match msg {
        windows_sys::Win32::UI::WindowsAndMessaging::WM_GETOBJECT
            if lparam as i32 == windows_sys::Win32::UI::Accessibility::UiaRootObjectId =>
        {
            let automation = &state.handle.automation;
            if automation.activate() {
                dispatch_event(state, WindowEvent::AccessibilityRequested);
            }
            automation.respond(wparam, lparam)
        }
        uia::ACTION_MESSAGE => {
            dispatch_pending(state, PendingEvent::Automation(wparam));
            0
        }
        WM_ERASEBKGND => 1,
        WM_APP_WAKE => {
            dispatch_event(state, WindowEvent::TimerTick);
            0
        }
        WM_TIMER if wparam == ANIM_TIMER_ID => {
            state.handle.request_redraw();
            0
        }
        WM_TIMER if wparam == JS_TIMER_ID => {
            // SAFETY: Cancel one-shot JS wakeup timer before dispatching so idle windows have 0 wakeups.
            unsafe { KillTimer(hwnd, JS_TIMER_ID) };
            dispatch_event(state, WindowEvent::TimerTick);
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
            invalidate_and_flush(hwnd, state.in_callback.get());
            0
        }
        WM_DPICHANGED => {
            let scale = dpi_to_scale(((wparam >> 16) & 0xFFFF) as u32);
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
            invalidate_and_flush(hwnd, state.in_callback.get());
            0
        }
        WM_MOUSELEAVE => {
            dispatch_event(state, WindowEvent::PointerLeft);
            0
        }
        windows_sys::Win32::UI::WindowsAndMessaging::WM_SETFOCUS => {
            dispatch_event(state, WindowEvent::FocusGained);
            def_window_proc(hwnd, msg, wparam, lparam)
        }
        WM_KILLFOCUS => {
            state.high_surrogate.set(None);
            dispatch_event(state, WindowEvent::FocusLost);
            def_window_proc(hwnd, msg, wparam, lparam)
        }
        WM_MOUSEMOVE => {
            let mut track = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            // SAFETY: live window and initialized tracking request.
            unsafe { TrackMouseEvent(&mut track) };
            let (x, y) = pointer_coords(lparam, state.handle.scale.get());
            dispatch_event(state, WindowEvent::PointerMoved { x, y });
            0
        }
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_MBUTTONDOWN | WM_MBUTTONUP => {
            let (button, btn_state) = mouse_button(msg).unwrap();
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
                let event = WindowEvent::PointerButton {
                    button: PointerButton::Primary,
                    state: ButtonState::Released,
                    x: 0.0,
                    y: 0.0,
                };
                dispatch_event(state, event);
            }
            0
        }
        WM_MOUSEWHEEL => {
            let mut pt = POINT { x: (lparam & 0xFFFF) as i16 as i32, y: ((lparam >> 16) & 0xFFFF) as i16 as i32 };
            // SAFETY: `hwnd` is live and `pt` is writable.
            unsafe { ScreenToClient(hwnd, &mut pt) };
            let scale = state.handle.scale.get().as_f32().max(0.01);
            let delta_y = -((((wparam >> 16) & 0xFFFF) as i16 as f32) / 120.0) * 36.0;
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
            def_window_proc(hwnd, msg, wparam, lparam)
        }
        WM_KEYDOWN => {
            if let Some(k) = translate_key(wparam as u32, key_pressed(VK_CONTROL), key_pressed(VK_SHIFT)) {
                dispatch_event(state, WindowEvent::KeyDown(k));
                return 0;
            }
            def_window_proc(hwnd, msg, wparam, lparam)
        }
        WM_CHAR | WM_IME_COMPOSITION | WM_IME_ENDCOMPOSITION => {
            if ime::handle(
                &state.high_surrogate,
                msg,
                wparam as u32,
                lparam as u32,
                |index| read_ime_string(hwnd, index),
                |event| {
                    dispatch_event(state, event);
                },
            ) {
                0
            } else {
                def_window_proc(hwnd, msg, wparam, lparam)
            }
        }
        WM_CLOSE => {
            dispatch_event(state, WindowEvent::CloseRequested);
            0
        }
        _ => def_window_proc(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod host_tests {
    use super::*;
    use std::time::Duration;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowTextW, IsIconic};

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
                WindowEvent::TimerTick => timer_ticks.set(timer_ticks.get() + 1),
                WindowEvent::CloseRequested => return ControlFlow::Exit,
                _ => {}
            }
            ControlFlow::Continue
        };

        window.request_redraw();
        window.pump_pending(&mut handle_event);
        assert!(redraws.get() >= 1);
        let after_initial = redraws.get();
        window.schedule_wakeup(Some(15));
        std::thread::sleep(Duration::from_millis(40));
        window.pump_pending(&mut handle_event);
        assert!(timer_ticks.get() >= 1, "expected TimerTick from schedule_wakeup");
        let after_wakeup = redraws.get();
        std::thread::sleep(Duration::from_millis(80));
        window.pump_pending(&mut handle_event);
        assert_eq!(redraws.get(), after_wakeup);
        assert_eq!(redraws.get(), after_initial);
    }

    #[test]
    fn system_theme_is_dark_reads_registry_without_panic() {
        assert_eq!(system_theme_is_dark(), system_theme_is_dark());
    }

    #[test]
    fn translate_key_maps_space_only_without_ctrl() {
        for (vk, ctrl, shift, expected) in [
            (VK_SPACE as u32, false, false, Some(Key::Space)),
            (VK_SPACE as u32, false, true, Some(Key::Space)),
            (VK_SPACE as u32, true, false, None),
            (VK_RETURN as u32, false, true, Some(Key::InsertNewline)),
            (VK_TAB as u32, false, true, Some(Key::ShiftTab)),
            (VK_TAB as u32, false, false, Some(Key::Tab)),
            (0x41, true, false, Some(Key::SelectAll)),
            (0x5A, true, false, Some(Key::Undo)),
            (0x5A, true, true, Some(Key::Redo)),
        ] {
            assert_eq!(translate_key(vk, ctrl, shift), expected);
        }
    }

    #[test]
    fn win32_window_controls_update_title_state_and_emit_close_requested() {
        let mut window =
            Window::create(WindowConfig { title: "apus-controls-test".into(), width: 200, height: 150, visible: true })
                .expect("create Win32 window");
        {
            let handle = &window.state.handle;
            handle.set_title("apus-controls-renamed");
            let mut title_buf = [0u16; 64];
            // SAFETY: `handle.hwnd` is live and `title_buf` is writable for its full length.
            let title_len = unsafe { GetWindowTextW(handle.hwnd, title_buf.as_mut_ptr(), title_buf.len() as i32) };
            assert_eq!(String::from_utf16_lossy(&title_buf[..title_len as usize]), "apus-controls-renamed");

            assert!(!handle.is_maximized());
            handle.toggle_maximize();
            assert!(handle.is_maximized());
            handle.toggle_maximize();
            assert!(!handle.is_maximized());
            handle.maximize();
            handle.restore();
            assert!(!handle.is_maximized());
            handle.minimize();
            // SAFETY: `handle.hwnd` is live.
            assert!(unsafe { IsIconic(handle.hwnd) } != 0);
            handle.restore();
            // SAFETY: `handle.hwnd` is live.
            assert!(unsafe { IsIconic(handle.hwnd) } == 0);
        }
        let closed = Cell::new(false);
        let mut handler = |_: &WindowHandle, ev: WindowEvent| -> ControlFlow {
            if ev == WindowEvent::CloseRequested {
                closed.set(true);
                return ControlFlow::Exit;
            }
            ControlFlow::Continue
        };
        let waker = window.waker();
        window.request_redraw();
        window.pump_pending(&mut handler);
        waker.wake();
        window.pump_pending(&mut handler);
        window.close();
        window.pump_pending(&mut handler);
        assert!(closed.get());
    }
}
