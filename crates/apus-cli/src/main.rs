use std::process::ExitCode;
use std::time::{Duration, Instant};

use apus_gpu::vulkan::VulkanContext;
use apus_gpu::{DrawCmd, PhysicalSize, Rect as GpuRect, Renderer, SurfaceDesc, TextAlign as GpuTextAlign};
use apus_ir::{Document, Node, NodeKind};
use apus_js::JsEngine;
use apus_layout::{LayoutKind, LayoutNode, LayoutResult, LayoutTree};
use apus_platform::{ButtonState, ControlFlow, PointerButton, Window, WindowConfig, WindowEvent};
use apus_render::{
    build_display_list_from_views, encode_png, lower_display_list, Framebuffer, LayoutView,
    NodeKindView, SoftwareRenderer,
};
use apus_runtime::UiTree;
use apus_style::{Color as StyleColor, Style};

const USAGE: &str = "\
apus — Apus CLI

USAGE:
    apus render-headless <ir.json> [--backend software|vulkan] [--width <px>] [--height <px>] [--scale <f>] [--out <out.png>] [--stats]
    apus preview <ir.json> [--width <px>] [--height <px>] [--stats]
    apus run-js <app.js> [--width <px>] [--height <px>] [--stats]
    apus render-js <app.js> [--backend software|vulkan] [--width <px>] [--height <px>] [--scale <f>] [--click <x,y>]... [--wheel <x,y,dy>]... [--out <out.png>] [--stats]
    apus bench <app.js> [--width <px>] [--height <px>] [--frames <n>]

OPTIONS:
    --backend <name> Rendering backend: software (default) or vulkan
    --width <px>     Viewport width in logical px (default: IR width, else 400 / 720 for JS)
    --height <px>    Viewport height in logical px (default: IR height, else 300 / 320 for JS)
    --scale <f>      DPI scale factor for offscreen render (default: 1.0)
    --click <x,y>    Simulate a primary pointer click at logical (x, y) before capture (repeatable)
    --out <path>     Output PNG path (default: apus/target/hello-chat.png or ./out.png)
    --stats          Print timings, device info, and process memory usage
    -h, --help       Show this help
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Backend {
    Software,
    Vulkan,
}

enum Command {
    RenderHeadless {
        ir_path: String,
        backend: Backend,
        width: Option<f32>,
        height: Option<f32>,
        scale: f32,
        out: Option<String>,
        stats: bool,
    },
    Preview {
        ir_path: String,
        width: Option<f32>,
        height: Option<f32>,
        stats: bool,
    },
    RunJs {
        js_path: String,
        width: Option<f32>,
        height: Option<f32>,
        stats: bool,
    },
    RenderJs(RenderJsOpts),
    Bench {
        js_path: String,
        width: Option<f32>,
        height: Option<f32>,
        frames: usize,
    },
}

struct RenderJsOpts {
    js_path: String,
    backend: Backend,
    width: Option<f32>,
    height: Option<f32>,
    scale: f32,
    clicks: Vec<(f32, f32)>,
    wheels: Vec<(f32, f32, f32)>,
    out: Option<String>,
    stats: bool,
}

fn parse_args() -> Result<Command, String> {
    let mut it = std::env::args().skip(1);
    let Some(cmd) = it.next() else {
        return Err(format!("missing subcommand\n\n{USAGE}"));
    };
    if cmd == "-h" || cmd == "--help" || cmd == "help" {
        print!("{USAGE}");
        std::process::exit(0);
    }

    let mut path = String::new();
    let mut backend = Backend::Software;
    let mut width = None;
    let mut height = None;
    let mut scale = 1.0f32;
    let mut clicks = Vec::new();
    let mut wheels = Vec::new();
    let mut frames = 60usize;
    let mut out = None;
    let mut stats = false;

    while let Some(a) = it.next() {
        match a.as_str() {
            "--backend" => {
                let val = it.next().ok_or("--backend needs a value")?;
                backend = match val.as_str() {
                    "software" => Backend::Software,
                    "vulkan" => Backend::Vulkan,
                    other => {
                        return Err(format!(
                            "unknown backend `{other}` (expected software|vulkan)"
                        ))
                    }
                };
            }
            "--width" => width = Some(parse_num(&it.next().ok_or("--width needs a value")?)?),
            "--height" => height = Some(parse_num(&it.next().ok_or("--height needs a value")?)?),
            "--scale" => scale = parse_num(&it.next().ok_or("--scale needs a value")?)?,
            "--click" => {
                let raw = it.next().ok_or("--click needs x,y")?;
                let (xs, ys) = raw
                    .split_once(',')
                    .ok_or_else(|| format!("invalid --click `{raw}` (expected x,y)"))?;
                let x = xs
                    .trim()
                    .parse::<f32>()
                    .map_err(|_| format!("invalid click x `{xs}`"))?;
                let y = ys
                    .trim()
                    .parse::<f32>()
                    .map_err(|_| format!("invalid click y `{ys}`"))?;
                clicks.push((x, y));
            }
            "--wheel" => {
                let raw = it.next().ok_or("--wheel needs x,y,dy")?;
                let parts: Vec<&str> = raw.split(',').collect();
                if parts.len() != 3 {
                    return Err(format!("invalid --wheel `{raw}` (expected x,y,dy)"));
                }
                let x = parts[0]
                    .trim()
                    .parse::<f32>()
                    .map_err(|_| format!("invalid wheel x `{}`", parts[0]))?;
                let y = parts[1]
                    .trim()
                    .parse::<f32>()
                    .map_err(|_| format!("invalid wheel y `{}`", parts[1]))?;
                let dy = parts[2]
                    .trim()
                    .parse::<f32>()
                    .map_err(|_| format!("invalid wheel dy `{}`", parts[2]))?;
                wheels.push((x, y, dy));
            }
            "--frames" => {
                let raw = it.next().ok_or("--frames needs a value")?;
                frames = raw
                    .parse::<usize>()
                    .ok()
                    .filter(|&n| n > 0)
                    .ok_or_else(|| format!("invalid frame count `{raw}`"))?;
            }
            "--out" => out = Some(it.next().ok_or("--out needs a value")?),
            "--stats" => stats = true,
            "-h" | "--help" => {
                print!("{USAGE}");
                std::process::exit(0);
            }
            other if other.starts_with("--") => return Err(format!("unknown option `{other}`")),
            other if path.is_empty() => path = other.to_string(),
            other => return Err(format!("unexpected argument `{other}`")),
        }
    }
    if path.is_empty() {
        return Err("missing input file argument".into());
    }

    match cmd.as_str() {
        "render-headless" => Ok(Command::RenderHeadless {
            ir_path: path,
            backend,
            width,
            height,
            scale,
            out,
            stats,
        }),
        "preview" => Ok(Command::Preview {
            ir_path: path,
            width,
            height,
            stats,
        }),
        "run-js" => Ok(Command::RunJs {
            js_path: path,
            width,
            height,
            stats,
        }),
        "render-js" => Ok(Command::RenderJs(RenderJsOpts {
            js_path: path,
            backend,
            width,
            height,
            scale,
            clicks,
            wheels,
            out,
            stats,
        })),
        "bench" => Ok(Command::Bench {
            js_path: path,
            width,
            height,
            frames,
        }),
        _ => Err(format!("unknown subcommand `{cmd}`\n\n{USAGE}")),
    }
}

fn parse_num(s: &str) -> Result<f32, String> {
    s.parse::<f32>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.0)
        .ok_or_else(|| format!("invalid positive number `{s}`"))
}

fn run() -> Result<(), String> {
    match parse_args()? {
        Command::RenderHeadless {
            ir_path,
            backend,
            width,
            height,
            scale,
            out,
            stats,
        } => run_render_headless(&ir_path, backend, width, height, scale, out, stats),
        Command::Preview {
            ir_path,
            width,
            height,
            stats,
        } => run_preview(&ir_path, width, height, stats),
        Command::RunJs {
            js_path,
            width,
            height,
            stats,
        } => run_js_window(&js_path, width, height, stats),
        Command::RenderJs(opts) => run_render_js(opts),
        Command::Bench {
            js_path,
            width,
            height,
            frames,
        } => run_bench(&js_path, width, height, frames),
    }
}

fn load_document(ir_path: &str) -> Result<Document, String> {
    let src =
        std::fs::read_to_string(ir_path).map_err(|e| format!("cannot read `{ir_path}`: {e}"))?;
    apus_ir::document_from_json(&src).map_err(|e| e.to_string())
}

fn layout_and_display_list(doc: &Document, width: f32, height: f32) -> (LayoutResult, Vec<DrawCmd>) {
    let tree = LayoutTree {
        root: to_layout_node(&doc.root),
    };
    let layout = apus_layout::layout(&tree, width, height);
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
            clip: n.clip.map(|c| GpuRect {
                x: c.x,
                y: c.y,
                w: c.w,
                h: c.h,
            }),
            text: n.text.clone(),
        })
        .collect();
    let cmds = build_display_list_from_views(&views, CLEAR_COLOR);
    (layout, cmds)
}

fn run_render_headless(
    ir_path: &str,
    backend: Backend,
    width: Option<f32>,
    height: Option<f32>,
    scale: f32,
    out: Option<String>,
    stats: bool,
) -> Result<(), String> {
    let total_start = Instant::now();

    let t = Instant::now();
    let doc = load_document(ir_path)?;
    let parse_time = t.elapsed();

    let logical_w = width.or(doc.width).unwrap_or(400.0);
    let logical_h = height.or(doc.height).unwrap_or(300.0);
    let phys_w = (logical_w * scale).round().max(1.0) as u32;
    let phys_h = (logical_h * scale).round().max(1.0) as u32;

    let t = Instant::now();
    let (layout, cmds) = layout_and_display_list(&doc, logical_w, logical_h);
    let layout_time = t.elapsed();

    let t = Instant::now();
    let (backend_label, fb) =
        render_cmds_to_fb(backend, &cmds, logical_w, logical_h, phys_w, phys_h, scale)?;
    let png = encode_png(&fb);
    let render_time = t.elapsed();

    let out_path = out.unwrap_or_else(|| {
        if std::path::Path::new("apus").is_dir() {
            "apus/target/hello-chat.png".to_string()
        } else {
            "out.png".to_string()
        }
    });
    if let Some(parent) = std::path::Path::new(&out_path).parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("cannot create `{}`: {e}", parent.display()))?;
        }
    }
    std::fs::write(&out_path, &png).map_err(|e| format!("cannot write `{out_path}`: {e}"))?;
    let total = total_start.elapsed();

    if stats {
        println!("backend: {backend_label} ({phys_w}x{phys_h} @ {scale}x)");
        println!(
            "nodes: {} (layout boxes), draw commands: {}",
            layout.flat.len(),
            cmds.len()
        );
        println!("parse:   {}", fmt_ms(parse_time));
        println!("layout:  {}", fmt_ms(layout_time));
        println!("render:  {}", fmt_ms(render_time));
        println!("total:   {}", fmt_ms(total));
        if let Some(mem) = process_memory() {
            println!(
                "memory:  working set {} KiB, peak working set {} KiB",
                mem.working_set / 1024,
                mem.peak_working_set / 1024
            );
        }
    }
    println!("wrote {out_path} ({} bytes, {phys_w}x{phys_h})", png.len());
    Ok(())
}

fn run_preview(
    ir_path: &str,
    width: Option<f32>,
    height: Option<f32>,
    stats: bool,
) -> Result<(), String> {
    let doc = load_document(ir_path)?;
    let init_w = width.or(doc.width).unwrap_or(400.0).round() as u32;
    let init_h = height.or(doc.height).unwrap_or(300.0).round() as u32;

    let window = Window::create(WindowConfig::new(format!("Apus — {ir_path}"), init_w, init_h))
        .map_err(|e| e.to_string())?;
    let mut vk = VulkanContext::new(true).map_err(|e| e.to_string())?;
    if stats {
        let info = vk.device_info();
        println!(
            "vulkan device: {} ({}.{}.{})",
            info.name, info.api_version.0, info.api_version.1, info.api_version.2
        );
    }
    let mut target = vk
        .create_window_target(window.raw_handle(), window.physical_size())
        .map_err(|e| e.to_string())?;

    let mut frame_count = 0u64;
    window.run(|wh, event| match event {
        WindowEvent::Resized { physical, .. }
        | WindowEvent::ScaleFactorChanged { physical, .. } => {
            target.resize(physical);
            ControlFlow::Continue
        }
        WindowEvent::RedrawRequested => {
            let scale = wh.scale_factor();
            let phys = wh.physical_size();
            let lw = scale.logical_width(phys);
            let lh = scale.logical_height(phys);
            let (_layout, cmds) = layout_and_display_list(&doc, lw, lh);
            let scene = lower_display_list(&cmds);
            if let Err(err) = vk.render_window(&mut target, &scene.as_frame(lw, lh)) {
                eprintln!("render error: {err}");
                return ControlFlow::Exit;
            }
            frame_count += 1;
            if stats {
                println!(
                    "frame {frame_count}: {}x{} @ {}x ({} quads)",
                    phys.width,
                    phys.height,
                    scale.as_f32(),
                    scene.quads.len()
                );
            }
            ControlFlow::Continue
        }
        WindowEvent::PointerButton {
            button,
            state,
            x,
            y,
        } => {
            if stats {
                println!("pointer {button:?} {state:?} at ({x:.1}, {y:.1})");
            }
            ControlFlow::Continue
        }
        WindowEvent::PointerMoved { .. } | WindowEvent::PointerWheel { .. } => {
            ControlFlow::Continue
        }
        WindowEvent::CloseRequested => ControlFlow::Exit,
    });
    if stats {
        println!("exited after {frame_count} rendered frames");
    }
    Ok(())
}

fn render_cmds_to_fb(
    backend: Backend,
    cmds: &[DrawCmd],
    logical_w: f32,
    logical_h: f32,
    phys_w: u32,
    phys_h: u32,
    scale: f32,
) -> Result<(String, Framebuffer), String> {
    match backend {
        Backend::Software => {
            let mut renderer = SoftwareRenderer;
            let mut surface = renderer
                .create_surface(SurfaceDesc {
                    width: phys_w,
                    height: phys_h,
                    scale,
                })
                .map_err(|e| e.to_string())?;
            renderer
                .submit(&mut surface, cmds)
                .map_err(|e| e.to_string())?;
            Ok((renderer.name().to_string(), surface))
        }
        Backend::Vulkan => {
            let mut vk = VulkanContext::new(false).map_err(|e| e.to_string())?;
            let info = vk.device_info().clone();
            let target = vk
                .create_offscreen(PhysicalSize {
                    width: phys_w,
                    height: phys_h,
                })
                .map_err(|e| e.to_string())?;
            let scene = lower_display_list(cmds);
            let pixels = vk
                .render_offscreen(&target, &scene.as_frame(logical_w, logical_h))
                .map_err(|e| e.to_string())?;
            let label = format!(
                "vulkan ({}, {}.{}.{})",
                info.name, info.api_version.0, info.api_version.1, info.api_version.2
            );
            Ok((
                label,
                Framebuffer {
                    width: phys_w,
                    height: phys_h,
                    pixels,
                },
            ))
        }
    }
}

fn run_js_window(
    js_path: &str,
    width: Option<f32>,
    height: Option<f32>,
    stats: bool,
) -> Result<(), String> {
    let source =
        std::fs::read_to_string(js_path).map_err(|e| format!("cannot read `{js_path}`: {e}"))?;
    let mut engine = JsEngine::new().map_err(|e| e.to_string())?;
    let mut tree = UiTree::new();
    engine
        .eval_module(js_path, &source, &mut tree)
        .map_err(|e| e.to_string())?;

    let init_w = width.unwrap_or(720.0).round() as u32;
    let init_h = height.unwrap_or(320.0).round() as u32;
    let window = Window::create(WindowConfig::new(format!("Apus — {js_path}"), init_w, init_h))
        .map_err(|e| e.to_string())?;
    let mut vk = VulkanContext::new(true).map_err(|e| e.to_string())?;
    if stats {
        let info = vk.device_info();
        println!(
            "vulkan device: {} ({}.{}.{})",
            info.name, info.api_version.0, info.api_version.1, info.api_version.2
        );
    }
    let mut target = vk
        .create_window_target(window.raw_handle(), window.physical_size())
        .map_err(|e| e.to_string())?;

    let mut frame_count = 0u64;
    window.run(|wh, event| match event {
        WindowEvent::Resized { physical, .. }
        | WindowEvent::ScaleFactorChanged { physical, .. } => {
            target.resize(physical);
            ControlFlow::Continue
        }
        WindowEvent::RedrawRequested => {
            let scale = wh.scale_factor();
            let phys = wh.physical_size();
            let lw = scale.logical_width(phys);
            let lh = scale.logical_height(phys);
            tree.layout(lw, lh);
            let cmds = tree.build_display_list(CLEAR_COLOR);
            let scene = lower_display_list(&cmds);
            if let Err(err) = vk.render_window(&mut target, &scene.as_frame(lw, lh)) {
                eprintln!("render error: {err}");
                return ControlFlow::Exit;
            }
            frame_count += 1;
            if stats {
                println!(
                    "frame {frame_count}: {}x{} @ {}x ({} nodes, {} quads)",
                    phys.width,
                    phys.height,
                    scale.as_f32(),
                    tree.node_count(),
                    scene.quads.len()
                );
            }
            ControlFlow::Continue
        }
        WindowEvent::PointerButton {
            button: PointerButton::Primary,
            state: ButtonState::Pressed,
            x,
            y,
        } => {
            if let Some((node_id, handler_id)) = tree.dispatch_click(x, y) {
                match engine.dispatch_handler(handler_id, &mut tree) {
                    Ok(changed) => {
                        if stats {
                            println!(
                                "click ({x:.1}, {y:.1}) -> node {}, handler {}, dirty={changed}",
                                node_id.0, handler_id.0
                            );
                        }
                        if changed {
                            wh.request_redraw();
                        }
                    }
                    Err(err) => eprintln!("js handler error: {err}"),
                }
            }
            ControlFlow::Continue
        }
        WindowEvent::PointerWheel { x, y, delta_y } => {
            if tree.dispatch_wheel(x, y, delta_y) {
                wh.request_redraw();
            }
            ControlFlow::Continue
        }
        WindowEvent::PointerButton { .. } | WindowEvent::PointerMoved { .. } => {
            ControlFlow::Continue
        }
        WindowEvent::CloseRequested => ControlFlow::Exit,
    });
    if stats {
        println!("exited after {frame_count} rendered frames");
    }
    Ok(())
}

fn run_render_js(opts: RenderJsOpts) -> Result<(), String> {
    let total_start = Instant::now();
    let source = std::fs::read_to_string(&opts.js_path)
        .map_err(|e| format!("cannot read `{}`: {e}", opts.js_path))?;
    let mut engine = JsEngine::new().map_err(|e| e.to_string())?;
    let mut tree = UiTree::new();
    engine
        .eval_module(&opts.js_path, &source, &mut tree)
        .map_err(|e| e.to_string())?;

    let logical_w = opts.width.unwrap_or(720.0);
    let logical_h = opts.height.unwrap_or(320.0);
    let phys_w = (logical_w * opts.scale).round().max(1.0) as u32;
    let phys_h = (logical_h * opts.scale).round().max(1.0) as u32;

    tree.layout(logical_w, logical_h);
    let mut dispatched = 0usize;
    for &(cx, cy) in &opts.clicks {
        if let Some((_node, handler)) = tree.dispatch_click(cx, cy) {
            engine
                .dispatch_handler(handler, &mut tree)
                .map_err(|e| e.to_string())?;
            tree.layout(logical_w, logical_h);
            dispatched += 1;
        }
    }
    let mut scrolled = 0usize;
    for &(wx, wy, dy) in &opts.wheels {
        if tree.dispatch_wheel(wx, wy, dy) {
            tree.layout(logical_w, logical_h);
            scrolled += 1;
        }
    }

    let cmds = tree.build_display_list(CLEAR_COLOR);
    let (backend_label, fb) = render_cmds_to_fb(
        opts.backend,
        &cmds,
        logical_w,
        logical_h,
        phys_w,
        phys_h,
        opts.scale,
    )?;
    let png = encode_png(&fb);

    let out_path = opts.out.unwrap_or_else(|| "out.png".to_string());
    if let Some(parent) = std::path::Path::new(&out_path).parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("cannot create `{}`: {e}", parent.display()))?;
        }
    }
    std::fs::write(&out_path, &png).map_err(|e| format!("cannot write `{out_path}`: {e}"))?;
    let total = total_start.elapsed();

    if opts.stats {
        println!("backend: {backend_label} ({phys_w}x{phys_h} @ {}x)", opts.scale);
        println!(
            "nodes: {}, draw commands: {}, clicks: {dispatched}/{}, wheels: {scrolled}/{}",
            tree.node_count(),
            cmds.len(),
            opts.clicks.len(),
            opts.wheels.len()
        );
        println!("total:   {}", fmt_ms(total));
    }
    println!("wrote {out_path} ({} bytes, {phys_w}x{phys_h})", png.len());
    Ok(())
}

fn run_bench(
    js_path: &str,
    width: Option<f32>,
    height: Option<f32>,
    frames: usize,
) -> Result<(), String> {
    let mem_baseline = process_memory();
    let source =
        std::fs::read_to_string(js_path).map_err(|e| format!("cannot read `{js_path}`: {e}"))?;

    let t_js = Instant::now();
    let mut engine = JsEngine::new().map_err(|e| e.to_string())?;
    let mut tree = UiTree::new();
    engine
        .eval_module(js_path, &source, &mut tree)
        .map_err(|e| e.to_string())?;
    let js_init_ms = t_js.elapsed();
    let mem_after_js = process_memory();

    let logical_w = width.unwrap_or(760.0);
    let logical_h = height.unwrap_or(480.0);
    let phys = PhysicalSize {
        width: logical_w.round() as u32,
        height: logical_h.round() as u32,
    };

    let t_vk = Instant::now();
    let mut vk = VulkanContext::new(false).map_err(|e| e.to_string())?;
    let info = vk.device_info().clone();
    let target = vk.create_offscreen(phys).map_err(|e| e.to_string())?;
    let vk_init_ms = t_vk.elapsed();
    let mem_after_vk = process_memory();

    let mut layout_us = Vec::with_capacity(frames);
    let mut lower_us = Vec::with_capacity(frames);
    let mut gpu_us = Vec::with_capacity(frames);
    let mut total_us = Vec::with_capacity(frames);
    let mut last_hash = 0u64;
    let mut last_quads = 0usize;

    for i in 0..frames {
        let t0 = Instant::now();
        tree.layout(logical_w, logical_h);
        let t1 = Instant::now();
        let cmds = tree.build_display_list(CLEAR_COLOR);
        let scene = lower_display_list(&cmds);
        let t2 = Instant::now();
        let pixels = vk
            .render_offscreen(&target, &scene.as_frame(logical_w, logical_h))
            .map_err(|e| e.to_string())?;
        let t3 = Instant::now();

        last_quads = scene.quads.len();
        last_hash ^= std::hint::black_box(pixels.len() as u64 ^ pixels[0] as u64 ^ i as u64);
        layout_us.push(t1.duration_since(t0).as_micros() as f64);
        lower_us.push(t2.duration_since(t1).as_micros() as f64);
        gpu_us.push(t3.duration_since(t2).as_micros() as f64);
        total_us.push(t3.duration_since(t0).as_micros() as f64);
    }

    let mem_final = process_memory();
    let stats_line = |label: &str, samples: &mut Vec<f64>| {
        samples.sort_by(|a, b| a.total_cmp(b));
        let min = samples[0] / 1000.0;
        let med = samples[samples.len() / 2] / 1000.0;
        let max = samples[samples.len() - 1] / 1000.0;
        println!("{label:<14} median {med:.3} ms  (range {min:.3} .. {max:.3} ms, n={})", samples.len());
    };

    println!("device:        {} ({}.{}.{})", info.name, info.api_version.0, info.api_version.1, info.api_version.2);
    println!("scene:         {}x{}, {} nodes, {} quads (checksum {})", phys.width, phys.height, tree.node_count(), last_quads, last_hash);
    println!("js+mount init: {}", fmt_ms(js_init_ms));
    println!("vulkan init:   {}", fmt_ms(vk_init_ms));
    stats_line("layout:", &mut layout_us);
    stats_line("lower+dl:", &mut lower_us);
    stats_line("gpu+readback:", &mut gpu_us);
    stats_line("frame total:", &mut total_us);
    if let (Some(b), Some(j), Some(v), Some(f)) = (mem_baseline, mem_after_js, mem_after_vk, mem_final) {
        println!(
            "memory (KiB):  baseline={} -> +quickjs={} (+{}) -> +vulkan={} (+{}) -> after_frames={} (peak={})",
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
        NodeKind::View => (
            LayoutKind::View,
            node.children.iter().map(to_layout_node).collect(),
        ),
    };
    LayoutNode {
        id: node.id.clone(),
        kind,
        style,
        text: node.text.clone(),
        scroll_y: 0.0,
        children,
    }
}

#[derive(Clone, Copy, Debug)]
struct MemInfo {
    working_set: usize,
    peak_working_set: usize,
}

#[cfg(windows)]
fn process_memory() -> Option<MemInfo> {
    #[repr(C)]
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
        fn K32GetProcessMemoryInfo(
            process: *mut core::ffi::c_void,
            counters: *mut ProcessMemoryCounters,
            cb: u32,
        ) -> i32;
    }
    let mut c = ProcessMemoryCounters {
        cb: std::mem::size_of::<ProcessMemoryCounters>() as u32,
        page_fault_count: 0,
        peak_working_set_size: 0,
        working_set_size: 0,
        quota_peak_paged_pool_usage: 0,
        quota_paged_pool_usage: 0,
        quota_peak_non_paged_pool_usage: 0,
        quota_non_paged_pool_usage: 0,
        pagefile_usage: 0,
        peak_pagefile_usage: 0,
    };
    // SAFETY: `GetCurrentProcess` returns a pseudo-handle; `c` is a valid
    // PROCESS_MEMORY_COUNTERS with `cb` set to its size.
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    if ok == 0 {
        None
    } else {
        Some(MemInfo {
            working_set: c.working_set_size,
            peak_working_set: c.peak_working_set_size,
        })
    }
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
