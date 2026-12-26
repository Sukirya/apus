use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use apus_gpu::{DrawCmd, Rect as GpuRect};
use apus_js::JsEngine;
use apus_platform::{
    ButtonState, ControlFlow, CursorKind, Key, PointerButton, Window, WindowConfig, WindowEvent, WindowHandle,
};
use apus_render::{diff_display_list, DirtyRegion, Framebuffer, PixelFormat, SoftwareRenderer};
use apus_runtime::{CursorStyle, InputDispatch, UiTree};

use crate::app::{self, Commands};
use crate::dispatch::{
    dispatch_boundaries, dispatch_click, dispatch_key_down, dispatch_pointer_down, drain_observer_events,
    handle_input_dispatch, key_action, key_label, HandlerDispatch,
};
use crate::hmr::{append_error_overlay, dev_output_path, DevOverlay, DevWatcher, HmrEvent};
use crate::{load_js_app, AppConfig, Backend, CLEAR_COLOR};

fn create_window(title: String, config: &AppConfig, default_size: (f32, f32)) -> Result<Window, String> {
    let (dw, dh) = default_size;
    Window::create(WindowConfig::new(
        title,
        config.width.unwrap_or(dw).round() as u32,
        config.height.unwrap_or(dh).round() as u32,
    ))
    .map_err(|e| e.to_string())
}

/// Runs a bundled module using the executable path as the storage identity.
pub fn run_embedded(source: &str) -> Result<(), String> {
    crate::App::new(source).run()
}

pub(crate) fn run_bundle(source: &str, commands: Commands<'_>) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let config = AppConfig::new(exe.to_string_lossy(), crate::AppMode::Module);
    let (engine, tree) = crate::load_embedded(source)?;
    let title = exe.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let window = create_window(title, &config, (720.0, 320.0))?;
    run_loop(&config, window, engine, tree, None, None, commands)
}

pub fn run_window(config: &AppConfig) -> Result<(), String> {
    let (engine, tree) = load_js_app(&config.path)?;
    let window = create_window(format!("Apus — {}", config.path), config, (720.0, 320.0))?;
    run_window_loop(config, window, engine, tree, None, None)
}

pub fn run_dev_window(config: &AppConfig) -> Result<(), String> {
    run_dev(config, None)
}

pub(crate) fn run_dev(config: &AppConfig, commands: Commands<'_>) -> Result<(), String> {
    if !Path::new(&config.path).is_file() {
        return Err(format!("cannot find `{}`", config.path));
    }
    let out_path = dev_output_path(&config.path);
    let window = create_window(format!("Apus Dev — {}", config.path), config, (1120.0, 680.0))?;
    let waker = window.waker();
    let watcher = DevWatcher::spawn(&config.path, &out_path.to_string_lossy(), Arc::new(move || waker.wake()))?;
    let mut engine = JsEngine::new().map_err(|e| e.to_string())?;
    let mut tree = UiTree::new();
    let mut overlay = None;
    match watcher.recv_initial()? {
        HmrEvent::Compiled { path, ms, version } => {
            if config.stats {
                println!("hmr initial build #{version} ({ms:.1} ms)");
            }
            match std::fs::read_to_string(&path) {
                Ok(src) => {
                    if let Err(err) = engine.eval_module(&format!("{path}#v{version}"), &src, &mut tree) {
                        overlay = Some(DevOverlay::runtime(&err.to_string()));
                    }
                }
                Err(err) => overlay = Some(DevOverlay::load(&path, &err.to_string())),
            }
        }
        HmrEvent::Error { lines, ms } => {
            if config.stats {
                println!("hmr initial compile error ({ms:.1} ms)");
            }
            overlay = Some(DevOverlay::compile(ms, lines));
        }
        HmrEvent::Exited { reason } => return Err(reason),
    }
    run_loop(config, window, engine, tree, Some(watcher), overlay, commands)
}

/// Drives an already-created window; `watcher` enables HMR reloads and `overlay` is the initial/updated error card.
pub fn run_window_loop(
    config: &AppConfig,
    window: Window,
    engine: JsEngine,
    tree: UiTree,
    watcher: Option<DevWatcher>,
    overlay: Option<DevOverlay>,
) -> Result<(), String> {
    run_loop(config, window, engine, tree, watcher, overlay, None)
}

fn run_loop(
    config: &AppConfig,
    window: Window,
    mut engine: JsEngine,
    tree: UiTree,
    watcher: Option<DevWatcher>,
    overlay: Option<DevOverlay>,
    commands: Commands<'_>,
) -> Result<(), String> {
    let waker = window.waker();
    let wake: apus_js::WakeFn = Arc::new(move || waker.wake());
    engine.set_waker(wake.clone());
    let mut host = Host::new(config, engine, tree, watcher, overlay, wake, commands);
    if config.stats {
        match host.renderer.gpu_info() {
            Some(info) => println!("backend: CPU tiles + {} compute coprocessor", info.backend),
            None => println!("backend: software (CPU tiles + native BGRA Win32 DIB + dirty rect)"),
        }
    }
    window.run(|wh, event| host.handle(wh, event));
    if let Some(worker) = host.storage.take() {
        worker.finish();
    }
    if config.stats {
        println!("exited after {} rendered frames", host.frame_count);
    }
    Ok(())
}

#[derive(Default)]
struct CaretBlink {
    hidden: bool,
    deadline: Option<Instant>,
}

impl CaretBlink {
    fn update(&mut self, now: Instant, interval: Option<Duration>, reset: bool) -> bool {
        let was_hidden = self.hidden;
        match (interval, self.deadline) {
            (Some(period), Some(deadline)) if !reset => {
                if now >= deadline {
                    self.hidden = !self.hidden;
                    self.deadline = Some(now + period);
                }
            }
            _ => {
                self.hidden = false;
                self.deadline = interval.map(|period| now + period);
            }
        }
        was_hidden != self.hidden
    }
}

struct Host<'a> {
    config: &'a AppConfig,
    commands: Commands<'a>,
    engine: JsEngine,
    tree: UiTree,
    watcher: Option<DevWatcher>,
    overlay: Option<DevOverlay>,
    storage: Option<crate::storage::Worker>,
    wake: apus_js::WakeFn,
    renderer: SoftwareRenderer,
    fb: Option<Framebuffer>,
    last_cmds: Vec<DrawCmd>,
    last_pointer: (f32, f32),
    frame_count: u64,
    last_tick: Instant,
    caret: CaretBlink,
    inactive: bool,
    #[cfg(windows)]
    accessibility: crate::accessibility::AccessibilityCache,
}

impl<'a> Host<'a> {
    fn new(
        config: &'a AppConfig,
        engine: JsEngine,
        tree: UiTree,
        watcher: Option<DevWatcher>,
        overlay: Option<DevOverlay>,
        wake: apus_js::WakeFn,
        commands: Commands<'a>,
    ) -> Self {
        let renderer = match config.backend {
            Backend::Software => SoftwareRenderer::new(),
            Backend::Gpu => SoftwareRenderer::with_gpu(),
        };
        Self {
            config,
            commands,
            engine,
            tree,
            watcher,
            overlay,
            storage: None,
            wake,
            renderer,
            fb: None,
            last_cmds: Vec::new(),
            last_pointer: (0.0, 0.0),
            frame_count: 0,
            last_tick: Instant::now(),
            caret: CaretBlink::default(),
            inactive: false,
            #[cfg(windows)]
            accessibility: Default::default(),
        }
    }

    fn drain(&mut self) -> bool {
        drain_observer_events(&mut self.engine, &mut self.tree).unwrap_or_else(|err| {
            eprintln!("js observer error: {err}");
            true
        })
    }

    fn poll_hmr(&mut self) -> bool {
        let Some(ref watcher) = self.watcher else {
            return false;
        };
        let mut redraw = false;
        while let Some(ev) = watcher.try_recv() {
            redraw = true;
            match ev {
                HmrEvent::Compiled { path, ms, version } => match std::fs::read_to_string(&path) {
                    Ok(src) => {
                        let name = format!("{path}#v{version}");
                        let recovering = self.engine.is_exhausted();
                        let res = if !recovering && self.tree.node_count() == 0 {
                            self.engine.eval_module(&name, &src, &mut self.tree)
                        } else {
                            self.engine.reload_module(&name, &src, &mut self.tree)
                        };
                        match res {
                            Ok(_) => {
                                if recovering {
                                    if let Some(worker) = self.storage.take() {
                                        worker.finish();
                                    }
                                }
                                self.overlay = None;
                                if self.config.stats {
                                    println!("hmr reloaded #{version} ({ms:.1} ms)");
                                }
                            }
                            Err(err) => {
                                if self.config.stats {
                                    eprintln!("hmr runtime error #{version}: {err}");
                                }
                                self.overlay = Some(DevOverlay::runtime(&err.to_string()));
                            }
                        }
                    }
                    Err(err) => self.overlay = Some(DevOverlay::load(&path, &err.to_string())),
                },
                HmrEvent::Error { lines, ms } => {
                    if self.config.stats {
                        eprintln!("hmr compile error ({ms:.1} ms): {} diagnostic(s)", lines.len());
                    }
                    self.overlay = Some(DevOverlay::compile(ms, lines));
                }
                HmrEvent::Exited { reason } => {
                    self.overlay = Some(DevOverlay { title: "Dev Watcher Stopped".into(), lines: vec![reason] });
                }
            }
        }
        redraw
    }

    fn handle(&mut self, wh: &WindowHandle, event: WindowEvent) -> ControlFlow {
        #[cfg(windows)]
        let was_exhausted = self.engine.is_exhausted();
        let previous = self.tree.active_caret();
        let editing = matches!(
            event,
            WindowEvent::KeyDown(_)
                | WindowEvent::TextInput(_)
                | WindowEvent::ImeComposition { .. }
                | WindowEvent::PointerButton { state: ButtonState::Pressed, .. }
        );
        let mut redraw = self.poll_hmr();
        #[cfg(windows)]
        let recovered = was_exhausted && !self.engine.is_exhausted();
        #[cfg(windows)]
        if recovered {
            wh.update_accessibility(vec![]);
            wh.set_accessible_name(None);
        }
        #[cfg(windows)]
        if redraw {
            self.accessibility = Default::default();
        }
        let mut flow = ControlFlow::Continue;
        match event {
            #[cfg(windows)]
            WindowEvent::AccessibilityRequested => {
                wh.update_accessibility(crate::accessibility::controls(&self.tree, wh.scale_factor().as_f32()));
            }
            #[cfg(windows)]
            WindowEvent::AccessibilityAction { .. } if recovered => {}
            #[cfg(windows)]
            WindowEvent::AccessibilityAction { id, action } => {
                match crate::accessibility::perform(&mut self.engine, &mut self.tree, id, action) {
                    Ok(changed) => redraw |= changed,
                    Err(err) => eprintln!("accessibility action failed: {err}"),
                }
                redraw |= self.drain() || self.tree.is_dirty();
            }
            WindowEvent::RedrawRequested => {
                flow = self.redraw(wh);
                if flow == ControlFlow::Exit {
                    return flow;
                }
            }
            WindowEvent::CloseRequested => flow = ControlFlow::Exit,
            WindowEvent::Resized { .. } | WindowEvent::ScaleFactorChanged { .. } => self.last_cmds.clear(),
            WindowEvent::PointerButton { button: PointerButton::Primary, state: ButtonState::Pressed, x, y } => {
                self.pointer_press(wh, x, y);
            }
            WindowEvent::PointerButton { button: PointerButton::Primary, state: ButtonState::Released, .. } => {
                redraw |= self.tree.dispatch_pointer_up();
            }
            WindowEvent::FocusGained => {
                self.inactive = false;
                redraw = true;
            }
            WindowEvent::PointerLeft | WindowEvent::FocusLost => {
                if matches!(event, WindowEvent::FocusLost) {
                    self.inactive = true;
                    self.tree.dispatch_pointer_up();
                }
                dispatch_boundaries(&mut self.engine, &mut self.tree, None, self.last_pointer);
                wh.set_cursor(CursorKind::Default);
                redraw = true;
            }
            WindowEvent::PointerMoved { x, y } => {
                self.last_pointer = (x, y);
                dispatch_boundaries(&mut self.engine, &mut self.tree, Some(self.last_pointer), self.last_pointer);
                let (changed, cursor) = self.tree.dispatch_pointer_move(x, y);
                wh.set_cursor(match cursor {
                    CursorStyle::Default => CursorKind::Default,
                    CursorStyle::Pointer => CursorKind::Pointer,
                    CursorStyle::Text => CursorKind::Text,
                });
                redraw |= changed || self.drain() || self.tree.is_dirty();
            }
            WindowEvent::PointerWheel { x, y, delta_y } => {
                redraw |= self.tree.dispatch_wheel(x, y, delta_y) || self.drain();
            }
            WindowEvent::KeyDown(key) => self.key_down(wh, key),
            WindowEvent::TextInput(text) => {
                handle_input_dispatch(self.tree.dispatch_text(&text), "input", &mut self.engine, &mut self.tree, wh);
            }
            WindowEvent::ImeComposition { text, committed } => {
                let dispatch = self.tree.dispatch_ime(&text, committed);
                handle_input_dispatch(dispatch, "ime", &mut self.engine, &mut self.tree, wh);
            }
            WindowEvent::TimerTick => match self.engine.poll_timers(&mut self.tree) {
                Ok(changed) => redraw |= changed,
                Err(err) => {
                    eprintln!("js async callback error: {err}");
                    redraw = true;
                }
            },
            WindowEvent::PointerButton { .. } => {}
        }
        if redraw {
            wh.request_redraw();
        }
        if let Some(text) = self.engine.take_copied_text() {
            wh.set_clipboard_text(&text);
        }
        if flow != ControlFlow::Exit {
            let mut replies = Vec::new();
            if let Some(worker) = &self.storage {
                replies.extend(worker.replies.try_iter());
            }
            for request in self.engine.take_desktop_requests() {
                let id = request.id;
                if crate::storage::handles(&request.method) {
                    if self.storage.is_none() {
                        match crate::storage::Worker::start(self.config.path.clone(), self.wake.clone()) {
                            Ok(worker) => self.storage = Some(worker),
                            Err(e) => {
                                replies.push((id, Err(("PLATFORM_ERROR", e.to_string()))));
                                continue;
                            }
                        }
                    }
                    if let Err(e) = self.storage.as_ref().unwrap().submit(request) {
                        replies.push((id, Err(e)));
                    }
                } else {
                    replies.push((id, app::dispatch(&mut self.commands, &request, || desktop_call(wh, &request))));
                }
            }
            if !replies.is_empty() {
                (self.wake)();
            }
            for (id, reply) in replies {
                match app::complete(&mut self.engine, &mut self.tree, id, reply) {
                    Ok(true) => wh.request_redraw(),
                    Ok(false) => {}
                    Err(err) => eprintln!("desktop callback error: {err}"),
                }
            }
        }
        wh.set_animation_active(self.tree.has_active_animations());
        let caret = self.tree.active_caret().filter(|_| !self.inactive);
        let now = Instant::now();
        let interval = caret.and_then(|_| wh.caret_interval());
        if self.caret.update(now, interval, editing || previous != caret) {
            wh.request_redraw();
        }
        let blink = self.caret.deadline.map(|t| t.saturating_duration_since(now));
        let delay = self.engine.next_timer_delay().into_iter().chain(blink).min();
        wh.schedule_wakeup(delay.map(|d| d.as_millis().min(u32::MAX as u128) as u32));
        flow
    }

    fn redraw(&mut self, wh: &WindowHandle) -> ControlFlow {
        let now = Instant::now();
        let dt_ms = (now - self.last_tick).as_secs_f32() * 1000.0;
        self.last_tick = now;
        #[cfg(windows)]
        let dirty_before_tick = self.tree.is_dirty() || self.tree.has_pending_observers();
        self.tree.tick_animations(dt_ms);
        let (scale, phys) = (wh.scale_factor(), wh.physical_size());
        let (lw, lh) = (scale.logical_width(phys), scale.logical_height(phys));
        match self.engine.advance_layout(&mut self.tree, lw, lh) {
            Ok(true) => wh.request_redraw(),
            Ok(false) => {}
            Err(err) => {
                eprintln!("js observer error: {err}");
                if self.tree.has_pending_observers() {
                    wh.request_redraw();
                }
            }
        }
        #[cfg(windows)]
        if self.accessibility.needs_update(&self.tree, scale.as_f32(), wh.accessibility_active(), dirty_before_tick) {
            wh.set_accessible_name(crate::accessibility::focus_name(&self.tree).as_deref());
            if wh.accessibility_active() {
                wh.update_accessibility(crate::accessibility::controls(&self.tree, scale.as_f32()));
            }
        }
        let mut cmds = self.tree.build_display_list_with_caret(CLEAR_COLOR, !self.inactive && !self.caret.hidden);
        if let Some(ref ov) = self.overlay {
            append_error_overlay(&mut cmds, lw, lh, ov);
        }

        let (sw, sh, dpi) = (phys.width.max(1), phys.height.max(1), scale.as_f32());
        let (surface, resized) = match &mut self.fb {
            Some(b) if b.width == sw && b.height == sh && (b.scale - dpi).abs() < 0.001 => (b, false),
            slot => (slot.insert(Framebuffer::with_format(sw, sh, dpi, PixelFormat::Bgra)), true),
        };
        let viewport = GpuRect { x: 0.0, y: 0.0, w: lw, h: lh };
        let dirty = if resized || self.last_cmds.is_empty() {
            DirtyRegion::Full
        } else {
            diff_display_list(&self.last_cmds, &cmds, viewport)
        };
        let clip = match dirty {
            DirtyRegion::Rect(r) => Some(r),
            _ => None,
        };
        if dirty != DirtyRegion::None {
            if let Err(err) = self.renderer.submit_clipped(surface, &cmds, clip) {
                eprintln!("render error: {err}");
                return ControlFlow::Exit;
            }
        }
        match clip {
            Some(r) => {
                let (px, py) = ((r.x * dpi).floor().max(0.0) as i32, (r.y * dpi).floor().max(0.0) as i32);
                let pr = (r.right() * dpi).ceil().min(sw as f32) as i32;
                let pb = (r.bottom() * dpi).ceil().min(sh as f32) as i32;
                let rect = (px, py, (pr - px).max(0), (pb - py).max(0));
                wh.present_bgra_rect(surface.width, surface.height, &surface.pixels, rect);
            }
            None => wh.present_bgra(surface.width, surface.height, &surface.pixels),
        }
        self.last_cmds = cmds;
        self.frame_count += 1;
        if self.config.stats {
            let tag = match dirty {
                DirtyRegion::None => "cmds (cached)",
                DirtyRegion::Rect(_) => "cmds (dirty)",
                DirtyRegion::Full => "cmds",
            };
            let ws = process_memory().map(|m| format!(", ws={} KiB", m.working_set / 1024)).unwrap_or_default();
            println!(
                "frame {}: {}x{} @ {}x ({} nodes, {} {tag}{ws})",
                self.frame_count,
                phys.width,
                phys.height,
                scale.as_f32(),
                self.tree.node_count(),
                self.last_cmds.len()
            );
        }
        ControlFlow::Continue
    }

    fn pointer_press(&mut self, wh: &WindowHandle, x: f32, y: f32) {
        let focus_before = self.tree.focused();
        let mut redraw = false;
        let mut prevented = false;
        if let Some(HandlerDispatch { node, handler, result, prevented: p }) =
            dispatch_pointer_down(&mut self.engine, &mut self.tree, x, y)
        {
            prevented = p;
            match result {
                Ok(changed) => redraw |= changed,
                Err(err) => eprintln!("js pointerdown handler error: {err}"),
            }
            redraw |= self.tree.is_dirty();
            if self.config.stats {
                println!("pointerdown ({x:.1}, {y:.1}) -> node {}, handler {}", node.0, handler.0);
            }
        }
        if !prevented {
            if let Some(HandlerDispatch { node, handler, result, .. }) =
                dispatch_click(&mut self.engine, &mut self.tree, x, y)
            {
                match result {
                    Ok(changed) => {
                        if self.config.stats {
                            println!(
                                "click ({x:.1}, {y:.1}) -> node {}, handler {}, dirty={changed}",
                                node.0, handler.0
                            );
                        }
                        redraw |= changed;
                    }
                    Err(err) => eprintln!("js handler error: {err}"),
                }
                if let Some(text) = self.engine.take_copied_text() {
                    wh.set_clipboard_text(&text);
                }
            }
        }
        redraw |= self.drain();
        if redraw || self.tree.focused() != focus_before || self.tree.is_dirty() {
            wh.request_redraw();
        }
    }

    fn key_down(&mut self, wh: &WindowHandle, key: Key) {
        let mut prevented = false;
        match dispatch_key_down(&mut self.engine, &mut self.tree, key_label(key)) {
            Ok((changed, p)) => {
                prevented = p;
                if changed {
                    wh.request_redraw();
                }
            }
            Err(err) => eprintln!("js keydown handler error: {err}"),
        }
        if !prevented {
            let (label, dispatch) = match key {
                Key::Copy => {
                    if let Some(sel) = self.tree.selected_text() {
                        wh.set_clipboard_text(&sel);
                    }
                    ("copy", InputDispatch::None)
                }
                Key::Cut => {
                    let (cut, d) = self.tree.cut_selection();
                    if let Some(sel) = cut {
                        wh.set_clipboard_text(&sel);
                    }
                    ("cut", d)
                }
                Key::Paste => (
                    "paste",
                    wh.get_clipboard_text()
                        .map(|c| self.tree.dispatch_text(&c.replace(['\r', '\n'], " ")))
                        .unwrap_or(InputDispatch::None),
                ),
                other => {
                    ("key", key_action(other).map_or(InputDispatch::None, |action| self.tree.dispatch_key(action)))
                }
            };
            handle_input_dispatch(dispatch, label, &mut self.engine, &mut self.tree, wh);
        }
        if self.drain() {
            wh.request_redraw();
        }
    }
}

fn desktop_call(
    wh: &WindowHandle,
    request: &apus_js::DesktopRequest,
) -> Result<Option<String>, (&'static str, String)> {
    let arg = request.argument.as_str();
    if arg.contains('\0') || (request.extra.contains('\0') && !matches!(request.method.as_str(), "writeText" | "kvSet"))
    {
        return Err(("INVALID_ARGUMENT", "Embedded NUL".into()));
    }
    match request.method.as_str() {
        "openFile" => return Ok(wh.open_file_dialog(arg)),
        "saveFile" => return Ok(wh.save_file_dialog(arg, &request.extra)),
        "readClipboard" => return Ok(wh.get_clipboard_text()),
        "writeClipboard" => wh.set_clipboard_text(arg),
        "theme" => return Ok(Some(if apus_platform::system_theme_is_dark() { "dark" } else { "light" }.into())),
        "setTitle" => wh.set_title(arg),
        "minimize" => wh.minimize(),
        "maximize" => wh.maximize(),
        "restore" => wh.restore(),
        "toggleMaximize" => wh.toggle_maximize(),
        "startDrag" => wh.start_drag(),
        "isMaximized" => return Ok(Some(wh.is_maximized().to_string())),
        "clientSize" => {
            let (size, scale) = (wh.physical_size(), wh.scale_factor().as_f32());
            return Ok(Some(format!("[{},{}]", size.width as f32 / scale, size.height as f32 / scale)));
        }
        "openExternal" => {
            if !(arg.starts_with("https://") || arg.starts_with("http://")) || arg.chars().any(char::is_whitespace) {
                return Err(("INVALID_ARGUMENT", "Expected HTTP(S) URL".into()));
            }
            wh.open_external_url(arg).map_err(|e| ("PLATFORM_ERROR", e.to_string()))?;
        }
        "revealInFolder" => wh.reveal_in_folder(arg).map_err(|e| ("PLATFORM_ERROR", e.to_string()))?,
        "locale" | "reducedMotion" | "isFullscreen" => {
            let value = match request.method.as_str() {
                "locale" => wh.locale(),
                "reducedMotion" => wh.reduced_motion().map(|v| v.to_string()),
                _ => wh.is_fullscreen().map(|v| v.to_string()),
            };
            return value.map(Some).ok_or_else(|| ("PLATFORM_ERROR", request.method.clone()));
        }
        _ => return Err(("UNSUPPORTED", request.method.clone())),
    }
    Ok(None)
}

#[derive(Clone, Copy, Debug)]
pub struct MemInfo {
    pub working_set: usize,
    pub peak_working_set: usize,
}

#[cfg(windows)]
pub fn process_memory() -> Option<MemInfo> {
    #[repr(C)]
    #[derive(Default)]
    struct ProcessMemoryCounters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }
    extern "system" {
        fn GetCurrentProcess() -> *mut core::ffi::c_void;
        fn K32GetProcessMemoryInfo(p: *mut core::ffi::c_void, c: *mut ProcessMemoryCounters, cb: u32) -> i32;
    }
    let mut c = ProcessMemoryCounters { cb: std::mem::size_of::<ProcessMemoryCounters>() as u32, ..Default::default() };
    // SAFETY: `GetCurrentProcess` returns a pseudo-handle; `c` is a valid PROCESS_MEMORY_COUNTERS.
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    (ok != 0).then_some(MemInfo { working_set: c.working_set_size, peak_working_set: c.peak_working_set_size })
}

#[cfg(not(windows))]
pub fn process_memory() -> Option<MemInfo> {
    None
}

#[test]
fn caret_resets_after_typing_and_stops_when_inactive() {
    let mut blink = CaretBlink::default();
    let now = Instant::now();
    let period = Duration::from_millis(500);
    assert!(!blink.update(now, Some(period), true));
    assert!(!blink.update(now + period / 2, Some(period), false));
    assert!(blink.update(now + period, Some(period), false));
    assert!(blink.hidden);
    assert!(blink.update(now + period, Some(period), true));
    assert!(!blink.hidden);
    blink.update(now + period, None, false);
    assert_eq!(blink.deadline, None);
}
