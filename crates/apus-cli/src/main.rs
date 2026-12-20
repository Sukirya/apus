use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(feature = "vulkan")]
use apus_gpu::vulkan::{OffscreenTarget, VulkanContext, WindowTarget};
use apus_gpu::{DrawCmd, PhysicalSize, Rect as GpuRect, Renderer, SurfaceDesc};
use apus_js::JsEngine;
use apus_platform::{
    ButtonState, ControlFlow, CursorKind, Key, PointerButton, Window, WindowConfig, WindowEvent,
    WindowHandle,
};
#[cfg(feature = "vulkan")]
use apus_render::lower_display_list;
use apus_render::{
    diff_display_list, encode_png, DirtyRegion, Framebuffer, PixelFormat, SoftwareRenderer,
};
use apus_runtime::{CursorStyle, InputDispatch, KeyAction, UiTree};

const USAGE: &str = "\
apus — Apus CLI

USAGE:
    apus run-js <app.js> [--backend software|vulkan] [--width <px>] [--height <px>] [--stats]
    apus render-js <app.js> [--backend software|vulkan] [--width <px>] [--height <px>] [--scale <f>] [--click <x,y>]... [--drag <x1,y1,x2,y2>]... [--wheel <x,y,dy>]... [--type <text>]... [--key <name>]... [--wait <ms>]... [--out <out.png>] [--stats]
    apus bench <app.js> [--backend software|vulkan] [--width <px>] [--height <px>] [--frames <n>]
";

const CLEAR_COLOR: [u8; 4] = [236, 238, 242, 255];

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("error: {msg}");
            ExitCode::FAILURE
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Backend {
    Software,
    Vulkan,
}

#[derive(Clone, Copy)]
enum Subcommand {
    RunJs,
    RenderJs,
    Bench,
}

enum ScriptAction {
    Click(f32, f32),
    Drag(f32, f32, f32, f32),
    Wheel(f32, f32, f32),
    Type(String),
    Key(KeyAction),
    Wait(u64),
}

struct CliArgs {
    cmd: Subcommand,
    path: String,
    backend: Backend,
    width: Option<f32>,
    height: Option<f32>,
    scale: f32,
    actions: Vec<ScriptAction>,
    frames: usize,
    out: Option<String>,
    stats: bool,
}

fn parse_args() -> Result<CliArgs, String> {
    let mut it = std::env::args().skip(1);
    let Some(raw_cmd) = it.next() else {
        return Err(format!("missing subcommand\n\n{USAGE}"));
    };
    if matches!(raw_cmd.as_str(), "-h" | "--help" | "help") {
        print!("{USAGE}");
        std::process::exit(0);
    }
    let cmd = match raw_cmd.as_str() {
        "run-js" => Subcommand::RunJs,
        "render-js" => Subcommand::RenderJs,
        "bench" => Subcommand::Bench,
        _ => return Err(format!("unknown subcommand `{raw_cmd}`\n\n{USAGE}")),
    };

    let mut args = CliArgs {
        cmd,
        path: String::new(),
        backend: Backend::Software,
        width: None,
        height: None,
        scale: 1.0,
        actions: Vec::new(),
        frames: 60,
        out: None,
        stats: false,
    };

    while let Some(a) = it.next() {
        match a.as_str() {
            "--backend" => {
                args.backend = match it.next().ok_or("--backend needs a value")?.as_str() {
                    "software" => Backend::Software,
                    "vulkan" => Backend::Vulkan,
                    other => return Err(format!("unknown backend `{other}` (expected software|vulkan)")),
                };
            }
            "--width" => args.width = Some(parse_pos(&it.next().ok_or("--width needs a value")?)?),
            "--height" => args.height = Some(parse_pos(&it.next().ok_or("--height needs a value")?)?),
            "--scale" => args.scale = parse_pos(&it.next().ok_or("--scale needs a value")?)?,
            "--click" => {
                let raw = it.next().ok_or("--click needs x,y")?;
                let (xs, ys) = raw.split_once(',').ok_or_else(|| format!("invalid --click `{raw}`"))?;
                args.actions.push(ScriptAction::Click(parse_f32(xs)?, parse_f32(ys)?));
            }
            "--drag" => {
                let raw = it.next().ok_or("--drag needs x1,y1,x2,y2")?;
                let p: Vec<&str> = raw.split(',').collect();
                if p.len() != 4 {
                    return Err(format!("invalid --drag `{raw}` (expected x1,y1,x2,y2)"));
                }
                args.actions.push(ScriptAction::Drag(
                    parse_f32(p[0])?,
                    parse_f32(p[1])?,
                    parse_f32(p[2])?,
                    parse_f32(p[3])?,
                ));
            }
            "--wheel" => {
                let raw = it.next().ok_or("--wheel needs x,y,dy")?;
                let p: Vec<&str> = raw.split(',').collect();
                if p.len() != 3 {
                    return Err(format!("invalid --wheel `{raw}` (expected x,y,dy)"));
                }
                args.actions.push(ScriptAction::Wheel(parse_f32(p[0])?, parse_f32(p[1])?, parse_f32(p[2])?));
            }
            "--type" => {
                let text = it.next().ok_or("--type needs a value")?;
                args.actions.push(ScriptAction::Type(text));
            }
            "--key" => {
                let raw = it.next().ok_or("--key needs a value")?;
                let key = match raw.to_ascii_lowercase().as_str() {
                    "enter" | "return" => KeyAction::Enter,
                    "newline" | "shift+enter" => KeyAction::InsertNewline,
                    "backspace" => KeyAction::Backspace,
                    "delete" => KeyAction::Delete,
                    "left" => KeyAction::Left,
                    "right" => KeyAction::Right,
                    "up" => KeyAction::Up,
                    "down" => KeyAction::Down,
                    "home" => KeyAction::Home,
                    "end" => KeyAction::End,
                    "escape" | "esc" => KeyAction::Escape,
                    _ => return Err(format!("unknown --key `{raw}`")),
                };
                args.actions.push(ScriptAction::Key(key));
            }
            "--wait" => {
                let raw = it.next().ok_or("--wait needs milliseconds")?;
                let ms = raw
                    .parse::<u64>()
                    .map_err(|_| format!("invalid --wait `{raw}`"))?;
                args.actions.push(ScriptAction::Wait(ms));
            }
            "--frames" => {
                let raw = it.next().ok_or("--frames needs a value")?;
                args.frames = raw
                    .parse::<usize>()
                    .ok()
                    .filter(|&n| n > 0)
                    .ok_or_else(|| format!("invalid frame count `{raw}`"))?;
            }
            "--out" => args.out = Some(it.next().ok_or("--out needs a value")?),
            "--stats" => args.stats = true,
            "-h" | "--help" => {
                print!("{USAGE}");
                std::process::exit(0);
            }
            other if other.starts_with("--") => return Err(format!("unknown option `{other}`")),
            other if args.path.is_empty() => args.path = other.to_string(),
            other => return Err(format!("unexpected argument `{other}`")),
        }
    }
    if args.path.is_empty() {
        return Err("missing input file argument".into());
    }
    Ok(args)
}

fn parse_pos(s: &str) -> Result<f32, String> {
    parse_f32(s)
        .ok()
        .filter(|v| v.is_finite() && *v > 0.0)
        .ok_or_else(|| format!("invalid positive number `{s}`"))
}

fn parse_f32(s: &str) -> Result<f32, String> {
    s.trim()
        .parse::<f32>()
        .map_err(|_| format!("invalid number `{s}`"))
}

fn run() -> Result<(), String> {
    let args = parse_args()?;
    match args.cmd {
        Subcommand::RunJs => run_js_window(&args),
        Subcommand::RenderJs => run_render_js(&args),
        Subcommand::Bench => run_bench(&args),
    }
}

fn load_js_app(path: &str) -> Result<(JsEngine, UiTree), String> {
    let src = std::fs::read_to_string(path).map_err(|e| format!("cannot read `{path}`: {e}"))?;
    let mut engine = JsEngine::new().map_err(|e| e.to_string())?;
    let mut tree = UiTree::new();
    engine.eval_module(path, &src, &mut tree).map_err(|e| e.to_string())?;
    Ok((engine, tree))
}

fn write_png(out_path: &str, fb: &Framebuffer) -> Result<usize, String> {
    let png = encode_png(fb);
    if let Some(parent) = Path::new(out_path).parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create `{}`: {e}", parent.display()))?;
    }
    std::fs::write(out_path, &png).map_err(|e| format!("cannot write `{out_path}`: {e}"))?;
    Ok(png.len())
}

fn render_cmds_to_fb(
    backend: Backend,
    cmds: &[DrawCmd],
    lw: f32,
    lh: f32,
    scale: f32,
) -> Result<(String, Framebuffer), String> {
    let phys_w = (lw * scale).round().max(1.0) as u32;
    let phys_h = (lh * scale).round().max(1.0) as u32;
    match backend {
        Backend::Software => {
            let mut r = SoftwareRenderer;
            let mut fb = r
                .create_surface(SurfaceDesc { width: phys_w, height: phys_h, scale })
                .map_err(|e| e.to_string())?;
            r.submit(&mut fb, cmds).map_err(|e| e.to_string())?;
            Ok((r.name().to_string(), fb))
        }
        #[cfg(feature = "vulkan")]
        Backend::Vulkan => {
            let mut vk = VulkanContext::new(false).map_err(|e| e.to_string())?;
            let info = vk.device_info().clone();
            let target = vk
                .create_offscreen(PhysicalSize { width: phys_w, height: phys_h })
                .map_err(|e| e.to_string())?;
            let scene = lower_display_list(cmds);
            let pixels = vk
                .render_offscreen(&target, &scene.as_frame(lw, lh))
                .map_err(|e| e.to_string())?;
            let label = format!(
                "vulkan ({}, {}.{}.{})",
                info.name, info.api_version.0, info.api_version.1, info.api_version.2
            );
            Ok((label, Framebuffer::from_pixels(phys_w, phys_h, scale, pixels)))
        }
        #[cfg(not(feature = "vulkan"))]
        Backend::Vulkan => Err("vulkan backend disabled (rebuild with `--features vulkan`)".into()),
    }
}

enum WindowRenderer {
    #[cfg(feature = "vulkan")]
    Vulkan {
        vk: Box<VulkanContext>,
        target: Box<WindowTarget>,
    },
    Software {
        renderer: SoftwareRenderer,
        fb: Option<Framebuffer>,
        last_cmds: Vec<DrawCmd>,
    },
}

fn run_js_window(args: &CliArgs) -> Result<(), String> {
    let (mut engine, mut tree) = load_js_app(&args.path)?;
    let init_w = args.width.unwrap_or(720.0).round() as u32;
    let init_h = args.height.unwrap_or(320.0).round() as u32;
    let window = Window::create(WindowConfig::new(format!("Apus — {}", args.path), init_w, init_h))
        .map_err(|e| e.to_string())?;
    let waker = window.waker();
    engine.set_waker(Arc::new(move || waker.wake()));

    let mut win_renderer = match args.backend {
        #[cfg(feature = "vulkan")]
        Backend::Vulkan => {
            let vk = VulkanContext::new(true).map_err(|e| e.to_string())?;
            if args.stats {
                let info = vk.device_info();
                println!(
                    "backend: vulkan ({}, {}.{}.{})",
                    info.name, info.api_version.0, info.api_version.1, info.api_version.2
                );
            }
            let target = vk
                .create_window_target(window.raw_handle(), window.physical_size())
                .map_err(|e| e.to_string())?;
            WindowRenderer::Vulkan { vk: Box::new(vk), target: Box::new(target) }
        }
        #[cfg(not(feature = "vulkan"))]
        Backend::Vulkan => return Err("vulkan backend disabled (rebuild with `--features vulkan`)".into()),
        Backend::Software => {
            if args.stats {
                println!("backend: software (native BGRA Win32 DIB + dirty rect, zero GPU driver)");
            }
            WindowRenderer::Software {
                renderer: SoftwareRenderer,
                fb: None,
                last_cmds: Vec::new(),
            }
        }
    };

    let mut frame_count = 0u64;
    let mut last_tick = Instant::now();
    window.run(|wh, event| {
        let flow = match event {
            WindowEvent::Resized { physical, .. } | WindowEvent::ScaleFactorChanged { physical, .. } => {
                match win_renderer {
                    #[cfg(feature = "vulkan")]
                    WindowRenderer::Vulkan { ref mut target, .. } => target.resize(physical),
                    WindowRenderer::Software { ref mut last_cmds, .. } => last_cmds.clear(),
                }
                let _ = physical;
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
                let cmds = tree.build_display_list(CLEAR_COLOR);
                let (label, count) = match win_renderer {
                    #[cfg(feature = "vulkan")]
                    WindowRenderer::Vulkan { ref mut vk, ref mut target } => {
                        let scene = lower_display_list(&cmds);
                        if let Err(err) = vk.render_window(target, &scene.as_frame(lw, lh)) {
                            eprintln!("render error: {err}");
                            return ControlFlow::Exit;
                        }
                        ("quads", scene.quads.len())
                    }
                    WindowRenderer::Software { ref mut renderer, ref mut fb, ref mut last_cmds } => {
                        let (sw, sh, dpi) = (phys.width.max(1), phys.height.max(1), scale.as_f32());
                        let (surface, resized) = match fb {
                            Some(b) if b.width == sw && b.height == sh && (b.scale - dpi).abs() < 0.001 => (b, false),
                            slot => (slot.insert(Framebuffer::with_format(sw, sh, dpi, PixelFormat::Bgra)), true),
                        };
                        let viewport = GpuRect { x: 0.0, y: 0.0, w: lw, h: lh };
                        let dirty = if resized || last_cmds.is_empty() {
                            DirtyRegion::Full
                        } else {
                            diff_display_list(last_cmds, &cmds, viewport)
                        };
                        match dirty {
                            DirtyRegion::None => {
                                wh.present_bgra(surface.width, surface.height, &surface.pixels);
                            }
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
                        *last_cmds = cmds;
                        let tag = match dirty {
                            DirtyRegion::None => "cmds (cached)",
                            DirtyRegion::Rect(_) => "cmds (dirty)",
                            DirtyRegion::Full => "cmds",
                        };
                        (tag, last_cmds.len())
                    }
                };
                frame_count += 1;
                if args.stats {
                    let ws = process_memory()
                        .map(|m| format!(", ws={} KiB", m.working_set / 1024))
                        .unwrap_or_default();
                    println!(
                        "frame {frame_count}: {}x{} @ {}x ({} nodes, {count} {label}{ws})",
                        phys.width, phys.height, scale.as_f32(), tree.node_count()
                    );
                }
                ControlFlow::Continue
            }
        WindowEvent::PointerButton { button: PointerButton::Primary, state: ButtonState::Pressed, x, y } => {
            let focus_before = tree.focused();
            let mut redraw = false;
            if let Some((node_id, handler_id)) = tree.dispatch_click(x, y) {
                match engine.dispatch_handler(handler_id, &mut tree) {
                    Ok(changed) => {
                        if args.stats {
                            println!("click ({x:.1}, {y:.1}) -> node {}, handler {}, dirty={changed}", node_id.0, handler_id.0);
                        }
                        redraw = changed;
                    }
                    Err(err) => eprintln!("js handler error: {err}"),
                }
                if let Some(text) = engine.take_copied_text() {
                    wh.set_clipboard_text(&text);
                }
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
            if changed {
                wh.request_redraw();
            }
            ControlFlow::Continue
        }
        WindowEvent::PointerWheel { x, y, delta_y } => {
            if tree.dispatch_wheel(x, y, delta_y) {
                wh.request_redraw();
            }
            ControlFlow::Continue
        }
        WindowEvent::KeyDown(key) => {
            let (label, dispatch) = match key {
                Key::Copy => {
                    if let Some(sel) = tree.selected_text() {
                        wh.set_clipboard_text(&sel);
                    }
                    return ControlFlow::Continue;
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
                Key::Backspace => ("key", tree.dispatch_key(KeyAction::Backspace)),
                Key::Delete => ("key", tree.dispatch_key(KeyAction::Delete)),
                Key::Enter => ("key", tree.dispatch_key(KeyAction::Enter)),
                Key::InsertNewline => ("key", tree.dispatch_key(KeyAction::InsertNewline)),
                Key::Left => ("key", tree.dispatch_key(KeyAction::Left)),
                Key::Right => ("key", tree.dispatch_key(KeyAction::Right)),
                Key::Up => ("key", tree.dispatch_key(KeyAction::Up)),
                Key::Down => ("key", tree.dispatch_key(KeyAction::Down)),
                Key::Home => ("key", tree.dispatch_key(KeyAction::Home)),
                Key::End => ("key", tree.dispatch_key(KeyAction::End)),
                Key::Escape => ("key", tree.dispatch_key(KeyAction::Escape)),
                Key::SelectAll => ("key", tree.dispatch_key(KeyAction::SelectAll)),
            };
            handle_input_dispatch(dispatch, label, &mut engine, &mut tree, wh);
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
        if let Some(text) = engine.take_copied_text() {
            wh.set_clipboard_text(&text);
        }
        wh.set_animation_active(tree.has_active_animations());
        wh.schedule_wakeup(
            engine
                .next_timer_delay()
                .map(|d| d.as_millis().min(u32::MAX as u128) as u32),
        );
        flow
    });
    if args.stats {
        println!("exited after {frame_count} rendered frames");
    }
    Ok(())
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
            if let Err(err) = engine.dispatch_handler_arg(handler, Some(&value), tree) {
                eprintln!("js {label} handler error: {err}");
            }
            if let Some(text) = engine.take_copied_text() {
                wh.set_clipboard_text(&text);
            }
            wh.request_redraw();
        }
    }
}

fn run_render_js(args: &CliArgs) -> Result<(), String> {
    let total_start = Instant::now();
    let (mut engine, mut tree) = load_js_app(&args.path)?;
    let (lw, lh) = (args.width.unwrap_or(720.0), args.height.unwrap_or(320.0));

    tree.layout(lw, lh);
    let mut actions_run = 0usize;
    for action in &args.actions {
        match action {
            ScriptAction::Click(cx, cy) => {
                let focus_before = tree.focused();
                if let Some((_node, handler)) = tree.dispatch_click(*cx, *cy) {
                    engine.dispatch_handler(handler, &mut tree).map_err(|e| e.to_string())?;
                }
                if tree.focused() != focus_before || tree.is_dirty() {
                    tree.layout(lw, lh);
                }
                actions_run += 1;
            }
            ScriptAction::Drag(x1, y1, x2, y2) => {
                if let Some((_node, handler)) = tree.dispatch_click(*x1, *y1) {
                    engine.dispatch_handler(handler, &mut tree).map_err(|e| e.to_string())?;
                }
                tree.dispatch_pointer_move(*x2, *y2);
                tree.dispatch_pointer_up();
                tree.layout(lw, lh);
                actions_run += 1;
            }
            ScriptAction::Wheel(wx, wy, dy) => {
                if tree.dispatch_wheel(*wx, *wy, *dy) {
                    tree.layout(lw, lh);
                }
                actions_run += 1;
            }
            ScriptAction::Type(text) => {
                if let InputDispatch::Callback { handler, value, .. } = tree.dispatch_text(text) {
                    engine.dispatch_handler_arg(handler, Some(&value), &mut tree).map_err(|e| e.to_string())?;
                }
                tree.layout(lw, lh);
                actions_run += 1;
            }
            ScriptAction::Key(key) => {
                if let InputDispatch::Callback { handler, value, .. } = tree.dispatch_key(*key) {
                    engine.dispatch_handler_arg(handler, Some(&value), &mut tree).map_err(|e| e.to_string())?;
                }
                tree.layout(lw, lh);
                actions_run += 1;
            }
            ScriptAction::Wait(ms) => {
                let deadline = Instant::now() + Duration::from_millis(*ms);
                let mut last = Instant::now();
                loop {
                    let now = Instant::now();
                    let dt = (now - last).as_secs_f32() * 1000.0;
                    last = now;
                    let mut dirty = engine.poll_timers(&mut tree).map_err(|e| e.to_string())?;
                    dirty |= tree.tick_animations(dt);
                    if dirty {
                        tree.layout(lw, lh);
                    }
                    if now >= deadline {
                        break;
                    }
                    let rem = deadline.saturating_duration_since(now);
                    let step = engine
                        .next_timer_delay()
                        .unwrap_or(Duration::from_millis(16))
                        .min(Duration::from_millis(16))
                        .min(rem);
                    if !step.is_zero() {
                        std::thread::sleep(step);
                    }
                }
                actions_run += 1;
            }
        }
    }

    let cmds = tree.build_display_list(CLEAR_COLOR);
    let (backend_label, fb) = render_cmds_to_fb(args.backend, &cmds, lw, lh, args.scale)?;
    let out_path = args.out.clone().unwrap_or_else(|| "out.png".into());
    let png_len = write_png(&out_path, &fb)?;

    if args.stats {
        println!("backend: {backend_label} ({}x{} @ {}x)", fb.width, fb.height, args.scale);
        println!(
            "nodes: {}, draw commands: {}, actions: {actions_run}",
            tree.node_count(), cmds.len()
        );
        println!("total:   {}", fmt_ms(total_start.elapsed()));
    }
    println!("wrote {out_path} ({png_len} bytes, {}x{})", fb.width, fb.height);
    Ok(())
}

fn run_bench(args: &CliArgs) -> Result<(), String> {
    let mem_baseline = process_memory();
    let t_js = Instant::now();
    let (_engine, mut tree) = load_js_app(&args.path)?;
    let js_init_ms = t_js.elapsed();
    let mem_after_js = process_memory();

    let (lw, lh) = (args.width.unwrap_or(760.0), args.height.unwrap_or(480.0));
    let phys = PhysicalSize { width: lw.round() as u32, height: lh.round() as u32 };

    enum BenchTarget {
        Software { renderer: SoftwareRenderer, fb: Framebuffer },
        #[cfg(feature = "vulkan")]
        Vulkan { vk: Box<VulkanContext>, target: OffscreenTarget },
    }

    let t_init = Instant::now();
    let (mut target, backend_label) = match args.backend {
        Backend::Software => {
            let mut r = SoftwareRenderer;
            let fb = r
                .create_surface(SurfaceDesc { width: phys.width, height: phys.height, scale: 1.0 })
                .map_err(|e| e.to_string())?;
            (BenchTarget::Software { renderer: r, fb }, "software (CPU scanline)".to_string())
        }
        #[cfg(feature = "vulkan")]
        Backend::Vulkan => {
            let vk = VulkanContext::new(false).map_err(|e| e.to_string())?;
            let info = vk.device_info().clone();
            let off = vk.create_offscreen(phys).map_err(|e| e.to_string())?;
            let label = format!(
                "vulkan ({}, {}.{}.{})",
                info.name, info.api_version.0, info.api_version.1, info.api_version.2
            );
            (BenchTarget::Vulkan { vk: Box::new(vk), target: off }, label)
        }
        #[cfg(not(feature = "vulkan"))]
        Backend::Vulkan => return Err("vulkan backend disabled (rebuild with `--features vulkan`)".into()),
    };
    let init_ms = t_init.elapsed();
    let mem_after_backend = process_memory();

    let (mut layout_us, mut render_us, mut total_us) = (
        Vec::with_capacity(args.frames),
        Vec::with_capacity(args.frames),
        Vec::with_capacity(args.frames),
    );
    let mut last_hash = 0u64;

    for i in 0..args.frames {
        tree.invalidate_layout();
        let t0 = Instant::now();
        tree.layout(lw, lh);
        let t1 = Instant::now();
        let cmds = tree.build_display_list(CLEAR_COLOR);
        let (len, first) = match target {
            BenchTarget::Software { ref mut renderer, ref mut fb } => {
                renderer.submit(fb, &cmds).map_err(|e| e.to_string())?;
                (fb.pixels.len(), fb.pixels[0])
            }
            #[cfg(feature = "vulkan")]
            BenchTarget::Vulkan { ref mut vk, ref target } => {
                let scene = lower_display_list(&cmds);
                let px = vk.render_offscreen(target, &scene.as_frame(lw, lh)).map_err(|e| e.to_string())?;
                (px.len(), px[0])
            }
        };
        let t2 = Instant::now();
        last_hash ^= std::hint::black_box(len as u64 ^ first as u64 ^ i as u64);
        layout_us.push(t1.duration_since(t0).as_micros() as f64);
        render_us.push(t2.duration_since(t1).as_micros() as f64);
        total_us.push(t2.duration_since(t0).as_micros() as f64);
    }

    let mem_final = process_memory();
    let stats_line = |label: &str, samples: &mut Vec<f64>| {
        samples.sort_by(|a, b| a.total_cmp(b));
        let (min, med, max) = (samples[0] / 1000.0, samples[samples.len() / 2] / 1000.0, samples[samples.len() - 1] / 1000.0);
        println!("{label:<14} median {med:.3} ms  (range {min:.3} .. {max:.3} ms, n={})", samples.len());
    };

    println!("backend:       {backend_label}");
    println!("scene:         {}x{}, {} nodes (checksum {last_hash})", phys.width, phys.height, tree.node_count());
    println!("js+mount init: {}", fmt_ms(js_init_ms));
    println!("backend init:  {}", fmt_ms(init_ms));
    stats_line("layout:", &mut layout_us);
    stats_line("render:", &mut render_us);
    stats_line("frame total:", &mut total_us);
    if let (Some(b), Some(j), Some(v), Some(f)) = (mem_baseline, mem_after_js, mem_after_backend, mem_final) {
        println!(
            "memory (KiB):  baseline={} -> +quickjs={} (+{}) -> +backend={} (+{}) -> after_frames={} (peak={})",
            b.working_set / 1024,
            j.working_set / 1024,
            j.working_set.saturating_sub(b.working_set) / 1024,
            v.working_set / 1024,
            v.working_set.saturating_sub(j.working_set) / 1024,
            f.working_set / 1024,
            f.peak_working_set / 1024,
        );
    }
    Ok(())
}

fn fmt_ms(d: Duration) -> String {
    format!("{:.3} ms", d.as_secs_f64() * 1000.0)
}

#[derive(Clone, Copy, Debug)]
struct MemInfo {
    working_set: usize,
    peak_working_set: usize,
}

#[cfg(windows)]
fn process_memory() -> Option<MemInfo> {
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
    let mut c = ProcessMemoryCounters {
        cb: std::mem::size_of::<ProcessMemoryCounters>() as u32,
        ..Default::default()
    };
    // SAFETY: `GetCurrentProcess` returns a pseudo-handle; `c` is a valid PROCESS_MEMORY_COUNTERS.
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    (ok != 0).then_some(MemInfo {
        working_set: c.working_set_size,
        peak_working_set: c.peak_working_set_size,
    })
}

#[cfg(not(windows))]
fn process_memory() -> Option<MemInfo> {
    None
}
