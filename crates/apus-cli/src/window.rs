use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use apus_gpu::{DrawCmd, Rect as GpuRect};
use apus_js::JsEngine;
use apus_platform::{
    ButtonState, ControlFlow, CursorKind, Key, PointerButton, Window, WindowConfig, WindowEvent, WindowHandle,
};
use apus_render::{diff_display_list, DirtyRegion, Framebuffer, PixelFormat, SoftwareRenderer};
use apus_runtime::{CursorStyle, HandlerId, InputDispatch, KeyAction, NodeId, UiTree};

use crate::bench::process_memory;
use crate::hmr::{append_error_overlay, dev_output_path, DevOverlay, DevWatcher, HmrEvent};
use crate::{load_js_app, Backend, CliArgs, CLEAR_COLOR};

pub(crate) fn run_js_window(args: &CliArgs) -> Result<(), String> {
    let (engine, tree) = load_js_app(&args.path)?;
    let init_w = args.width.unwrap_or(720.0).round() as u32;
    let init_h = args.height.unwrap_or(320.0).round() as u32;
    let window = Window::create(WindowConfig::new(format!("Apus — {}", args.path), init_w, init_h))
        .map_err(|e| e.to_string())?;
    run_window_loop(args, window, engine, tree, None, None)
}

pub(crate) fn run_dev_window(args: &CliArgs) -> Result<(), String> {
    if !Path::new(&args.path).is_file() {
        return Err(format!("cannot find `{}`", args.path));
    }
    let out_path = dev_output_path(&args.path);
    let out_str = out_path.to_string_lossy().into_owned();
    let init_w = args.width.unwrap_or(1120.0).round() as u32;
    let init_h = args.height.unwrap_or(680.0).round() as u32;
    let window = Window::create(WindowConfig::new(format!("Apus Dev — {}", args.path), init_w, init_h))
        .map_err(|e| e.to_string())?;
    let waker = window.waker();
    let watcher = DevWatcher::spawn(&args.path, &out_str, Arc::new(move || waker.wake()))?;

    let mut engine = JsEngine::new().map_err(|e| e.to_string())?;
    let mut tree = UiTree::new();
    let mut overlay: Option<DevOverlay> = None;

    match watcher.recv_initial()? {
        HmrEvent::Compiled { path, ms, version } => {
            if args.stats {
                println!("hmr initial build #{version} ({ms:.1} ms)");
            }
            match std::fs::read_to_string(&path) {
                Ok(src) => {
                    if let Err(err) = engine.eval_module(&format!("{path}#v{version}"), &src, &mut tree) {
                        overlay = Some(DevOverlay {
                            title: "Runtime Error".into(),
                            lines: err.to_string().lines().map(str::to_string).collect(),
                        });
                    }
                }
                Err(err) => {
                    overlay = Some(DevOverlay {
                        title: "Load Error".into(),
                        lines: vec![format!("cannot read `{path}`: {err}")],
                    });
                }
            }
        }
        HmrEvent::Error { lines, ms } => {
            if args.stats {
                println!("hmr initial compile error ({ms:.1} ms)");
            }
            overlay = Some(DevOverlay { title: format!("Compile Error ({ms:.1} ms)"), lines });
        }
        HmrEvent::Exited { reason } => return Err(reason),
    }

    run_window_loop(args, window, engine, tree, Some(watcher), overlay)
}

fn run_window_loop(
    args: &CliArgs,
    window: Window,
    mut engine: JsEngine,
    mut tree: UiTree,
    watcher: Option<DevWatcher>,
    mut overlay: Option<DevOverlay>,
) -> Result<(), String> {
    let waker = window.waker();
    engine.set_waker(Arc::new(move || waker.wake()));

    let mut renderer = match args.backend {
        Backend::Software => SoftwareRenderer::new(),
        Backend::Gpu => SoftwareRenderer::with_gpu(),
    };
    if args.stats {
        if let Some(info) = renderer.gpu_info() {
            println!("backend: CPU tiles + {} compute coprocessor", info.backend);
        } else {
            println!("backend: software (CPU tiles + native BGRA Win32 DIB + dirty rect)");
        }
    }
    let mut fb: Option<Framebuffer> = None;
    let mut last_cmds: Vec<DrawCmd> = Vec::new();
    let mut frame_count = 0u64;
    let mut last_tick = Instant::now();

    window.run(|wh, event| {
        let mut hmr_redraw = false;
        if let Some(ref watcher) = watcher {
            while let Some(ev) = watcher.try_recv() {
                match ev {
                    HmrEvent::Compiled { path, ms, version } => {
                        match std::fs::read_to_string(&path) {
                            Ok(src) => {
                                let mod_name = format!("{path}#v{version}");
                                let res = if tree.node_count() == 0 {
                                    engine.eval_module(&mod_name, &src, &mut tree)
                                } else {
                                    engine.reload_module(&mod_name, &src, &mut tree)
                                };
                                match res {
                                    Ok(_) => {
                                        overlay = None;
                                        if args.stats {
                                            println!("hmr reloaded #{version} ({ms:.1} ms)");
                                        }
                                    }
                                    Err(err) => {
                                        if args.stats {
                                            eprintln!("hmr runtime error #{version}: {err}");
                                        }
                                        overlay = Some(DevOverlay {
                                            title: "Runtime Error".into(),
                                            lines: err.to_string().lines().map(str::to_string).collect(),
                                        });
                                    }
                                }
                            }
                            Err(err) => {
                                overlay = Some(DevOverlay {
                                    title: "Load Error".into(),
                                    lines: vec![format!("cannot read `{path}`: {err}")],
                                });
                            }
                        }
                        hmr_redraw = true;
                    }
                    HmrEvent::Error { lines, ms } => {
                        if args.stats {
                            eprintln!("hmr compile error ({ms:.1} ms): {} diagnostic(s)", lines.len());
                        }
                        overlay = Some(DevOverlay { title: format!("Compile Error ({ms:.1} ms)"), lines });
                        hmr_redraw = true;
                    }
                    HmrEvent::Exited { reason } => {
                        overlay = Some(DevOverlay { title: "Dev Watcher Stopped".into(), lines: vec![reason] });
                        hmr_redraw = true;
                    }
                }
            }
        }

        let flow = match event {
            WindowEvent::Resized { .. } | WindowEvent::ScaleFactorChanged { .. } => {
                last_cmds.clear();
                ControlFlow::Continue
            }
            WindowEvent::RedrawRequested => {
                let now = Instant::now();
                let dt_ms = (now - last_tick).as_secs_f32() * 1000.0;
                last_tick = now;
                tree.tick_animations(dt_ms);
                let scale = wh.scale_factor();
                let phys = wh.physical_size();
                let (lw, lh) = (scale.logical_width(phys), scale.logical_height(phys));
                tree.layout(lw, lh);
                engine.sync_layout_metrics(&tree);
                match drain_observer_events(&mut engine, &mut tree) {
                    Ok(true) => {
                        tree.layout(lw, lh);
                        engine.sync_layout_metrics(&tree);
                    }
                    Ok(false) => {}
                    Err(err) => eprintln!("js observer error: {err}"),
                }
                let mut cmds = tree.build_display_list(CLEAR_COLOR);
                if let Some(ref ov) = overlay {
                    append_error_overlay(&mut cmds, lw, lh, ov);
                }

                let (sw, sh, dpi) = (phys.width.max(1), phys.height.max(1), scale.as_f32());
                let (surface, resized) = match &mut fb {
                    Some(b) if b.width == sw && b.height == sh && (b.scale - dpi).abs() < 0.001 => (b, false),
                    slot => (slot.insert(Framebuffer::with_format(sw, sh, dpi, PixelFormat::Bgra)), true),
                };
                let viewport = GpuRect { x: 0.0, y: 0.0, w: lw, h: lh };
                let dirty = if resized || last_cmds.is_empty() {
                    DirtyRegion::Full
                } else {
                    diff_display_list(&last_cmds, &cmds, viewport)
                };
                match dirty {
                    DirtyRegion::None => wh.present_bgra(surface.width, surface.height, &surface.pixels),
                    DirtyRegion::Full => {
                        if let Err(err) = renderer.submit_clipped(surface, &cmds, None) {
                            eprintln!("render error: {err}");
                            return ControlFlow::Exit;
                        }
                        wh.present_bgra(surface.width, surface.height, &surface.pixels);
                    }
                    DirtyRegion::Rect(r) => {
                        if let Err(err) = renderer.submit_clipped(surface, &cmds, Some(r)) {
                            eprintln!("render error: {err}");
                            return ControlFlow::Exit;
                        }
                        let px = (r.x * dpi).floor().max(0.0) as i32;
                        let py = (r.y * dpi).floor().max(0.0) as i32;
                        let pr = (r.right() * dpi).ceil().min(sw as f32) as i32;
                        let pb = (r.bottom() * dpi).ceil().min(sh as f32) as i32;
                        wh.present_bgra_rect(
                            surface.width,
                            surface.height,
                            &surface.pixels,
                            (px, py, (pr - px).max(0), (pb - py).max(0)),
                        );
                    }
                }
                last_cmds = cmds;
                frame_count += 1;
                if args.stats {
                    let tag = match dirty {
                        DirtyRegion::None => "cmds (cached)",
                        DirtyRegion::Rect(_) => "cmds (dirty)",
                        DirtyRegion::Full => "cmds",
                    };
                    let ws = process_memory().map(|m| format!(", ws={} KiB", m.working_set / 1024)).unwrap_or_default();
                    println!(
                        "frame {frame_count}: {}x{} @ {}x ({} nodes, {} {tag}{ws})",
                        phys.width,
                        phys.height,
                        scale.as_f32(),
                        tree.node_count(),
                        last_cmds.len()
                    );
                }
                ControlFlow::Continue
            }
            WindowEvent::PointerButton { button: PointerButton::Primary, state: ButtonState::Pressed, x, y } => {
                let focus_before = tree.focused();
                let mut redraw = false;
                let mut pd_prevented = false;
                if let Some(HandlerDispatch { node, handler, result, prevented }) =
                    dispatch_pointer_down(&mut engine, &mut tree, x, y)
                {
                    pd_prevented = prevented;
                    match result {
                        Ok(changed) => redraw |= changed,
                        Err(err) => eprintln!("js pointerdown handler error: {err}"),
                    }
                    redraw |= tree.is_dirty();
                    if args.stats {
                        println!("pointerdown ({x:.1}, {y:.1}) -> node {}, handler {}", node.0, handler.0);
                    }
                }
                if !pd_prevented {
                    if let Some(HandlerDispatch { node, handler, result, .. }) =
                        dispatch_click(&mut engine, &mut tree, x, y)
                    {
                        match result {
                            Ok(changed) => {
                                if args.stats {
                                    println!(
                                        "click ({x:.1}, {y:.1}) -> node {}, handler {}, dirty={changed}",
                                        node.0, handler.0
                                    );
                                }
                                redraw |= changed;
                            }
                            Err(err) => eprintln!("js handler error: {err}"),
                        }
                        if let Some(text) = engine.take_copied_text() {
                            wh.set_clipboard_text(&text);
                        }
                    }
                }
                if let Ok(changed) = drain_observer_events(&mut engine, &mut tree) {
                    redraw |= changed;
                }
                if redraw || tree.focused() != focus_before || tree.is_dirty() {
                    wh.request_redraw();
                }
                ControlFlow::Continue
            }
            WindowEvent::PointerButton { button: PointerButton::Primary, state: ButtonState::Released, .. } => {
                if tree.dispatch_pointer_up() {
                    wh.request_redraw();
                }
                ControlFlow::Continue
            }
            WindowEvent::PointerMoved { x, y } => {
                let (changed, cursor) = tree.dispatch_pointer_move(x, y);
                wh.set_cursor(match cursor {
                    CursorStyle::Default => CursorKind::Default,
                    CursorStyle::Pointer => CursorKind::Pointer,
                    CursorStyle::Text => CursorKind::Text,
                });
                if changed || drain_observer_events(&mut engine, &mut tree).unwrap_or(false) {
                    wh.request_redraw();
                }
                ControlFlow::Continue
            }
            WindowEvent::PointerWheel { x, y, delta_y } => {
                let scrolled = tree.dispatch_wheel(x, y, delta_y);
                let obs = drain_observer_events(&mut engine, &mut tree).unwrap_or(false);
                if scrolled || obs {
                    wh.request_redraw();
                }
                ControlFlow::Continue
            }
            WindowEvent::KeyDown(key) => {
                let mut prevented = false;
                match dispatch_key_down(&mut engine, &mut tree, key_label(key)) {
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
                            if let Some(sel) = tree.selected_text() {
                                wh.set_clipboard_text(&sel);
                            }
                            ("copy", InputDispatch::None)
                        }
                        Key::Cut => {
                            let (cut, d) = tree.cut_selection();
                            if let Some(sel) = cut {
                                wh.set_clipboard_text(&sel);
                            }
                            ("cut", d)
                        }
                        Key::Paste => (
                            "paste",
                            wh.get_clipboard_text()
                                .map(|c| tree.dispatch_text(&c.replace(['\r', '\n'], " ")))
                                .unwrap_or(InputDispatch::None),
                        ),
                        other => {
                            ("key", key_action(other).map_or(InputDispatch::None, |action| tree.dispatch_key(action)))
                        }
                    };
                    handle_input_dispatch(dispatch, label, &mut engine, &mut tree, wh);
                }
                if drain_observer_events(&mut engine, &mut tree).unwrap_or(false) {
                    wh.request_redraw();
                }
                ControlFlow::Continue
            }
            WindowEvent::TextInput(text) => {
                handle_input_dispatch(tree.dispatch_text(&text), "input", &mut engine, &mut tree, wh);
                ControlFlow::Continue
            }
            WindowEvent::ImeComposition { text, committed } => {
                handle_input_dispatch(tree.dispatch_ime(&text, committed), "ime", &mut engine, &mut tree, wh);
                ControlFlow::Continue
            }
            WindowEvent::TimerTick => {
                match engine.poll_timers(&mut tree) {
                    Ok(true) => wh.request_redraw(),
                    Ok(false) => {}
                    Err(err) => eprintln!("js timer error: {err}"),
                }
                ControlFlow::Continue
            }
            WindowEvent::PointerButton { .. } => ControlFlow::Continue,
            WindowEvent::CloseRequested => ControlFlow::Exit,
        };
        if hmr_redraw {
            wh.request_redraw();
        }
        if let Some(text) = engine.take_copied_text() {
            wh.set_clipboard_text(&text);
        }
        wh.set_animation_active(tree.has_active_animations());
        wh.schedule_wakeup(engine.next_timer_delay().map(|d| d.as_millis().min(u32::MAX as u128) as u32));
        flow
    });
    if args.stats {
        println!("exited after {frame_count} rendered frames");
    }
    Ok(())
}

pub(crate) struct HandlerDispatch {
    pub node: NodeId,
    pub handler: HandlerId,
    pub result: Result<bool, String>,
    pub prevented: bool,
}

pub(crate) fn drain_observer_events(engine: &mut JsEngine, tree: &mut UiTree) -> Result<bool, String> {
    let mut changed = false;
    let focus_events = tree.take_focus_events();
    if !focus_events.is_empty() {
        changed |= engine.dispatch_focus_events(&focus_events, tree).map_err(|e| e.to_string())?;
    }
    let scroll_events = tree.take_scroll_events();
    if !scroll_events.is_empty() {
        changed |= engine.dispatch_scroll_events(&scroll_events, tree).map_err(|e| e.to_string())?;
    }
    let resize_events = tree.take_resize_events();
    if !resize_events.is_empty() {
        changed |= engine.dispatch_resize_events(&resize_events, tree).map_err(|e| e.to_string())?;
    }
    Ok(changed)
}

fn dispatch_pointer_down(engine: &mut JsEngine, tree: &mut UiTree, x: f32, y: f32) -> Option<HandlerDispatch> {
    let (path, outside) = tree.dispatch_pointer_down_path(x, y);
    let mut outside_changed = false;
    if !outside.is_empty() {
        match engine.dispatch_outside_targets(&outside, x, y, tree) {
            Ok(c) => outside_changed = c,
            Err(err) => {
                let first = outside[0];
                return Some(HandlerDispatch {
                    node: first.node,
                    handler: first.handler,
                    result: Err(err.to_string()),
                    prevented: false,
                });
            }
        }
    }
    if let Some(path) = path {
        let first = path.listeners[0];
        let res = engine.dispatch_pointer_event_path("pointerdown", &path, x, y, tree);
        let (result, prevented) = match res {
            Ok((changed, prevented)) => (Ok(changed || outside_changed), prevented),
            Err(e) => (Err(e.to_string()), false),
        };
        return Some(HandlerDispatch { node: first.node, handler: first.handler, result, prevented });
    }
    outside.first().map(|first| HandlerDispatch {
        node: first.node,
        handler: first.handler,
        result: Ok(outside_changed),
        prevented: false,
    })
}

fn dispatch_click(engine: &mut JsEngine, tree: &mut UiTree, x: f32, y: f32) -> Option<HandlerDispatch> {
    let path = tree.dispatch_click_path(x, y)?;
    let first = path.listeners[0];
    let (result, prevented) = match engine.dispatch_pointer_event_path("click", &path, x, y, tree) {
        Ok((changed, prevented)) => (Ok(changed), prevented),
        Err(e) => (Err(e.to_string()), false),
    };
    Some(HandlerDispatch { node: first.node, handler: first.handler, result, prevented })
}

pub(crate) fn dispatch_press(engine: &mut JsEngine, tree: &mut UiTree, x: f32, y: f32) -> Result<(), String> {
    let mut prevented = false;
    if let Some(dispatch) = dispatch_pointer_down(engine, tree, x, y) {
        prevented = dispatch.prevented;
        dispatch.result?;
    }
    if !prevented {
        if let Some(dispatch) = dispatch_click(engine, tree, x, y) {
            dispatch.result?;
        }
    }
    let _ = drain_observer_events(engine, tree)?;
    Ok(())
}

pub(crate) fn dispatch_handler_arg(
    engine: &mut JsEngine,
    tree: &mut UiTree,
    handler: HandlerId,
    value: &str,
) -> Result<(), String> {
    engine.dispatch_handler_arg(handler, Some(value), tree).map_err(|e| e.to_string())?;
    Ok(())
}

pub(crate) fn dispatch_key_down(engine: &mut JsEngine, tree: &mut UiTree, label: &str) -> Result<(bool, bool), String> {
    if let Some((path, key)) = tree.dispatch_key_down_path(label) {
        return engine.dispatch_key_event_path(&path, &key, tree).map_err(|e| e.to_string());
    }
    Ok((false, false))
}

fn key_action(key: Key) -> Option<KeyAction> {
    Some(match key {
        Key::Backspace => KeyAction::Backspace,
        Key::Delete => KeyAction::Delete,
        Key::Enter => KeyAction::Enter,
        Key::InsertNewline => KeyAction::InsertNewline,
        Key::Left => KeyAction::Left,
        Key::Right => KeyAction::Right,
        Key::Up => KeyAction::Up,
        Key::Down => KeyAction::Down,
        Key::Home => KeyAction::Home,
        Key::End => KeyAction::End,
        Key::Escape => KeyAction::Escape,
        Key::Tab => KeyAction::Tab { backwards: false },
        Key::ShiftTab => KeyAction::Tab { backwards: true },
        Key::SelectAll => KeyAction::SelectAll,
        Key::Undo => KeyAction::Undo,
        Key::Redo => KeyAction::Redo,
        Key::Copy | Key::Cut | Key::Paste => return None,
    })
}

fn key_label(key: Key) -> &'static str {
    match key {
        Key::Copy => "copy",
        Key::Cut => "cut",
        Key::Paste => "paste",
        _ => key_action(key).map_or("key", |action| action.label()),
    }
}

fn handle_input_dispatch(
    dispatch: InputDispatch,
    label: &str,
    engine: &mut JsEngine,
    tree: &mut UiTree,
    wh: &WindowHandle,
) {
    match dispatch {
        InputDispatch::None => {}
        InputDispatch::RedrawOnly => wh.request_redraw(),
        InputDispatch::Callback { handler, value, .. } => {
            if let Err(err) = dispatch_handler_arg(engine, tree, handler, &value) {
                eprintln!("js {label} handler error: {err}");
            }
            if let Some(text) = engine.take_copied_text() {
                wh.set_clipboard_text(&text);
            }
            wh.request_redraw();
        }
    }
}
