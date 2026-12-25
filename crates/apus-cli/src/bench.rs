use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

use apus_gpu::effects::{cpu_box_shadow, cpu_gaussian_blur, cpu_scale_bilinear};
use apus_gpu::{DrawCmd, PhysicalSize, Rect, Renderer, ShadowParams, SurfaceDesc};
use apus_js::JsEngine;
use apus_render::{encode_png, Framebuffer, SoftwareRenderer};
use apus_runtime::{InputDispatch, NodeId, NodeSnapshot, UiTree};

use crate::dump::{commands_dump_json, layout_dump_json, node_kind_name, tree_dump_json, LayoutDumpNode};
use crate::window::{dispatch_handler_arg, dispatch_key_down, dispatch_press, drain_observer_events};
use crate::{load_js_app, Backend, CliArgs, ScriptAction, CLEAR_COLOR};

fn ensure_parent(out_path: &str) -> Result<(), String> {
    if let Some(parent) = Path::new(out_path).parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| format!("cannot create `{}`: {e}", parent.display()))?;
    }
    Ok(())
}

fn write_png(out_path: &str, fb: &Framebuffer) -> Result<usize, String> {
    let png = encode_png(fb);
    ensure_parent(out_path)?;
    std::fs::write(out_path, &png).map_err(|e| format!("cannot write `{out_path}`: {e}"))?;
    Ok(png.len())
}

fn write_text_file(out_path: &str, content: &str) -> Result<(), String> {
    ensure_parent(out_path)?;
    std::fs::write(out_path, content).map_err(|e| format!("cannot write `{out_path}`: {e}"))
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
    let mut r = match backend {
        Backend::Software => SoftwareRenderer::new(),
        Backend::Gpu => SoftwareRenderer::with_gpu(),
    };
    let mut fb = r.create_surface(SurfaceDesc { width: phys_w, height: phys_h, scale }).map_err(|e| e.to_string())?;
    r.submit(&mut fb, cmds).map_err(|e| e.to_string())?;
    let label = match r.gpu_info() {
        Some(info) => format!("{} [{}]", r.name(), info.backend),
        None => r.name().to_string(),
    };
    Ok((label, fb))
}

pub(crate) fn run_render_js(args: &CliArgs) -> Result<(), String> {
    let total_start = Instant::now();
    let (mut engine, mut tree) = load_js_app(&args.path)?;
    let (lw, lh) = (args.width.unwrap_or(720.0), args.height.unwrap_or(320.0));

    let sync_layout = |engine: &mut JsEngine, tree: &mut UiTree| -> Result<(), String> {
        tree.layout(lw, lh);
        engine.sync_layout_metrics(tree);
        if drain_observer_events(engine, tree)? {
            tree.layout(lw, lh);
            engine.sync_layout_metrics(tree);
        }
        Ok(())
    };
    sync_layout(&mut engine, &mut tree)?;
    let mut actions_run = 0usize;
    for action in &args.actions {
        match action {
            ScriptAction::Click(cx, cy) => {
                let focus_before = tree.focused();
                dispatch_press(&mut engine, &mut tree, *cx, *cy)?;
                if tree.focused() != focus_before || tree.is_dirty() {
                    sync_layout(&mut engine, &mut tree)?;
                }
                actions_run += 1;
            }
            ScriptAction::Drag(x1, y1, x2, y2) => {
                dispatch_press(&mut engine, &mut tree, *x1, *y1)?;
                tree.dispatch_pointer_move(*x2, *y2);
                tree.dispatch_pointer_up();
                sync_layout(&mut engine, &mut tree)?;
                actions_run += 1;
            }
            ScriptAction::Wheel(wx, wy, dy) => {
                let scrolled = tree.dispatch_wheel(*wx, *wy, *dy);
                let obs = drain_observer_events(&mut engine, &mut tree)?;
                if scrolled || obs {
                    sync_layout(&mut engine, &mut tree)?;
                }
                actions_run += 1;
            }
            ScriptAction::Type(text) => {
                if let InputDispatch::Callback { handler, value, .. } = tree.dispatch_text(text) {
                    dispatch_handler_arg(&mut engine, &mut tree, handler, &value)?;
                }
                sync_layout(&mut engine, &mut tree)?;
                actions_run += 1;
            }
            ScriptAction::Key(key) => {
                let (_, prevented) = dispatch_key_down(&mut engine, &mut tree, key.label())?;
                if !prevented {
                    if let InputDispatch::Callback { handler, value, .. } = tree.dispatch_key(*key) {
                        dispatch_handler_arg(&mut engine, &mut tree, handler, &value)?;
                    }
                }
                let _ = drain_observer_events(&mut engine, &mut tree)?;
                sync_layout(&mut engine, &mut tree)?;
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

    let needs_dumps = args.dump_tree.is_some() || args.dump_layout.is_some();
    let layout_snapshot = if needs_dumps { tree.layout(lw, lh).cloned() } else { None };
    let snapshots = if needs_dumps { tree.snapshot_tree() } else { Vec::new() };

    let cmds = tree.build_display_list(CLEAR_COLOR);
    let (backend_label, fb) = render_cmds_to_fb(args.backend, &cmds, lw, lh, args.scale)?;
    let out_path = args.out.clone().unwrap_or_else(|| "out.png".into());
    let png_len = write_png(&out_path, &fb)?;

    if let Some(path) = &args.dump_layout {
        let mut dump_nodes: Vec<LayoutDumpNode> = Vec::new();
        if let Some(layout) = &layout_snapshot {
            let by_id: BTreeMap<u32, &NodeSnapshot> =
                snapshots.iter().map(|snapshot| (snapshot.id.0, snapshot)).collect();
            let mut stack = vec![&layout.root];
            while let Some(node) = stack.pop() {
                for child in node.children.iter().rev() {
                    stack.push(child);
                }
                let snapshot = by_id.get(&node.id).copied();
                let kind = snapshot.map_or("view", |s| node_kind_name(s.kind));
                let text = snapshot
                    .and_then(|s| s.text.clone())
                    .or_else(|| node.text.as_deref().map(str::to_string))
                    .filter(|_| kind == "text" || kind == "input");
                let scroll_y = snapshot.map_or_else(|| tree.scroll_y(NodeId(node.id)), |s| s.scroll_y);
                dump_nodes.push(LayoutDumpNode {
                    id: node.id,
                    kind,
                    rect: [node.rect.x, node.rect.y, node.rect.w, node.rect.h],
                    clip: node.clip.map(|c| [c.x, c.y, c.w, c.h]),
                    scroll_y,
                    text,
                });
            }
        }
        write_text_file(path, &layout_dump_json(&dump_nodes))?;
    }
    if let Some(path) = &args.dump_tree {
        write_text_file(path, &tree_dump_json(&snapshots))?;
    }
    if let Some(path) = &args.dump_commands {
        write_text_file(path, &commands_dump_json(&cmds))?;
    }

    if args.stats {
        println!("backend: {backend_label} ({}x{} @ {}x)", fb.width, fb.height, args.scale);
        println!("nodes: {}, draw commands: {}, actions: {actions_run}", tree.node_count(), cmds.len());
        println!("total:   {}", fmt_ms(total_start.elapsed()));
    }
    println!("wrote {out_path} ({png_len} bytes, {}x{})", fb.width, fb.height);
    Ok(())
}

pub(crate) fn run_bench(args: &CliArgs) -> Result<(), String> {
    let mem_baseline = process_memory();
    let t_js = Instant::now();
    let (_engine, mut tree) = load_js_app(&args.path)?;
    let js_init_ms = t_js.elapsed();
    let mem_after_js = process_memory();

    let (lw, lh) = (args.width.unwrap_or(760.0), args.height.unwrap_or(480.0));
    let phys = PhysicalSize { width: lw.round() as u32, height: lh.round() as u32 };

    let t_init = Instant::now();
    let mut renderer = match args.backend {
        Backend::Software => SoftwareRenderer::new(),
        Backend::Gpu => SoftwareRenderer::with_gpu(),
    };
    let mut fb = renderer
        .create_surface(SurfaceDesc { width: phys.width, height: phys.height, scale: 1.0 })
        .map_err(|e| e.to_string())?;
    let backend_label = match renderer.gpu_info() {
        Some(info) => format!("{} [{}]", renderer.name(), info.backend),
        None => renderer.name().to_string(),
    };
    let init_ms = t_init.elapsed();
    let mem_after_backend = process_memory();

    let mut layout_us = Vec::with_capacity(args.frames);
    let mut dl_us = Vec::with_capacity(args.frames);
    let mut raster_us = Vec::with_capacity(args.frames);
    let mut render_us = Vec::with_capacity(args.frames);
    let mut total_us = Vec::with_capacity(args.frames);
    let mut last_hash = 0u64;

    for i in 0..args.frames {
        tree.invalidate_layout();
        let t0 = Instant::now();
        tree.layout(lw, lh);
        let t1 = Instant::now();
        let cmds = tree.build_display_list(CLEAR_COLOR);
        let t2 = Instant::now();
        renderer.submit(&mut fb, &cmds).map_err(|e| e.to_string())?;
        let t3 = Instant::now();
        last_hash ^= std::hint::black_box(fb.pixels.len() as u64 ^ fb.pixels[0] as u64 ^ i as u64);
        layout_us.push(t1.duration_since(t0).as_micros() as f64);
        dl_us.push(t2.duration_since(t1).as_micros() as f64);
        raster_us.push(t3.duration_since(t2).as_micros() as f64);
        render_us.push(t3.duration_since(t1).as_micros() as f64);
        total_us.push(t3.duration_since(t0).as_micros() as f64);
    }

    let mem_final = process_memory();
    let stats_line = |label: &str, samples: &mut Vec<f64>| {
        samples.sort_by(|a, b| a.total_cmp(b));
        let (min, med, max) =
            (samples[0] / 1000.0, samples[samples.len() / 2] / 1000.0, samples[samples.len() - 1] / 1000.0);
        println!("{label:<14} median {med:.3} ms  (range {min:.3} .. {max:.3} ms, n={})", samples.len());
    };

    println!("backend:       {backend_label}");
    println!("scene:         {}x{}, {} nodes (checksum {last_hash})", phys.width, phys.height, tree.node_count());
    println!("js+mount init: {}", fmt_ms(js_init_ms));
    println!("backend init:  {}", fmt_ms(init_ms));
    stats_line("layout:", &mut layout_us);
    stats_line("display_list:", &mut dl_us);
    stats_line("raster:", &mut raster_us);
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

    if args.backend == Backend::Gpu {
        bench_compute_effects(args.frames.clamp(5, 15));
    }
    Ok(())
}

fn bench_compute_effects(iters: usize) {
    let Some(mut gpu) = apus_gpu::try_create_compute_backend() else {
        println!("compute coprocessor: unavailable (CPU fallback active)");
        return;
    };
    let info = gpu.info();
    println!(
        "\n=== Compute Coprocessor Effects ({}, wg={}x{}, n={iters}) ===",
        info.backend, info.workgroup_size.x, info.workgroup_size.y
    );

    let (bw, bh) = (512u32, 512u32);
    let src: Vec<u8> = (0..(bw * bh * 4) as usize).map(|i| ((i * 37) & 255) as u8).collect();
    let (mut cpu_out, mut gpu_out) = (vec![0u8; src.len()], vec![0u8; src.len()]);
    let (mut cpu_t, mut gpu_t) = (Vec::with_capacity(iters), Vec::with_capacity(iters));
    for _ in 0..iters {
        let t0 = Instant::now();
        cpu_gaussian_blur(bw, bh, 16, &src, &mut cpu_out);
        cpu_t.push(t0.elapsed().as_secs_f64() * 1000.0);
        let t1 = Instant::now();
        gpu.gaussian_blur(bw, bh, 16, &src, &mut gpu_out).expect("gpu blur");
        gpu_t.push(t1.elapsed().as_secs_f64() * 1000.0);
    }
    let blur_diff = cpu_out.iter().zip(&gpu_out).map(|(&a, &b)| a.abs_diff(b)).max().unwrap_or(0);
    print_effect_row("blur 512x512 r=16", &mut cpu_t, &mut gpu_t, blur_diff);

    let (sw, sh) = (640u32, 480u32);
    let rect = Rect { x: 64.0, y: 64.0, w: 512.0, h: 352.0 };
    let params = ShadowParams { width: sw, height: sh, rect, radius: 24.0, blur: 32.0, color: [15, 23, 42, 160] };
    let (mut cpu_sh, mut gpu_sh) = (vec![0u8; (sw * sh * 4) as usize], vec![0u8; (sw * sh * 4) as usize]);
    cpu_t.clear();
    gpu_t.clear();
    for _ in 0..iters {
        let t0 = Instant::now();
        cpu_box_shadow(params, &mut cpu_sh);
        cpu_t.push(t0.elapsed().as_secs_f64() * 1000.0);
        let t1 = Instant::now();
        gpu.render_box_shadow(params, &mut gpu_sh).expect("gpu shadow");
        gpu_t.push(t1.elapsed().as_secs_f64() * 1000.0);
    }
    let shadow_diff = cpu_sh.iter().zip(&gpu_sh).map(|(&a, &b)| a.abs_diff(b)).max().unwrap_or(0);
    print_effect_row("shadow 640x480 b=32", &mut cpu_t, &mut gpu_t, shadow_diff);

    let (dw, dh) = (1024u32, 1024u32);
    let (mut cpu_sc, mut gpu_sc) = (vec![0u8; (dw * dh * 4) as usize], vec![0u8; (dw * dh * 4) as usize]);
    cpu_t.clear();
    gpu_t.clear();
    for _ in 0..iters {
        let t0 = Instant::now();
        cpu_scale_bilinear(bw, bh, dw, dh, &src, &mut cpu_sc);
        cpu_t.push(t0.elapsed().as_secs_f64() * 1000.0);
        let t1 = Instant::now();
        gpu.scale_bilinear(bw, bh, dw, dh, &src, &mut gpu_sc).expect("gpu scale");
        gpu_t.push(t1.elapsed().as_secs_f64() * 1000.0);
    }
    let scale_diff = cpu_sc.iter().zip(&gpu_sc).map(|(&a, &b)| a.abs_diff(b)).max().unwrap_or(0);
    print_effect_row("scale 512->1024", &mut cpu_t, &mut gpu_t, scale_diff);
}

fn print_effect_row(name: &str, cpu: &mut [f64], gpu: &mut [f64], max_diff: u8) {
    cpu.sort_by(|a, b| a.total_cmp(b));
    gpu.sort_by(|a, b| a.total_cmp(b));
    let cm = cpu[cpu.len() / 2];
    let gm = gpu[gpu.len() / 2];
    println!(
        "  {name:<20} CPU {cm:.3} ms ({:.3}..{:.3})  vs  GPU {gm:.3} ms ({:.3}..{:.3})  speedup {:.2}x  max_diff={max_diff}",
        cpu[0],
        cpu[cpu.len() - 1],
        gpu[0],
        gpu[gpu.len() - 1],
        cm / gm.max(0.001)
    );
}

fn fmt_ms(d: Duration) -> String {
    format!("{:.3} ms", d.as_secs_f64() * 1000.0)
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct MemInfo {
    pub working_set: usize,
    pub peak_working_set: usize,
}

#[cfg(windows)]
pub(crate) fn process_memory() -> Option<MemInfo> {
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
pub(crate) fn process_memory() -> Option<MemInfo> {
    None
}
