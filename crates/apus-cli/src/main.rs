use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use apus_gpu::vulkan::{OffscreenTarget, VulkanContext, WindowTarget};
use apus_gpu::{DrawCmd, PhysicalSize, Rect as GpuRect, Renderer, SurfaceDesc, TextAlign as GpuTextAlign};
use apus_ir::{Document, Node, NodeKind};
use apus_js::JsEngine;
use apus_layout::{LayoutKind, LayoutNode, LayoutResult, LayoutTree};
use apus_platform::{
    ButtonState, ControlFlow, CursorKind, Key, PointerButton, Window, WindowConfig, WindowEvent,
    WindowHandle,
};
use apus_render::{
    build_display_list_from_views, encode_png, lower_display_list, Framebuffer, LayoutView,
    NodeKindView, SoftwareRenderer,
};
use apus_runtime::{CursorStyle, InputDispatch, KeyAction, UiTree};
use apus_style::{Color as StyleColor, Style};

const USAGE: &str = "\
apus — Apus CLI

USAGE:
    apus render-headless <ir.json> [--backend software|vulkan] [--width <px>] [--height <px>] [--scale <f>] [--out <out.png>] [--stats]
    apus preview <ir.json> [--width <px>] [--height <px>] [--stats]
    apus run-js <app.js> [--backend software|vulkan] [--width <px>] [--height <px>] [--stats]
    apus render-js <app.js> [--backend software|vulkan] [--width <px>] [--height <px>] [--scale <f>] [--click <x,y>]... [--wheel <x,y,dy>]... [--out <out.png>] [--stats]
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
    RenderHeadless,
    Preview,
    RunJs,
    RenderJs,
    Bench,
}

struct CliArgs {
    cmd: Subcommand,
    path: String,
    backend: Backend,
    width: Option<f32>,
    height: Option<f32>,
    scale: f32,
    clicks: Vec<(f32, f32)>,
    wheels: Vec<(f32, f32, f32)>,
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
        "render-headless" => Subcommand::RenderHeadless,
        "preview" => Subcommand::Preview,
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
        clicks: Vec::new(),
        wheels: Vec::new(),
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
                args.clicks.push((parse_f32(xs)?, parse_f32(ys)?));
            }
            "--wheel" => {
                let raw = it.next().ok_or("--wheel needs x,y,dy")?;
                let p: Vec<&str> = raw.split(',').collect();
                if p.len() != 3 {
                    return Err(format!("invalid --wheel `{raw}` (expected x,y,dy)"));
                }
                args.wheels.push((parse_f32(p[0])?, parse_f32(p[1])?, parse_f32(p[2])?));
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
        Subcommand::RenderHeadless => run_render_headless(&args),
        Subcommand::Preview => run_preview(&args),
        Subcommand::RunJs => run_js_window(&args),
        Subcommand::RenderJs => run_render_js(&args),
        Subcommand::Bench => run_bench(&args),
    }
}

fn load_document(path: &str) -> Result<Document, String> {
    let src = std::fs::read_to_string(path).map_err(|e| format!("cannot read `{path}`: {e}"))?;
    apus_ir::document_from_json(&src).map_err(|e| e.to_string())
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

fn layout_and_display_list(doc: &Document, width: f32, height: f32) -> (LayoutResult, Vec<DrawCmd>) {
    let layout = apus_layout::layout(&LayoutTree { root: to_layout_node(&doc.root) }, width, height);
    let views: Vec<LayoutView> = layout
        .flat
        .iter()
        .map(|n| LayoutView {
            kind: match n.kind {
                LayoutKind::View => NodeKindView::View,
                LayoutKind::Text => NodeKindView::Text,
            },
            x: n.rect.x,
            y: n.rect.y,
            w: n.rect.w,
            h: n.rect.h,
            background: n.style.background.map(StyleColor::to_array),
            border_radius: n.style.border_radius,
            color: n.style.color.map(StyleColor::to_array),
            font_size: n.style.font_size,
            text_align: match n.style.text_align {
                apus_style::TextAlign::Start => GpuTextAlign::Start,
                apus_style::TextAlign::Center => GpuTextAlign::Center,
                apus_style::TextAlign::End => GpuTextAlign::End,
            },
            padding: [
                n.style.padding.top,
                n.style.padding.right,
                n.style.padding.bottom,
                n.style.padding.left,
            ],
            clip: n.clip.map(|c| GpuRect { x: c.x, y: c.y, w: c.w, h: c.h }),
            text: n.text.clone(),
        })
        .collect();
    let cmds = build_display_list_from_views(&views, CLEAR_COLOR);
    (layout, cmds)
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
            Ok((label, Framebuffer { width: phys_w, height: phys_h, scale, pixels }))
        }
    }
}

fn run_render_headless(args: &CliArgs) -> Result<(), String> {
    let total_start = Instant::now();
    let t = Instant::now();
    let doc = load_document(&args.path)?;
    let parse_time = t.elapsed();

    let lw = args.width.or(doc.width).unwrap_or(400.0);
    let lh = args.height.or(doc.height).unwrap_or(300.0);

    let t = Instant::now();
    let (layout, cmds) = layout_and_display_list(&doc, lw, lh);
    let layout_time = t.elapsed();

    let t = Instant::now();
    let (backend_label, fb) = render_cmds_to_fb(args.backend, &cmds, lw, lh, args.scale)?;
    let out_path = args.out.clone().unwrap_or_else(|| {
        if Path::new("apus").is_dir() { "apus/target/hello-chat.png" } else { "out.png" }.into()
    });
    let png_len = write_png(&out_path, &fb)?;
    let render_time = t.elapsed();

    if args.stats {
        println!("backend: {backend_label} ({}x{} @ {}x)", fb.width, fb.height, args.scale);
        println!("nodes: {} (layout boxes), draw commands: {}", layout.flat.len(), cmds.len());
        println!("parse:   {}", fmt_ms(parse_time));
        println!("layout:  {}", fmt_ms(layout_time));
        println!("render:  {}", fmt_ms(render_time));
        println!("total:   {}", fmt_ms(total_start.elapsed()));
        if let Some(m) = process_memory() {
            println!(
                "memory:  working set {} KiB, peak working set {} KiB",
                m.working_set / 1024,
                m.peak_working_set / 1024
            );
        }
    }
    println!("wrote {out_path} ({png_len} bytes, {}x{})", fb.width, fb.height);
    Ok(())
}

fn run_preview(args: &CliArgs) -> Result<(), String> {
    let doc = load_document(&args.path)?;
    let init_w = args.width.or(doc.width).unwrap_or(400.0).round() as u32;
    let init_h = args.height.or(doc.height).unwrap_or(300.0).round() as u32;

    let window = Window::create(WindowConfig::new(format!("Apus — {}", args.path), init_w, init_h))
        .map_err(|e| e.to_string())?;
    let mut vk = VulkanContext::new(true).map_err(|e| e.to_string())?;
    let mut target = vk
        .create_window_target(window.raw_handle(), window.physical_size())
        .map_err(|e| e.to_string())?;

    let mut frame_count = 0u64;
    window.run(|wh, event| match event {
        WindowEvent::Resized { physical, .. } | WindowEvent::ScaleFactorChanged { physical, .. } => {
            target.resize(physical);
            ControlFlow::Continue
        }
        WindowEvent::RedrawRequested => {
            let scale = wh.scale_factor();
            let phys = wh.physical_size();
            let (lw, lh) = (scale.logical_width(phys), scale.logical_height(phys));
            let (_layout, cmds) = layout_and_display_list(&doc, lw, lh);
            let scene = lower_display_list(&cmds);
            if let Err(err) = vk.render_window(&mut target, &scene.as_frame(lw, lh)) {
                eprintln!("render error: {err}");
                return ControlFlow::Exit;
            }
            frame_count += 1;
            if args.stats {
                println!(
                    "frame {frame_count}: {}x{} @ {}x ({} quads)",
                    phys.width, phys.height, scale.as_f32(), scene.quads.len()
                );
            }
            ControlFlow::Continue
        }
        WindowEvent::CloseRequested => ControlFlow::Exit,
        _ => ControlFlow::Continue,
    });
    if args.stats {
        println!("exited after {frame_count} rendered frames");
    }
    Ok(())
}

enum WindowRenderer {
    Vulkan {
        vk: Box<VulkanContext>,
        target: Box<WindowTarget>,
    },
    Software {
        renderer: SoftwareRenderer,
        fb: Option<Framebuffer>,
    },
}

fn run_js_window(args: &CliArgs) -> Result<(), String> {
    let (mut engine, mut tree) = load_js_app(&args.path)?;
    let init_w = args.width.unwrap_or(720.0).round() as u32;
    let init_h = args.height.unwrap_or(320.0).round() as u32;
    let window = Window::create(WindowConfig::new(format!("Apus — {}", args.path), init_w, init_h))
        .map_err(|e| e.to_string())?;

    let mut win_renderer = match args.backend {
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
        Backend::Software => {
            if args.stats {
                println!("backend: software (Win32 GDI DIB, zero GPU driver)");
            }
            WindowRenderer::Software { renderer: SoftwareRenderer, fb: None }
        }
    };

    let mut frame_count = 0u64;
    window.run(|wh, event| match event {
        WindowEvent::Resized { physical, .. } | WindowEvent::ScaleFactorChanged { physical, .. } => {
            if let WindowRenderer::Vulkan { ref mut target, .. } = win_renderer {
                target.resize(physical);
            }
            ControlFlow::Continue
        }
        WindowEvent::RedrawRequested => {
            let scale = wh.scale_factor();
            let phys = wh.physical_size();
            let (lw, lh) = (scale.logical_width(phys), scale.logical_height(phys));
            tree.layout(lw, lh);
            let cmds = tree.build_display_list(CLEAR_COLOR);
            let (label, count) = match win_renderer {
                WindowRenderer::Vulkan { ref mut vk, ref mut target } => {
                    let scene = lower_display_list(&cmds);
                    if let Err(err) = vk.render_window(target, &scene.as_frame(lw, lh)) {
                        eprintln!("render error: {err}");
                        return ControlFlow::Exit;
                    }
                    ("quads", scene.quads.len())
                }
                WindowRenderer::Software { ref mut renderer, ref mut fb } => {
                    let (sw, sh, dpi) = (phys.width.max(1), phys.height.max(1), scale.as_f32());
                    let surface = match fb {
                        Some(b) if b.width == sw && b.height == sh && (b.scale - dpi).abs() < 0.001 => b,
                        slot => match renderer.create_surface(SurfaceDesc { width: sw, height: sh, scale: dpi }) {
                            Ok(new_fb) => slot.insert(new_fb),
                            Err(_) => return ControlFlow::Continue,
                        },
                    };
                    if let Err(err) = renderer.submit(surface, &cmds) {
                        eprintln!("render error: {err}");
                        return ControlFlow::Exit;
                    }
                    wh.present_rgba(surface.width, surface.height, &surface.pixels);
                    ("cmds", cmds.len())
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
                Key::Left => ("key", tree.dispatch_key(KeyAction::Left)),
                Key::Right => ("key", tree.dispatch_key(KeyAction::Right)),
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
        WindowEvent::PointerButton { .. } => ControlFlow::Continue,
        WindowEvent::CloseRequested => ControlFlow::Exit,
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
            wh.request_redraw();
        }
    }
}

fn run_render_js(args: &CliArgs) -> Result<(), String> {
    let total_start = Instant::now();
    let (mut engine, mut tree) = load_js_app(&args.path)?;
    let (lw, lh) = (args.width.unwrap_or(720.0), args.height.unwrap_or(320.0));

    tree.layout(lw, lh);
    let mut dispatched = 0usize;
    for &(cx, cy) in &args.clicks {
        if let Some((_node, handler)) = tree.dispatch_click(cx, cy) {
            engine.dispatch_handler(handler, &mut tree).map_err(|e| e.to_string())?;
            tree.layout(lw, lh);
            dispatched += 1;
        }
    }
    let mut scrolled = 0usize;
    for &(wx, wy, dy) in &args.wheels {
        if tree.dispatch_wheel(wx, wy, dy) {
            tree.layout(lw, lh);
            scrolled += 1;
        }
    }

    let cmds = tree.build_display_list(CLEAR_COLOR);
    let (backend_label, fb) = render_cmds_to_fb(args.backend, &cmds, lw, lh, args.scale)?;
    let out_path = args.out.clone().unwrap_or_else(|| "out.png".into());
    let png_len = write_png(&out_path, &fb)?;

    if args.stats {
        println!("backend: {backend_label} ({}x{} @ {}x)", fb.width, fb.height, args.scale);
        println!(
            "nodes: {}, draw commands: {}, clicks: {dispatched}/{}, wheels: {scrolled}/{}",
            tree.node_count(), cmds.len(), args.clicks.len(), args.wheels.len()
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
        let t0 = Instant::now();
        tree.layout(lw, lh);
        let t1 = Instant::now();
        let cmds = tree.build_display_list(CLEAR_COLOR);
        let (len, first) = match target {
            BenchTarget::Software { ref mut renderer, ref mut fb } => {
                renderer.submit(fb, &cmds).map_err(|e| e.to_string())?;
                (fb.pixels.len(), fb.pixels[0])
            }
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

fn to_layout_node(node: &Node) -> LayoutNode {
    let mut style = Style::default();
    for (k, v) in &node.style {
        let _ = style.set(k, v);
    }
    let (kind, children) = match node.kind {
        NodeKind::Text => (LayoutKind::Text, Vec::new()),
        NodeKind::View => (LayoutKind::View, node.children.iter().map(to_layout_node).collect()),
    };
    LayoutNode { id: node.id.clone(), kind, style, text: node.text.clone(), scroll_y: 0.0, children }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_ir_node_to_layout_node() {
        let src = r#"{
            "version": 1,
            "root": { "id": "root", "type": "view", "style": {"gap": "8px"},
                "children": [ { "id": "t", "type": "text", "text": "Hi", "style": {"font-size": "16px"} } ] }
        }"#;
        let doc = apus_ir::document_from_json(src).unwrap();
        let node = to_layout_node(&doc.root);
        assert_eq!(node.kind, LayoutKind::View);
        assert_eq!(node.style.gap, 8.0);
        assert_eq!(node.children.len(), 1);
        assert_eq!(node.children[0].kind, LayoutKind::Text);
        assert_eq!(node.children[0].style.font_size, Some(16.0));
    }
}
