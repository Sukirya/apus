use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

use apus_app::{
    dispatch_handler_arg, dispatch_key_down, dispatch_press, drain_observer_events, load_js_app, process_memory,
    Backend, CLEAR_COLOR,
};
use apus_gpu::effects::{cpu_box_shadow, cpu_gaussian_blur, cpu_scale_bilinear};
use apus_gpu::{DrawCmd, PhysicalSize, Rect, Renderer, ShadowParams, SurfaceDesc};
use apus_js::{JsEngine, ManualClock};
use apus_render::{encode_png, Framebuffer, SoftwareRenderer};
use apus_runtime::{InputDispatch, NodeId, NodeSnapshot, UiTree};

use crate::dump::{commands_dump_json, layout_dump_json, tree_dump_json, LayoutDumpNode};
use crate::{CliArgs, ScriptAction};

fn ensure_parent(out_path: &str) -> Result<(), String> {
    if let Some(parent) = Path::new(out_path).parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| format!("cannot create `{}`: {e}", parent.display()))?;
    }
    Ok(())
}

fn write_file(out_path: &str, bytes: &[u8]) -> Result<(), String> {
    ensure_parent(out_path)?;
    std::fs::write(out_path, bytes).map_err(|e| format!("cannot write `{out_path}`: {e}"))
}

fn make_renderer(backend: Backend) -> SoftwareRenderer {
    match backend {
        Backend::Software => SoftwareRenderer::new(),
        Backend::Gpu => SoftwareRenderer::with_gpu(),
    }
}

fn backend_label(r: &SoftwareRenderer) -> String {
    match r.gpu_info() {
        Some(info) => format!("{} [{}]", r.name(), info.backend),
        None => r.name().to_string(),
    }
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
    let mut r = make_renderer(backend);
    let mut fb = r.create_surface(SurfaceDesc { width: phys_w, height: phys_h, scale }).map_err(|e| e.to_string())?;
    r.submit(&mut fb, cmds).map_err(|e| e.to_string())?;
    Ok((backend_label(&r), fb))
}

fn sync_layout(engine: &mut JsEngine, tree: &mut UiTree, lw: f32, lh: f32) -> Result<(), String> {
    if engine.advance_layout(tree, lw, lh).map_err(|e| e.to_string())? {
        return Err("layout observers did not converge within the frame budget".into());
    }
    Ok(())
}

fn run_action(
    engine: &mut JsEngine,
    tree: &mut UiTree,
    action: &ScriptAction,
    clock: &ManualClock,
    lw: f32,
    lh: f32,
) -> Result<(), String> {
    match action {
        ScriptAction::Expect(selector) => {
            crate::selector::resolve(tree, lw, lh, selector)?;
        }
        ScriptAction::Click(target) => {
            let (cx, cy) = match target {
                crate::ClickTarget::Point(x, y) => (*x, *y),
                crate::ClickTarget::Selector(selector) => crate::selector::click_point(tree, lw, lh, selector)?,
            };
            let focus_before = tree.focused();
            dispatch_press(engine, tree, cx, cy)?;
            if tree.focused() != focus_before || tree.is_dirty() {
                sync_layout(engine, tree, lw, lh)?;
            }
        }
        ScriptAction::Drag(x1, y1, x2, y2) => {
            dispatch_press(engine, tree, *x1, *y1)?;
            tree.dispatch_pointer_move(*x2, *y2);
            tree.dispatch_pointer_up();
            sync_layout(engine, tree, lw, lh)?;
        }
        ScriptAction::Wheel(wx, wy, dy) => {
            let scrolled = tree.dispatch_wheel(*wx, *wy, *dy);
            let obs = drain_observer_events(engine, tree)?;
            if scrolled || obs {
                sync_layout(engine, tree, lw, lh)?;
            }
        }
        ScriptAction::Type(text) | ScriptAction::ImePreedit(text) | ScriptAction::ImeCommit(text) => {
            let dispatch = if matches!(action, ScriptAction::Type(_)) {
                tree.dispatch_text(text)
            } else {
                tree.dispatch_ime(text, matches!(action, ScriptAction::ImeCommit(_)))
            };
            if let InputDispatch::Callback { handler, value, .. } = dispatch {
                dispatch_handler_arg(engine, tree, handler, &value)?;
            }
            sync_layout(engine, tree, lw, lh)?;
        }
        ScriptAction::Key(key) => {
            let (_, prevented) = dispatch_key_down(engine, tree, key.label())?;
            if !prevented {
                if let InputDispatch::Callback { handler, value, .. } = tree.dispatch_key(*key) {
                    dispatch_handler_arg(engine, tree, handler, &value)?;
                }
            }
            let _ = drain_observer_events(engine, tree)?;
            sync_layout(engine, tree, lw, lh)?;
        }
        ScriptAction::Advance(ms) => {
            let mut remaining = Duration::from_millis((*ms).into());
            let mut stalled = 0;
            loop {
                let step = engine.next_timer_delay().unwrap_or(remaining).min(remaining);
                stalled = if step.is_zero() { stalled + 1 } else { 0 };
                if stalled > 1024 {
                    return Err("virtual time stalled on zero-delay timers".into());
                }
                clock.advance(step);
                remaining -= step;
                let mut dirty = tree.tick_animations(step.as_secs_f32() * 1000.0);
                dirty |= engine.poll_timers(tree).map_err(|e| e.to_string())?;
                if dirty {
                    sync_layout(engine, tree, lw, lh)?;
                }
                if remaining.is_zero() && engine.next_timer_delay() != Some(Duration::ZERO) {
                    break;
                }
            }
        }
        ScriptAction::Wait(ms) => {
            let deadline = Instant::now() + Duration::from_millis(*ms);
            let mut last = Instant::now();
            loop {
                let now = Instant::now();
                let dt = (now - last).as_secs_f32() * 1000.0;
                last = now;
                let mut dirty = engine.poll_timers(tree).map_err(|e| e.to_string())?;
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
        }
    }
    Ok(())
}

pub(crate) fn run_render_js(args: &CliArgs) -> Result<(), String> {
    let total_start = Instant::now();
    let clock = ManualClock::default();
    let (mut engine, mut tree) = if args.actions.iter().any(|a| matches!(a, ScriptAction::Advance(_))) {
        let engine = JsEngine::with_manual_clock(clock.clone()).map_err(|e| e.to_string())?;
        apus_app::load_with_engine(&args.path, engine)?
    } else {
        load_js_app(&args.path)?
    };
    let (lw, lh) = (args.width.unwrap_or(720.0), args.height.unwrap_or(320.0));
    sync_layout(&mut engine, &mut tree, lw, lh)?;
    for (index, action) in args.actions.iter().enumerate() {
        run_action(&mut engine, &mut tree, action, &clock, lw, lh)
            .map_err(|error| format!("step {}: {error}", index + 1))?;
    }
    let actions_run = args.actions.len();

    let needs_dumps = args.dump_tree.is_some() || args.dump_layout.is_some();
    let layout_snapshot = if needs_dumps { tree.layout(lw, lh).cloned() } else { None };
    let snapshots = if needs_dumps { tree.snapshot_tree() } else { Vec::new() };

    let cmds = tree.build_display_list(CLEAR_COLOR);
    let (backend_label, fb) = render_cmds_to_fb(args.backend, &cmds, lw, lh, args.scale)?;
    let out_path = args.out.clone().unwrap_or_else(|| "out.png".into());
    let png = encode_png(&fb);
    write_file(&out_path, &png)?;

    if let (Some(path), Some(layout)) = (&args.dump_layout, &layout_snapshot) {
        let by_id: BTreeMap<u32, &NodeSnapshot> = snapshots.iter().map(|snapshot| (snapshot.id.0, snapshot)).collect();
        let mut nodes = Vec::new();
        let mut stack = vec![&layout.root];
        while let Some(node) = stack.pop() {
            stack.extend(node.children.iter().rev());
            let snapshot = by_id.get(&node.id).copied();
            let kind = snapshot.map_or("view", |s| s.kind.as_str());
            let text = snapshot
                .and_then(|s| s.text.clone())
                .or_else(|| node.text.as_deref().map(str::to_string))
                .filter(|_| kind == "text" || kind == "input");
            let scroll_y = snapshot.map_or_else(|| tree.scroll_y(NodeId(node.id)), |s| s.scroll_y);
            nodes.push(LayoutDumpNode {
                source: snapshot.and_then(crate::selector::source_location),
                id: node.id,
                kind,
                rect: [node.rect.x, node.rect.y, node.rect.w, node.rect.h],
                clip: node.clip.map(|c| [c.x, c.y, c.w, c.h]),
                scroll_y,
                text,
            });
        }
        write_file(path, layout_dump_json(&nodes).as_bytes())?;
    }
    if let Some(path) = &args.dump_tree {
        write_file(path, tree_dump_json(&snapshots).as_bytes())?;
    }
    if let Some(path) = &args.dump_commands {
        write_file(path, commands_dump_json(&cmds).as_bytes())?;
    }

    if args.stats {
        println!("backend: {backend_label} ({}x{} @ {}x)", fb.width, fb.height, args.scale);
        println!("nodes: {}, draw commands: {}, actions: {actions_run}", tree.node_count(), cmds.len());
        println!("total:   {}", fmt_ms(total_start.elapsed()));
    }
    println!("wrote {out_path} ({} bytes, {}x{})", png.len(), fb.width, fb.height);
    Ok(())
}

fn median_range(samples: &mut [Duration]) -> (f64, f64, f64) {
    samples.sort_unstable();
    let ms = |i: usize| samples[i].as_secs_f64() * 1000.0;
    let n = samples.len();
    (ms(0), (ms((n - 1) / 2) + ms(n / 2)) / 2.0, ms(n - 1))
}

#[test]
fn timings_are_in_milliseconds_for_even_and_odd_samples() {
    let mut samples = [3, 1, 2].map(Duration::from_millis);
    assert_eq!(median_range(&mut samples[..2]), (1.0, 2.0, 3.0));
    assert_eq!(median_range(&mut samples), (1.0, 2.0, 3.0));
    assert_eq!(median_range(&mut [Duration::from_micros(500)]), (0.5, 0.5, 0.5));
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
    let mut renderer = make_renderer(args.backend);
    let mut fb = renderer
        .create_surface(SurfaceDesc { width: phys.width, height: phys.height, scale: 1.0 })
        .map_err(|e| e.to_string())?;
    let backend_label = backend_label(&renderer);
    let init_ms = t_init.elapsed();
    let mem_after_backend = process_memory();

    let n = args.frames;
    let (mut layout_times, mut dl_times, mut raster_times, mut render_times, mut total_times) = (
        Vec::with_capacity(n),
        Vec::with_capacity(n),
        Vec::with_capacity(n),
        Vec::with_capacity(n),
        Vec::with_capacity(n),
    );
    for _ in 0..n {
        tree.invalidate_layout();
        let t0 = Instant::now();
        tree.layout(lw, lh);
        let t1 = Instant::now();
        let cmds = tree.build_display_list(CLEAR_COLOR);
        let t2 = Instant::now();
        renderer.submit(&mut fb, &cmds).map_err(|e| e.to_string())?;
        let t3 = Instant::now();
        std::hint::black_box(&fb.pixels);
        layout_times.push(t1.duration_since(t0));
        dl_times.push(t2.duration_since(t1));
        raster_times.push(t3.duration_since(t2));
        render_times.push(t3.duration_since(t1));
        total_times.push(t3.duration_since(t0));
    }

    let mem_final = process_memory();
    let last_hash = {
        use std::hash::{DefaultHasher, Hasher};
        let mut hash = DefaultHasher::new();
        hash.write(&fb.pixels);
        hash.finish()
    };
    println!("backend:       {backend_label}");
    println!("scene:         {}x{}, {} nodes (checksum {last_hash})", phys.width, phys.height, tree.node_count());
    println!("js+mount init: {}", fmt_ms(js_init_ms));
    println!("backend init:  {}", fmt_ms(init_ms));
    for (label, samples) in [
        ("layout:", &mut layout_times),
        ("display_list:", &mut dl_times),
        ("raster:", &mut raster_times),
        ("render:", &mut render_times),
        ("frame total:", &mut total_times),
    ] {
        let len = samples.len();
        let (min, med, max) = median_range(samples);
        println!("{label:<14} median {med:.3} ms  (range {min:.3} .. {max:.3} ms, n={len})");
    }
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

macro_rules! bench_effect {
    ($name:literal, $iters:expr, $cpu_t:expr, $gpu_t:expr, $cpu_out:expr, $gpu_out:expr, $run_cpu:expr, $run_gpu:expr) => {{
        $cpu_t.clear();
        $gpu_t.clear();
        for _ in 0..$iters {
            let t0 = Instant::now();
            $run_cpu;
            $cpu_t.push(t0.elapsed());
            let t1 = Instant::now();
            $run_gpu;
            $gpu_t.push(t1.elapsed());
        }
        let max_diff = $cpu_out.iter().zip(&$gpu_out).map(|(&a, &b)| a.abs_diff(b)).max().unwrap_or(0);
        let (cmin, cmed, cmax) = median_range(&mut $cpu_t);
        let (gmin, gmed, gmax) = median_range(&mut $gpu_t);
        println!(
            "  {:<20} CPU {cmed:.3} ms ({cmin:.3}..{cmax:.3})  vs  GPU {gmed:.3} ms ({gmin:.3}..{gmax:.3})  speedup {:.2}x  max_diff={max_diff}",
            $name,
            cmed / gmed.max(0.001)
        );
    }};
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
    let (bw, bh, dw, dh) = (512u32, 512u32, 1024u32, 1024u32);
    let src: Vec<u8> = (0..(bw * bh * 4) as usize).map(|i| ((i * 37) & 255) as u8).collect();
    let (mut cpu_out, mut gpu_out) = (vec![0u8; src.len()], vec![0u8; src.len()]);
    let shadow_params = ShadowParams {
        width: 640,
        height: 480,
        rect: Rect { x: 64.0, y: 64.0, w: 512.0, h: 352.0 },
        radius: 24.0,
        blur: 32.0,
        color: [15, 23, 42, 160],
    };
    let (mut cpu_sh, mut gpu_sh) = (vec![0u8; 640 * 480 * 4], vec![0u8; 640 * 480 * 4]);
    let (mut cpu_sc, mut gpu_sc) = (vec![0u8; (dw * dh * 4) as usize], vec![0u8; (dw * dh * 4) as usize]);
    let (mut cpu_t, mut gpu_t) = (Vec::with_capacity(iters), Vec::with_capacity(iters));

    bench_effect!(
        "blur 512x512 r=16",
        iters,
        cpu_t,
        gpu_t,
        cpu_out,
        gpu_out,
        cpu_gaussian_blur(bw, bh, 16, &src, &mut cpu_out),
        gpu.gaussian_blur(bw, bh, 16, &src, &mut gpu_out).expect("gpu blur")
    );
    bench_effect!(
        "shadow 640x480 b=32",
        iters,
        cpu_t,
        gpu_t,
        cpu_sh,
        gpu_sh,
        cpu_box_shadow(shadow_params, &mut cpu_sh),
        gpu.render_box_shadow(shadow_params, &mut gpu_sh).expect("gpu shadow")
    );
    bench_effect!(
        "scale 512->1024",
        iters,
        cpu_t,
        gpu_t,
        cpu_sc,
        gpu_sc,
        cpu_scale_bilinear(bw, bh, dw, dh, &src, &mut cpu_sc),
        gpu.scale_bilinear(bw, bh, dw, dh, &src, &mut gpu_sc).expect("gpu scale")
    );
}

fn fmt_ms(d: Duration) -> String {
    format!("{:.3} ms", d.as_secs_f64() * 1000.0)
}
