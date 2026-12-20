use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ptr::{null, null_mut};
use std::sync::Once;

use apus_gpu::{PhysicalSize, RawWindowHandle, ScaleFactor, Win32WindowHandle};
use windows_sys::Win32::Foundation::{
    GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, InvalidateRect, ScreenToClient, UpdateWindow, PAINTSTRUCT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForWindow, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect, GetMessageW,
    GetWindowLongPtrW, LoadCursorW, PeekMessageW, PostQuitMessage, RegisterClassExW,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage, CS_HREDRAW, CS_VREDRAW,
    CW_USEDEFAULT, GWLP_USERDATA, IDC_ARROW, MSG, PM_REMOVE, SWP_NOACTIVATE, SWP_NOZORDER, SW_HIDE,
    SW_SHOW, WM_CLOSE, WM_DPICHANGED, WM_ERASEBKGND, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN,
    WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP,
    WM_SIZE, WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
};

use crate::{ButtonState, ControlFlow, PlatformError, PointerButton, WindowConfig, WindowEvent};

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

fn query_client_size(hwnd: HWND) -> PhysicalSize {
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: `hwnd` is a valid window handle and `rect` is writable.
    let ok = unsafe { GetClientRect(hwnd, &mut rect) };
    if ok == 0 {
        return PhysicalSize::default();
    }
    PhysicalSize {
        width: (rect.right - rect.left).max(0) as u32,
        height: (rect.bottom - rect.top).max(0) as u32,
    }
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

pub struct WindowHandle {
    hinstance: HINSTANCE,
    hwnd: HWND,
    physical: Cell<PhysicalSize>,
    scale: Cell<ScaleFactor>,
}

impl WindowHandle {
    pub fn raw_handle(&self) -> RawWindowHandle {
        RawWindowHandle::Win32(Win32WindowHandle {
            hinstance: self.hinstance,
            hwnd: self.hwnd,
        })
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

    pub fn close(&self) {
        // SAFETY: `PostQuitMessage` posts `WM_QUIT` to the current thread's message queue.
        unsafe {
            PostQuitMessage(0);
        }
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

    pub fn set_client_size(&self, logical_width: u32, logical_height: u32) {
        self.state
            .handle
            .set_client_size(logical_width, logical_height);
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
        unsafe fn trampoline<F>(
            data: *mut (),
            handle: &WindowHandle,
            event: WindowEvent,
        ) -> ControlFlow
        where
            F: FnMut(&WindowHandle, WindowEvent) -> ControlFlow,
        {
            // SAFETY: `data` points to `handler` which outlives `with_callback`.
            let f = unsafe { &mut *(data as *mut F) };
            f(handle, event)
        }

        let prev_ptr = self
            .state
            .callback
            .replace(Some(handler as *mut F as *mut ()));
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

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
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
            let physical = PhysicalSize {
                width: (lparam & 0xFFFF) as u32,
                height: ((lparam >> 16) & 0xFFFF) as u32,
            };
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
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_MBUTTONDOWN
        | WM_MBUTTONUP => {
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
            dispatch_event(
                state,
                WindowEvent::PointerButton {
                    button,
                    state: btn_state,
                    x,
                    y,
                },
            );
            0
        }
        WM_MOUSEWHEEL => {
            let mut pt = POINT {
                x: (lparam & 0xFFFF) as i16 as i32,
                y: ((lparam >> 16) & 0xFFFF) as i16 as i32,
            };
            // SAFETY: `hwnd` is live and `pt` is writable.
            unsafe { ScreenToClient(hwnd, &mut pt) };
            let scale = state.handle.scale.get().as_f32().max(0.01);
            let raw_delta = ((wparam >> 16) & 0xFFFF) as i16 as f32;
            let delta_y = -(raw_delta / 120.0) * 36.0;
            dispatch_event(
                state,
                WindowEvent::PointerWheel {
                    x: pt.x as f32 / scale,
                    y: pt.y as f32 / scale,
                    delta_y,
                },
            );
            0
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    use apus_gpu::vulkan::{PresentOutcome, VulkanContext};
    use apus_gpu::{GpuFrame, GpuQuad, Rect};

    #[test]
    fn win32_window_renders_vulkan_resizes_and_idles_with_zero_frames() {
        let mut window = Window::create(WindowConfig {
            title: "apus-platform-test".into(),
            width: 320,
            height: 240,
            visible: true,
        })
        .expect("create Win32 window");

        let mut vk = match VulkanContext::new(true) {
            Ok(c) => c,
            Err(
                apus_gpu::vulkan::VulkanError::Loader(_)
                | apus_gpu::vulkan::VulkanError::NoSuitableDevice,
            ) if std::env::var("APUS_REQUIRE_GPU").is_err() => {
                eprintln!("skipping Win32 Vulkan window test: no Vulkan 1.3+ device available");
                return;
            }
            Err(err) => panic!("Vulkan 1.3+ with Win32 surface required: {err}"),
        };
        let mut target = vk
            .create_window_target(window.raw_handle(), window.physical_size())
            .expect("create Vulkan WindowTarget");

        let redraws = Cell::new(0u32);
        let resizes = Cell::new(0u32);
        let resize_requested = Cell::new(false);

        let mut handle_event = |wh: &WindowHandle, ev: WindowEvent| -> ControlFlow {
            match ev {
                WindowEvent::Resized { physical, .. }
                | WindowEvent::ScaleFactorChanged { physical, .. } => {
                    resizes.set(resizes.get() + 1);
                    target.resize(physical);
                }
                WindowEvent::RedrawRequested => {
                    redraws.set(redraws.get() + 1);
                    let scale = wh.scale_factor();
                    let phys = wh.physical_size();
                    let quads = [GpuQuad::solid_rect(
                        Rect {
                            x: 16.0,
                            y: 16.0,
                            w: 120.0,
                            h: 64.0,
                        },
                        [59, 130, 246, 255],
                        8.0,
                    )];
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
                | WindowEvent::PointerWheel { .. } => {}
            }
            ControlFlow::Continue
        };

        window.request_redraw();
        window.pump_pending(&mut handle_event);
        assert!(redraws.get() >= 1, "expected initial redraw");

        let after_initial = redraws.get();
        std::thread::sleep(Duration::from_millis(100));
        window.pump_pending(&mut handle_event);
        assert_eq!(
            redraws.get(),
            after_initial,
            "idle window must not emit extra redraws"
        );

        resize_requested.set(true);
        window.request_redraw();
        window.pump_pending(&mut handle_event);
        window.pump_pending(&mut handle_event);
        assert!(resizes.get() >= 1, "expected resize event");
        assert!(redraws.get() > after_initial + 1, "expected redraw after resize");

        let after_resize = redraws.get();
        std::thread::sleep(Duration::from_millis(100));
        window.pump_pending(&mut handle_event);
        assert_eq!(
            redraws.get(),
            after_resize,
            "idle window after resize must not emit extra redraws"
        );
    }
}
