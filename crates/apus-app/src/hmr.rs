use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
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

impl DevOverlay {
    fn new(title: impl Into<String>, lines: Vec<String>) -> Self {
        Self { title: title.into(), lines }
    }

    pub fn runtime(err: &str) -> Self {
        Self::new("Runtime Error", err.lines().map(str::to_string).collect())
    }

    pub fn load(path: &str, err: &str) -> Self {
        Self::new("Load Error", vec![format!("cannot read `{path}`: {err}")])
    }

    pub fn compile(ms: f64, lines: Vec<String>) -> Self {
        Self::new(format!("Compile Error ({ms:.1} ms)"), lines)
    }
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
            let mut reader = BufReader::new(stdout).lines();
            let finish = |tx: &Sender<HmrEvent>, reason: String| {
                let _ = tx.send(HmrEvent::Exited { reason });
                wake();
            };
            loop {
                match reader.next() {
                    Some(Ok(raw)) => {
                        if let Some(ev) = parse_watch_event(&raw) {
                            if tx.send(ev).is_err() {
                                return;
                            }
                            wake();
                        }
                    }
                    Some(Err(err)) => return finish(&tx, format!("watcher read error: {err}")),
                    None => return finish(&tx, "compiler watcher exited".into()),
                }
            }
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
    std::env::temp_dir().join("apus-dev").join(format!("{stem}-{}.js", std::process::id()))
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
    let card_rect =
        GpuRect { x: ((lw - card_w) * 0.5).max(pad), y: ((lh - card_h) * 0.35).max(pad), w: card_w, h: card_h };
    let (card_x, card_y) = (card_rect.x, card_rect.y);
    let label = |y, text: &str, font_size, font_family, font_weight, color| {
        DrawCmd::Text(TextRun {
            x: card_x + 16.0,
            y,
            text: text.into(),
            color,
            font_size,
            line_height: None,
            letter_spacing: 0.0,
            truncate: false,
            font_family,
            font_weight,
            italic: false,
            max_width: Some(card_w - 32.0),
            align: TextAlign::Start,
        })
    };

    cmds.push(DrawCmd::BoxShadow {
        rect: card_rect,
        offset_x: 0.0,
        offset_y: 12.0,
        blur: 28.0,
        color: [0, 0, 0, 140],
        radius: 12.0,
    });
    cmds.push(DrawCmd::FillRect { rect: card_rect, color: [18, 21, 29, 250], radius: 12.0 });
    let header_color = [48, 20, 26, 255];
    cmds.push(DrawCmd::FillRect {
        rect: GpuRect { x: card_x, y: card_y, w: card_w, h: 42.0 },
        color: header_color,
        radius: 12.0,
    });
    cmds.push(DrawCmd::FillRect {
        rect: GpuRect { x: card_x, y: card_y + 30.0, w: card_w, h: 12.0 },
        color: header_color,
        radius: 0.0,
    });
    cmds.push(DrawCmd::StrokeRect { rect: card_rect, color: [239, 68, 68, 220], width: 1.5, radius: 12.0 });
    cmds.push(label(
        card_y + 11.0,
        &overlay.title,
        14.0,
        FontFamily::SansSerif,
        FontWeight::Bold,
        [252, 165, 165, 255],
    ));

    cmds.push(DrawCmd::PushClip(GpuRect {
        x: card_x + 14.0,
        y: card_y + 52.0,
        w: card_w - 28.0,
        h: (card_h - 86.0).max(20.0),
    }));
    let mut y = card_y + 54.0;
    for line in overlay.lines.iter().take(max_lines) {
        cmds.push(label(y, line, 12.5, FontFamily::Monospace, FontWeight::Normal, [232, 237, 245, 255]));
        y += line_h;
    }
    if extra > 0 {
        cmds.push(label(
            y,
            &format!("... and {extra} more diagnostic(s)"),
            12.0,
            FontFamily::Monospace,
            FontWeight::Normal,
            [148, 160, 184, 255],
        ));
    }
    cmds.push(DrawCmd::PopClip);

    cmds.push(label(
        card_y + card_h - 26.0,
        "Fix the error and save to reload. Execution limits reset app state.",
        11.5,
        FontFamily::SansSerif,
        FontWeight::Normal,
        [148, 160, 184, 255],
    ));
}

fn find_watch_script(tsx_path: &str) -> Result<PathBuf, String> {
    let rel = Path::new("packages").join("apus-compiler").join("src").join("watch.mjs");
    let mut candidates = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        candidates.extend([cwd.join(&rel), cwd.join("apus").join(&rel)]);
    }
    let anchors = [std::env::current_exe().ok(), std::fs::canonicalize(tsx_path).ok()];
    for anc in anchors.into_iter().flatten() {
        candidates.extend(anc.ancestors().skip(1).map(|a| a.join(&rel)));
    }
    candidates.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(&rel));
    candidates
        .into_iter()
        .find(|c| c.is_file())
        .ok_or_else(|| "cannot locate packages/apus-compiler/src/watch.mjs".into())
}

pub fn parse_watch_event(line: &str) -> Option<HmrEvent> {
    let json = line.trim();
    if !json.starts_with('{') || !json.ends_with('}') {
        return None;
    }
    let ms = json_number_field(json, "ms").unwrap_or(0.0);
    match json_string_field(json, "type")?.as_str() {
        "ok" => {
            let path = json_string_field(json, "path")?;
            let version = json_number_field(json, "version").unwrap_or(0.0) as u64;
            Some(HmrEvent::Compiled { path, ms, version })
        }
        "error" => Some(HmrEvent::Error { lines: json_string_array_field(json, "lines").unwrap_or_default(), ms }),
        _ => None,
    }
}

fn find_field_value<'a>(json: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("\"{key}\":");
    let bytes = json.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            if json[i..].starts_with(&needle) {
                return Some(json[i + needle.len()..].trim_start());
            }
            i += 1;
            while i < bytes.len() && bytes[i] != b'"' {
                i += if bytes[i] == b'\\' { 2 } else { 1 };
            }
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
            '\\' => match chars.next()?.1 {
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
                    if let Some(c) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                        out.push(c);
                    }
                }
                other => out.push(other),
            },
            other => out.push(other),
        }
    }
    None
}

fn json_string_field(json: &str, key: &str) -> Option<String> {
    parse_json_string(find_field_value(json, key)?).map(|(val, _)| val)
}

fn json_number_field(json: &str, key: &str) -> Option<f64> {
    let rest = find_field_value(json, key)?;
    let end = rest.find(|c: char| !matches!(c, '0'..='9' | '.' | '-' | '+' | 'e' | 'E')).unwrap_or(rest.len());
    rest[..end].parse().ok()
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
        if let Some(next) = rest.strip_prefix(',') {
            rest = next.trim_start();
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
        for invalid in ["", "not json", "[]", r#"{"type":"other"}"#, r#"{"type":"ok","ms":1}"#] {
            assert!(parse_watch_event(invalid).is_none(), "accepted {invalid:?}");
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
        let (tsx, out) = (dir.join("app.tsx"), dir.join("app.js"));
        let template = |label: &str, body: &str| {
            format!(
                "import {{ Text, View, signal }} from \"@apus/runtime\";\n\
                 export default function App() {{\n  const count = signal(0);\n  return (\n    <View class=\"p-4\"{body}>\n      <Text>{label}:{{count()}}</Text>\n    </View>\n  );\n}}\n"
            )
        };
        std::fs::write(&tsx, template("v1", " onClick={() => count.update((n) => n + 1)}")).unwrap();
        let watcher = DevWatcher::spawn(tsx.to_str().unwrap(), out.to_str().unwrap(), Arc::new(|| {})).unwrap();

        let mut engine = JsEngine::new().unwrap();
        let mut tree = UiTree::new();
        let text = |tree: &UiTree| tree.snapshot_tree().into_iter().find_map(|n| n.text);
        match watcher.recv_initial().unwrap() {
            HmrEvent::Compiled { path, version, .. } => {
                let js = std::fs::read_to_string(&path).unwrap();
                engine.eval_module(&format!("{path}#v{version}"), &js, &mut tree).unwrap();
            }
            HmrEvent::Error { lines, .. } => panic!("expected Compiled, got Error({lines:?})"),
            HmrEvent::Exited { reason } => panic!("expected Compiled, got Exited({reason})"),
        }
        tree.layout(300.0, 120.0);
        let (_id, handler) = tree.dispatch_click(10.0, 10.0).expect("click v1");
        engine.dispatch_handler(handler, &mut tree).unwrap();
        assert_eq!(text(&tree).as_deref(), Some("v1:1"));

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
        let broken = "import { Text, View, signal } from \"@apus/runtime\";\n\
                      export default function App() {\n  const count = signal(0);\n  return <View class=\"totally-bogus-class\"><Text>{count()}</Text></View>;\n}\n";
        std::fs::write(&tsx, broken).unwrap();
        match wait_event(&watcher) {
            HmrEvent::Error { lines, .. } => {
                assert!(lines.iter().any(|l| l.contains("APUS_CLASS_UNKNOWN")), "got {lines:?}");
            }
            _ => panic!("expected compile Error event"),
        }
        assert_eq!(text(&tree).as_deref(), Some("v1:1"));

        std::fs::write(&tsx, template("v2", "")).unwrap();
        match wait_event(&watcher) {
            HmrEvent::Compiled { path, version, ms } => {
                let js = std::fs::read_to_string(&path).unwrap();
                engine.reload_module(&format!("{path}#v{version}"), &js, &mut tree).unwrap();
                assert!(ms < 5000.0);
            }
            _ => panic!("expected Compiled event after fix"),
        }
        assert_eq!(text(&tree).as_deref(), Some("v2:1"));
        drop(watcher);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
