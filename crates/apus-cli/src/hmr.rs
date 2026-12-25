use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::thread;

use apus_gpu::{DrawCmd, FontFamily, FontWeight, Rect as GpuRect, TextAlign, TextRun};

pub enum HmrEvent {
    Compiled { path: String, ms: f64, version: u64 },
    Error { lines: Vec<String>, ms: f64 },
    Exited { reason: String },
}

pub struct DevOverlay {
    pub title: String,
    pub lines: Vec<String>,
}

pub struct DevWatcher {
    child: Child,
    rx: Receiver<HmrEvent>,
}

impl DevWatcher {
    pub fn spawn(tsx_path: &str, out_js_path: &str, wake: Arc<dyn Fn() + Send + Sync>) -> Result<Self, String> {
        let watch_script = find_watch_script(tsx_path)?;
        let mut child = Command::new("node")
            .arg(&watch_script)
            .arg(tsx_path)
            .arg(out_js_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| format!("failed to launch compiler watcher (`node {}`): {e}", watch_script.display()))?;

        let stdout = child.stdout.take().ok_or("watcher stdout unavailable")?;
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines() {
                match line {
                    Ok(raw) => {
                        if let Some(ev) = parse_watch_event(&raw) {
                            if tx.send(ev).is_err() {
                                return;
                            }
                            wake();
                        }
                    }
                    Err(err) => {
                        let _ = tx.send(HmrEvent::Exited { reason: format!("watcher read error: {err}") });
                        wake();
                        return;
                    }
                }
            }
            let _ = tx.send(HmrEvent::Exited { reason: "compiler watcher exited".into() });
            wake();
        });

        Ok(Self { child, rx })
    }

    pub fn try_recv(&self) -> Option<HmrEvent> {
        self.rx.try_recv().ok()
    }

    pub fn recv_initial(&self) -> Result<HmrEvent, String> {
        self.rx.recv().map_err(|_| "compiler watcher exited before initial build".to_string())
    }
}

impl Drop for DevWatcher {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn dev_output_path(tsx_path: &str) -> PathBuf {
    let stem = Path::new(tsx_path).file_stem().and_then(|s| s.to_str()).filter(|s| !s.is_empty()).unwrap_or("app");
    let pid = std::process::id();
    std::env::temp_dir().join("apus-dev").join(format!("{stem}-{pid}.js"))
}

pub fn append_error_overlay(cmds: &mut Vec<DrawCmd>, lw: f32, lh: f32, overlay: &DevOverlay) {
    cmds.push(DrawCmd::FillRect {
        rect: GpuRect { x: 0.0, y: 0.0, w: lw, h: lh },
        color: [8, 10, 16, 200],
        radius: 0.0,
    });

    let pad = 28.0;
    let card_w = (lw - pad * 2.0).clamp(280.0, 820.0);
    let max_lines = 14usize;
    let shown = overlay.lines.len().min(max_lines);
    let extra = overlay.lines.len().saturating_sub(shown);
    let line_h = 20.0;
    let body_h = (shown.max(1) as f32) * line_h + if extra > 0 { line_h } else { 0.0 };
    let card_h = (118.0 + body_h).min((lh - pad * 2.0).max(160.0));
    let card_x = ((lw - card_w) * 0.5).max(pad);
    let card_y = ((lh - card_h) * 0.35).max(pad);
    let card_rect = GpuRect { x: card_x, y: card_y, w: card_w, h: card_h };

    cmds.push(DrawCmd::BoxShadow {
        rect: card_rect,
        offset_x: 0.0,
        offset_y: 12.0,
        blur: 28.0,
        color: [0, 0, 0, 140],
        radius: 12.0,
    });
    cmds.push(DrawCmd::FillRect { rect: card_rect, color: [18, 21, 29, 250], radius: 12.0 });
    let header_rect = GpuRect { x: card_x, y: card_y, w: card_w, h: 42.0 };
    cmds.push(DrawCmd::FillRect { rect: header_rect, color: [48, 20, 26, 255], radius: 12.0 });
    cmds.push(DrawCmd::FillRect {
        rect: GpuRect { x: card_x, y: card_y + 30.0, w: card_w, h: 12.0 },
        color: [48, 20, 26, 255],
        radius: 0.0,
    });
    cmds.push(DrawCmd::StrokeRect { rect: card_rect, color: [239, 68, 68, 220], width: 1.5, radius: 12.0 });
    cmds.push(DrawCmd::Text(TextRun {
        x: card_x + 16.0,
        y: card_y + 11.0,
        text: overlay.title.clone().into(),
        color: [252, 165, 165, 255],
        font_size: 14.0,
        font_family: FontFamily::SansSerif,
        font_weight: FontWeight::Bold,
        max_width: Some(card_w - 32.0),
        align: TextAlign::Start,
    }));

    cmds.push(DrawCmd::PushClip(GpuRect {
        x: card_x + 14.0,
        y: card_y + 52.0,
        w: card_w - 28.0,
        h: (card_h - 86.0).max(20.0),
    }));
    let mut y = card_y + 54.0;
    for line in overlay.lines.iter().take(max_lines) {
        cmds.push(DrawCmd::Text(TextRun {
            x: card_x + 16.0,
            y,
            text: line.clone().into(),
            color: [232, 237, 245, 255],
            font_size: 12.5,
            font_family: FontFamily::Monospace,
            font_weight: FontWeight::Normal,
            max_width: Some(card_w - 32.0),
            align: TextAlign::Start,
        }));
        y += line_h;
    }
    if extra > 0 {
        cmds.push(DrawCmd::Text(TextRun {
            x: card_x + 16.0,
            y,
            text: format!("... and {extra} more diagnostic(s)").into(),
            color: [148, 160, 184, 255],
            font_size: 12.0,
            font_family: FontFamily::Monospace,
            font_weight: FontWeight::Normal,
            max_width: Some(card_w - 32.0),
            align: TextAlign::Start,
        }));
    }
    cmds.push(DrawCmd::PopClip);

    cmds.push(DrawCmd::Text(TextRun {
        x: card_x + 16.0,
        y: card_y + card_h - 26.0,
        text: "Fix the error and save to hot-reload (last valid state preserved)".into(),
        color: [148, 160, 184, 255],
        font_size: 11.5,
        font_family: FontFamily::SansSerif,
        font_weight: FontWeight::Normal,
        max_width: Some(card_w - 32.0),
        align: TextAlign::Start,
    }));
}

fn find_watch_script(tsx_path: &str) -> Result<PathBuf, String> {
    let rel = Path::new("packages").join("apus-compiler").join("src").join("watch.mjs");
    let mut candidates = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join(&rel));
        candidates.push(cwd.join("apus").join(&rel));
    }
    if let Ok(exe) = std::env::current_exe() {
        for ancestor in exe.ancestors().skip(1) {
            candidates.push(ancestor.join(&rel));
        }
    }
    if let Ok(abs) = std::fs::canonicalize(tsx_path) {
        for ancestor in abs.ancestors().skip(1) {
            candidates.push(ancestor.join(&rel));
        }
    }
    candidates.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join(&rel));
    for cand in candidates {
        if cand.is_file() {
            return Ok(cand);
        }
    }
    Err("cannot locate packages/apus-compiler/src/watch.mjs".into())
}

pub fn parse_watch_event(line: &str) -> Option<HmrEvent> {
    let trimmed = line.trim();
    if !trimmed.starts_with('{') || !trimmed.ends_with('}') {
        return None;
    }
    let kind = json_string_field(trimmed, "type")?;
    let ms = json_number_field(trimmed, "ms").unwrap_or(0.0);
    match kind.as_str() {
        "ok" => {
            let path = json_string_field(trimmed, "path")?;
            let version = json_number_field(trimmed, "version").unwrap_or(0.0) as u64;
            Some(HmrEvent::Compiled { path, ms, version })
        }
        "error" => {
            let lines = json_string_array_field(trimmed, "lines").unwrap_or_default();
            Some(HmrEvent::Error { lines, ms })
        }
        _ => None,
    }
}

fn find_field_value<'a>(json: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("\"{key}\":");
    let bytes = json.as_bytes();
    let mut i = 0;
    let mut in_str = false;
    let mut esc = false;
    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if json[i..].starts_with(&needle) {
            return Some(json[i + needle.len()..].trim_start());
        }
        if b == b'"' {
            in_str = true;
        }
        i += 1;
    }
    None
}

fn parse_json_string(s: &str) -> Option<(String, &str)> {
    let mut chars = s.char_indices();
    if chars.next()?.1 != '"' {
        return None;
    }
    let mut out = String::new();
    while let Some((idx, ch)) = chars.next() {
        match ch {
            '"' => return Some((out, &s[idx + 1..])),
            '\\' => {
                let (_, esc) = chars.next()?;
                match esc {
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    '/' => out.push('/'),
                    'b' => out.push('\u{08}'),
                    'f' => out.push('\u{0c}'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    'u' => {
                        let mut hex = String::with_capacity(4);
                        for _ in 0..4 {
                            hex.push(chars.next()?.1);
                        }
                        if let Ok(code) = u32::from_str_radix(&hex, 16) {
                            if let Some(c) = char::from_u32(code) {
                                out.push(c);
                            }
                        }
                    }
                    other => out.push(other),
                }
            }
            other => out.push(other),
        }
    }
    None
}

fn json_string_field(json: &str, key: &str) -> Option<String> {
    let rest = find_field_value(json, key)?;
    parse_json_string(rest).map(|(val, _)| val)
}

fn json_number_field(json: &str, key: &str) -> Option<f64> {
    let rest = find_field_value(json, key)?;
    let end = rest.find(|c: char| !matches!(c, '0'..='9' | '.' | '-' | '+' | 'e' | 'E')).unwrap_or(rest.len());
    rest[..end].parse::<f64>().ok()
}

fn json_string_array_field(json: &str, key: &str) -> Option<Vec<String>> {
    let mut rest = find_field_value(json, key)?.strip_prefix('[')?.trim_start();
    let mut items = Vec::new();
    if rest.starts_with(']') {
        return Some(items);
    }
    loop {
        let (item, after) = parse_json_string(rest)?;
        items.push(item);
        rest = after.trim_start();
        if rest.starts_with(',') {
            rest = rest[1..].trim_start();
        } else if rest.starts_with(']') {
            return Some(items);
        } else {
            return None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ok_and_error_watch_events() {
        let ok = parse_watch_event(r#"{"type":"ok","path":"C:\\tmp\\app.js","ms":42.5,"version":3}"#).unwrap();
        match ok {
            HmrEvent::Compiled { path, ms, version } => {
                assert_eq!(path, r"C:\tmp\app.js");
                assert!((ms - 42.5).abs() < 0.01);
                assert_eq!(version, 3);
            }
            _ => panic!("expected Compiled"),
        }

        let err = parse_watch_event(
            r#"{"type":"error","ms":18.2,"lines":["app.tsx:4:10 APUS_CLASS_UNKNOWN: unknown class \"bogus\""]}"#,
        )
        .unwrap();
        match err {
            HmrEvent::Error { lines, ms } => {
                assert!((ms - 18.2).abs() < 0.01);
                assert_eq!(lines, vec![r#"app.tsx:4:10 APUS_CLASS_UNKNOWN: unknown class "bogus""#]);
            }
            _ => panic!("expected Error"),
        }
    }

    #[test]
    fn error_overlay_appends_backdrop_card_and_diagnostic_lines() {
        let mut cmds = Vec::new();
        let overlay = DevOverlay {
            title: "Compile Error (12.3 ms)".into(),
            lines: vec!["app.tsx:5:3 TS2322: type mismatch".into()],
        };
        append_error_overlay(&mut cmds, 800.0, 600.0, &overlay);
        assert!(cmds.iter().any(|c| matches!(c, DrawCmd::Text(t) if t.text.contains("Compile Error"))));
        assert!(cmds.iter().any(|c| matches!(c, DrawCmd::Text(t) if t.text.contains("TS2322"))));
    }

    #[test]
    fn error_overlay_renders_over_live_tree_without_losing_underlying_state() {
        use apus_gpu::{Renderer, SurfaceDesc};
        use apus_js::JsEngine;
        use apus_render::{encode_png, SoftwareRenderer};
        use apus_runtime::UiTree;

        let mut engine = JsEngine::new().unwrap();
        let mut tree = UiTree::new();
        let src = r##"
            import { Text, View, __hmrSignal, mount } from "@apus/runtime";
            function App() {
                const count = __hmrSignal("App:count#0", 7);
                return View({
                    class: { b: [["padding", "24px"], ["background", "#0f172a"]], v: [] },
                    children: [Text({ class: { b: [["font-size", "24px"], ["color", "#f8fafc"]], v: [] }, get children() { return `Live count: ${count()}`; } })],
                });
            }
            mount(App);
        "##;
        engine.eval_module("live.js#1", src, &mut tree).unwrap();
        tree.layout(760.0, 420.0);
        let mut cmds = tree.build_display_list([15, 23, 42, 255]);
        let overlay = DevOverlay {
            title: "Compile Error (24.6 ms)".into(),
            lines: vec![
                "showcase.tsx:142:18 APUS_CLASS_UNKNOWN: unknown class `bg-bogus`; did you mean `bg-transparent`?"
                    .into(),
                "showcase.tsx:148:9 TS2322: Type 'number' is not assignable to type 'string'.".into(),
            ],
        };
        append_error_overlay(&mut cmds, 760.0, 420.0, &overlay);

        let mut renderer = SoftwareRenderer::new();
        let mut fb = renderer.create_surface(SurfaceDesc { width: 760, height: 420, scale: 1.0 }).unwrap();
        renderer.submit(&mut fb, &cmds).unwrap();
        let png = encode_png(&fb);
        assert!(png.len() > 2000);

        let verify_dir =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("target").join("verify").join("hmr");
        let _ = std::fs::create_dir_all(&verify_dir);
        let _ = std::fs::write(verify_dir.join("error-overlay.png"), &png);
    }

    #[test]
    fn watcher_end_to_end_compiles_reports_error_and_hot_reloads_with_state() {
        use std::time::{Duration, Instant};

        use apus_js::JsEngine;
        use apus_runtime::UiTree;

        let dir = std::env::temp_dir().join(format!("apus-hmr-e2e-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let tsx = dir.join("app.tsx");
        let out = dir.join("app.js");

        let v1 = r#"import { Text, View, signal } from "@apus/runtime";
export default function App() {
  const count = signal(0);
  return (
    <View class="p-4" onClick={() => count.update((n) => n + 1)}>
      <Text>v1:{count()}</Text>
    </View>
  );
}
"#;
        std::fs::write(&tsx, v1).unwrap();

        let watcher = DevWatcher::spawn(tsx.to_str().unwrap(), out.to_str().unwrap(), Arc::new(|| {})).unwrap();

        let mut engine = JsEngine::new().unwrap();
        let mut tree = UiTree::new();

        match watcher.recv_initial().unwrap() {
            HmrEvent::Compiled { path, version, .. } => {
                let js = std::fs::read_to_string(&path).unwrap();
                engine.eval_module(&format!("{path}#v{version}"), &js, &mut tree).unwrap();
            }
            other => panic!(
                "expected initial Compiled event, got {}",
                match other {
                    HmrEvent::Error { lines, .. } => format!("Error({lines:?})"),
                    HmrEvent::Exited { reason } => format!("Exited({reason})"),
                    HmrEvent::Compiled { .. } => unreachable!(),
                }
            ),
        }
        tree.layout(300.0, 120.0);
        let (_id, handler) = tree.dispatch_click(10.0, 10.0).expect("click v1");
        engine.dispatch_handler(handler, &mut tree).unwrap();
        assert_eq!(tree.snapshot_tree().into_iter().find_map(|n| n.text).as_deref(), Some("v1: 1"));

        let wait_event = |w: &DevWatcher| -> HmrEvent {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                if let Some(ev) = w.try_recv() {
                    return ev;
                }
                assert!(Instant::now() < deadline, "timed out waiting for watcher event");
                thread::sleep(Duration::from_millis(20));
            }
        };

        let broken = r#"import { Text, View, signal } from "@apus/runtime";
export default function App() {
  const count = signal(0);
  return <View class="totally-bogus-class"><Text>{count()}</Text></View>;
}
"#;
        std::fs::write(&tsx, broken).unwrap();
        match wait_event(&watcher) {
            HmrEvent::Error { lines, .. } => {
                assert!(lines.iter().any(|l| l.contains("APUS_CLASS_UNKNOWN")), "got {lines:?}");
            }
            _ => panic!("expected compile Error event"),
        }
        assert_eq!(tree.snapshot_tree().into_iter().find_map(|n| n.text).as_deref(), Some("v1: 1"));

        let v2 = r#"import { Text, View, signal } from "@apus/runtime";
export default function App() {
  const count = signal(0);
  return (
    <View class="p-4">
      <Text>v2:{count()}</Text>
    </View>
  );
}
"#;
        std::fs::write(&tsx, v2).unwrap();
        match wait_event(&watcher) {
            HmrEvent::Compiled { path, version, ms } => {
                let js = std::fs::read_to_string(&path).unwrap();
                engine.reload_module(&format!("{path}#v{version}"), &js, &mut tree).unwrap();
                assert!(ms < 5000.0);
            }
            _ => panic!("expected Compiled event after fix"),
        }
        assert_eq!(tree.snapshot_tree().into_iter().find_map(|n| n.text).as_deref(), Some("v2: 1"));

        drop(watcher);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
