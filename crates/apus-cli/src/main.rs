use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(feature = "vulkan")]
use apus_gpu::vulkan::{DeviceInfo, OffscreenTarget, VulkanContext, WindowTarget};
use apus_gpu::{
    DrawCmd, FontFamily, FontWeight, ObjectFit, PhysicalSize, Rect as GpuRect, Renderer, SurfaceDesc, TextAlign,
};
use apus_js::JsEngine;
use apus_platform::{
    ButtonState, ControlFlow, CursorKind, Key, PointerButton, Window, WindowConfig, WindowEvent, WindowHandle,
};
#[cfg(feature = "vulkan")]
use apus_render::lower_display_list;
use apus_render::{diff_display_list, encode_png, DirtyRegion, Framebuffer, PixelFormat, SoftwareRenderer};
use apus_runtime::{
    CursorStyle, EventKind, HandlerId, InputDispatch, KeyAction, NodeId, NodeKind, NodeSnapshot, UiTree,
};
use apus_style::{GridTrack, Style};

const USAGE: &str = "\
apus — Apus CLI

USAGE:
    apus run-js <app.js> [--backend software|vulkan] [--width <px>] [--height <px>] [--stats]
    apus render-js <app.js> [--backend software|vulkan] [--width <px>] [--height <px>] [--scale <f>] [--click <x,y>]... [--drag <x1,y1,x2,y2>]... [--wheel <x,y,dy>]... [--type <text>]... [--key <name>]... [--wait <ms>]... [--out <out.png>] [--dump-layout <path.json>] [--dump-commands <path.json>] [--dump-tree <path.json>] [--stats]
    apus bench <app.js> [--backend software|vulkan] [--width <px>] [--height <px>] [--frames <n>]
    apus style-manifest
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
    dump_layout: Option<String>,
    dump_commands: Option<String>,
    dump_tree: Option<String>,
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
    if raw_cmd == "style-manifest" {
        if let Some(extra) = it.next() {
            return Err(format!("unexpected argument `{extra}` for style-manifest"));
        }
        print_style_manifest();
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
        dump_layout: None,
        dump_commands: None,
        dump_tree: None,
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
                    "tab" => KeyAction::Tab { backwards: false },
                    "shift+tab" | "backtab" => KeyAction::Tab { backwards: true },
                    "undo" => KeyAction::Undo,
                    "redo" => KeyAction::Redo,
                    _ => return Err(format!("unknown --key `{raw}`")),
                };
                args.actions.push(ScriptAction::Key(key));
            }
            "--wait" => {
                let raw = it.next().ok_or("--wait needs milliseconds")?;
                let ms = raw.parse::<u64>().map_err(|_| format!("invalid --wait `{raw}`"))?;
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
            "--dump-layout" => {
                args.dump_layout = Some(it.next().ok_or("--dump-layout needs a path")?);
            }
            "--dump-commands" => {
                args.dump_commands = Some(it.next().ok_or("--dump-commands needs a path")?);
            }
            "--dump-tree" => {
                args.dump_tree = Some(it.next().ok_or("--dump-tree needs a path")?);
            }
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
    if !matches!(args.cmd, Subcommand::RenderJs)
        && (args.dump_layout.is_some() || args.dump_commands.is_some() || args.dump_tree.is_some())
    {
        return Err("--dump-layout, --dump-commands, and --dump-tree are only supported by render-js".into());
    }
    Ok(args)
}

fn parse_pos(s: &str) -> Result<f32, String> {
    parse_f32(s).ok().filter(|v| v.is_finite() && *v > 0.0).ok_or_else(|| format!("invalid positive number `{s}`"))
}

fn parse_f32(s: &str) -> Result<f32, String> {
    s.trim().parse::<f32>().map_err(|_| format!("invalid number `{s}`"))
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

struct LayoutDumpNode {
    id: u32,
    kind: &'static str,
    rect: [f32; 4],
    clip: Option<[f32; 4]>,
    scroll_y: f32,
    text: Option<String>,
}

fn node_kind_name(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::View => "view",
        NodeKind::Text => "text",
        NodeKind::Input => "input",
        NodeKind::Image => "image",
    }
}

fn event_name(event: EventKind) -> &'static str {
    match event {
        EventKind::Click => "click",
        EventKind::Input => "input",
        EventKind::Submit => "submit",
        EventKind::PointerDown => "pointerdown",
        EventKind::KeyDown => "keydown",
    }
}

fn grid_track_string(track: &GridTrack) -> String {
    match track {
        GridTrack::Px(v) => format!("{v}px"),
        GridTrack::Percent(v) => format!("{v}%"),
        GridTrack::Fr(v) => format!("{v}fr"),
        GridTrack::Auto => "auto".into(),
    }
}

fn css_keyword(debug: &str) -> String {
    let debug = match debug {
        "NoWrap" => "nowrap",
        "SansSerif" => "sans-serif",
        other => other,
    };
    let mut out = String::new();
    for (index, ch) in debug.chars().enumerate() {
        if ch.is_ascii_uppercase() {
            if index > 0 {
                out.push('-');
            }
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

struct Json {
    out: String,
    first: bool,
}

impl Json {
    fn new() -> Self {
        Self { out: String::new(), first: true }
    }

    fn raw(&mut self, value: &str) -> &mut Self {
        self.out.push_str(value);
        self
    }

    fn sep(&mut self) -> &mut Self {
        if self.first {
            self.first = false;
        } else {
            self.out.push(',');
        }
        self
    }

    fn object(&mut self, f: impl FnOnce(&mut Self)) -> &mut Self {
        self.out.push('{');
        let outer_first = std::mem::replace(&mut self.first, true);
        f(self);
        self.first = outer_first;
        self.out.push('}');
        self
    }

    fn array<T>(&mut self, items: &[T], mut f: impl FnMut(&mut Self, &T)) -> &mut Self {
        self.out.push('[');
        let outer_first = std::mem::replace(&mut self.first, true);
        for item in items {
            self.sep();
            f(self, item);
        }
        self.first = outer_first;
        self.out.push(']');
        self
    }

    fn key(&mut self, name: &str) -> &mut Self {
        self.sep();
        self.out.push('"');
        self.out.push_str(name);
        self.out.push_str("\":");
        self
    }

    fn string(&mut self, value: &str) -> &mut Self {
        write_json_string(&mut self.out, value);
        self
    }

    fn f32(&mut self, value: f32) -> &mut Self {
        if value.is_finite() {
            self.out.push_str(&value.to_string());
        } else {
            self.out.push_str("null");
        }
        self
    }

    fn opt<T>(&mut self, value: Option<T>, f: impl FnOnce(&mut Self, T) -> &mut Self) -> &mut Self {
        match value {
            Some(value) => f(self, value),
            None => self.raw("null"),
        }
    }

    fn u32(&mut self, value: u32) -> &mut Self {
        self.out.push_str(&value.to_string());
        self
    }

    fn i32(&mut self, value: i32) -> &mut Self {
        self.out.push_str(&value.to_string());
        self
    }

    fn bool(&mut self, value: bool) -> &mut Self {
        self.raw(if value { "true" } else { "false" })
    }

    fn color(&mut self, color: [u8; 4]) -> &mut Self {
        self.raw(&format!("[{},{},{},{}]", color[0], color[1], color[2], color[3]))
    }

    fn rect(&mut self, rect: [f32; 4]) -> &mut Self {
        self.object(|j| {
            j.key("x").f32(rect[0]);
            j.key("y").f32(rect[1]);
            j.key("w").f32(rect[2]);
            j.key("h").f32(rect[3]);
        })
    }

    fn edges(&mut self, edges: [f32; 4]) -> &mut Self {
        self.object(|j| {
            j.key("top").f32(edges[0]);
            j.key("right").f32(edges[1]);
            j.key("bottom").f32(edges[2]);
            j.key("left").f32(edges[3]);
        })
    }
}

fn print_style_manifest() {
    let mut j = Json::new();
    j.array(apus_style::STYLE_PROPERTIES, |j, prop| {
        j.object(|j| {
            j.key("name").string(prop.name);
            j.key("syntax").string(prop.syntax);
            j.key("example").string(prop.example);
        });
    });
    println!("{}", j.out);
}

fn write_json_string(out: &mut String, value: &str) {
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn write_style_json(j: &mut Json, style: &Style) {
    j.object(|j| {
        j.key("display").string(&css_keyword(&format!("{:?}", style.display)));
        j.key("position").string(&css_keyword(&format!("{:?}", style.position)));
        j.key("flex_direction").string(&css_keyword(&format!("{:?}", style.flex_direction)));
        j.key("flex_wrap").string(&css_keyword(&format!("{:?}", style.flex_wrap)));
        j.key("align_items").string(&css_keyword(&format!("{:?}", style.align_items)));
        j.key("justify_content").string(&css_keyword(&format!("{:?}", style.justify_content)));
        j.key("overflow").string(&css_keyword(&format!("{:?}", style.overflow)));
        j.key("gap").f32(style.gap);
        j.key("flex_grow").f32(style.flex_grow);
        j.key("flex_shrink").f32(style.flex_shrink);
        j.key("opacity").f32(style.opacity);
        j.key("border_radius").f32(style.border_radius);
        j.key("padding").edges([style.padding.top, style.padding.right, style.padding.bottom, style.padding.left]);
        j.key("margin").edges([style.margin.top, style.margin.right, style.margin.bottom, style.margin.left]);
        j.key("top").opt(style.top, Json::f32);
        j.key("left").opt(style.left, Json::f32);
        j.key("right").opt(style.right, Json::f32);
        j.key("bottom").opt(style.bottom, Json::f32);
        j.key("font_size").opt(style.font_size, Json::f32);
        j.key("font_family").string(&css_keyword(&format!("{:?}", style.font_family)));
        j.key("font_weight").string(&css_keyword(&format!("{:?}", style.font_weight)));
        j.key("text_align").string(&css_keyword(&format!("{:?}", style.text_align)));
        j.key("object_fit").string(&css_keyword(&format!("{:?}", style.object_fit)));
        j.key("cursor").string(&css_keyword(&format!("{:?}", style.cursor)));
        j.key("user_select").string(&css_keyword(&format!("{:?}", style.user_select)));
        j.key("grid_template_columns").array(&style.grid_template_columns, |j, track| {
            j.string(&grid_track_string(track));
        });
        j.key("grid_template_rows").array(&style.grid_template_rows, |j, track| {
            j.string(&grid_track_string(track));
        });
        j.key("grid_column_span").u32(style.grid_column_span);
        j.key("grid_row_span").u32(style.grid_row_span);
        j.key("active_background").opt(style.active_background.map(|c| c.to_array()), Json::color);
        j.key("outline_width").f32(style.outline_width);
        j.key("outline_color").opt(style.outline_color.map(|c| c.to_array()), Json::color);
        j.key("z_index").i32(style.z_index);
        j.key("disabled").bool(style.disabled);
    });
}

fn layout_dump_json(nodes: &[LayoutDumpNode]) -> String {
    let mut j = Json::new();
    j.array(nodes, |j, node| {
        j.object(|j| {
            j.key("id").u32(node.id);
            j.key("kind").string(node.kind);
            j.key("rect").rect(node.rect);
            j.key("clip").opt(node.clip, Json::rect);
            j.key("scroll_y").f32(node.scroll_y);
            if let Some(text) = &node.text {
                j.key("text").string(text);
            }
        });
    });
    j.raw("\n");
    j.out
}

fn tree_dump_json(snapshots: &[NodeSnapshot]) -> String {
    let mut j = Json::new();
    j.array(snapshots, |j, node| {
        j.object(|j| {
            j.key("id").u32(node.id.0);
            j.key("kind").string(node_kind_name(node.kind));
            j.key("parent").opt(node.parent.map(|parent| parent.0), Json::u32);
            j.key("children").array(&node.children, |j, child| {
                j.u32(child.0);
            });
            if let Some(text) = &node.text {
                j.key("text").string(text);
            }
            if let Some(placeholder) = &node.placeholder {
                j.key("placeholder").string(placeholder);
            }
            if let Some(src) = &node.src {
                j.key("src").string(src);
            }
            j.key("multiline").bool(node.multiline);
            j.key("scroll_y").f32(node.scroll_y);
            j.key("disabled").bool(node.disabled);
            j.key("events").array(&node.events, |j, (event, _)| {
                j.string(event_name(*event));
            });
            j.key("style");
            write_style_json(j, &node.style);
        });
    });
    j.raw("\n");
    j.out
}

fn commands_dump_json(cmds: &[DrawCmd]) -> String {
    let mut j = Json::new();
    j.array(cmds, write_command_json);
    j.raw("\n");
    j.out
}

fn write_command_json(j: &mut Json, cmd: &DrawCmd) {
    j.object(|j| match cmd {
        DrawCmd::Clear(color) => {
            j.key("type").string("Clear");
            j.key("color").color(*color);
        }
        DrawCmd::PushClip(rect) => {
            j.key("type").string("PushClip");
            j.key("rect").rect([rect.x, rect.y, rect.w, rect.h]);
        }
        DrawCmd::PushClipRounded { rect, radius } => {
            j.key("type").string("PushClipRounded");
            j.key("rect").rect([rect.x, rect.y, rect.w, rect.h]);
            j.key("radius").f32(*radius);
        }
        DrawCmd::PopClip => {
            j.key("type").string("PopClip");
        }
        DrawCmd::FillRect { rect, color, radius } => {
            j.key("type").string("FillRect");
            j.key("rect").rect([rect.x, rect.y, rect.w, rect.h]);
            j.key("color").color(*color);
            j.key("radius").f32(*radius);
        }
        DrawCmd::FillGradientRect { rect, start_color, end_color, angle_deg, radius } => {
            j.key("type").string("FillGradientRect");
            j.key("rect").rect([rect.x, rect.y, rect.w, rect.h]);
            j.key("start_color").color(*start_color);
            j.key("end_color").color(*end_color);
            j.key("angle_deg").f32(*angle_deg);
            j.key("radius").f32(*radius);
        }
        DrawCmd::StrokeRect { rect, color, width, radius } => {
            j.key("type").string("StrokeRect");
            j.key("rect").rect([rect.x, rect.y, rect.w, rect.h]);
            j.key("color").color(*color);
            j.key("width").f32(*width);
            j.key("radius").f32(*radius);
        }
        DrawCmd::BoxShadow { rect, offset_x, offset_y, blur, color, radius } => {
            j.key("type").string("BoxShadow");
            j.key("rect").rect([rect.x, rect.y, rect.w, rect.h]);
            j.key("offset_x").f32(*offset_x);
            j.key("offset_y").f32(*offset_y);
            j.key("blur").f32(*blur);
            j.key("color").color(*color);
            j.key("radius").f32(*radius);
        }
        DrawCmd::Image { rect, src, radius, object_fit, opacity } => {
            j.key("type").string("Image");
            j.key("rect").rect([rect.x, rect.y, rect.w, rect.h]);
            j.key("src").string(src);
            j.key("radius").f32(*radius);
            j.key("object_fit").string(object_fit_name(*object_fit));
            j.key("opacity").f32(*opacity);
        }
        DrawCmd::Text(run) => {
            j.key("type").string("Text");
            j.key("x").f32(run.x);
            j.key("y").f32(run.y);
            j.key("text").string(&run.text);
            j.key("font_size").f32(run.font_size);
            j.key("font_family").string(font_family_name(run.font_family));
            j.key("font_weight").string(font_weight_name(run.font_weight));
            j.key("color").color(run.color);
            j.key("max_width").opt(run.max_width, Json::f32);
            j.key("align").string(text_align_name(run.align));
        }
    });
}

fn font_family_name(value: FontFamily) -> &'static str {
    match value {
        FontFamily::SansSerif => "sans-serif",
        FontFamily::Monospace => "monospace",
    }
}

fn font_weight_name(value: FontWeight) -> &'static str {
    match value {
        FontWeight::Normal => "normal",
        FontWeight::Bold => "bold",
    }
}

fn object_fit_name(value: ObjectFit) -> &'static str {
    match value {
        ObjectFit::Cover => "cover",
        ObjectFit::Contain => "contain",
        ObjectFit::Fill => "fill",
    }
}

fn text_align_name(value: TextAlign) -> &'static str {
    match value {
        TextAlign::Start => "start",
        TextAlign::Center => "center",
        TextAlign::End => "end",
    }
}

#[cfg(feature = "vulkan")]
fn vulkan_label(info: &DeviceInfo) -> String {
    format!("vulkan ({}, {}.{}.{})", info.name, info.api_version.0, info.api_version.1, info.api_version.2)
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
            let mut fb =
                r.create_surface(SurfaceDesc { width: phys_w, height: phys_h, scale }).map_err(|e| e.to_string())?;
            r.submit(&mut fb, cmds).map_err(|e| e.to_string())?;
            Ok((r.name().to_string(), fb))
        }
        #[cfg(feature = "vulkan")]
        Backend::Vulkan => {
            let mut vk = VulkanContext::new(false).map_err(|e| e.to_string())?;
            let target =
                vk.create_offscreen(PhysicalSize { width: phys_w, height: phys_h }).map_err(|e| e.to_string())?;
            let scene = lower_display_list(cmds);
            let pixels = vk.render_offscreen(&target, &scene.as_frame(lw, lh)).map_err(|e| e.to_string())?;
            let label = vulkan_label(vk.device_info());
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
                println!("backend: {}", vulkan_label(vk.device_info()));
            }
            let target =
                vk.create_window_target(window.raw_handle(), window.physical_size()).map_err(|e| e.to_string())?;
            WindowRenderer::Vulkan { vk: Box::new(vk), target: Box::new(target) }
        }
        #[cfg(not(feature = "vulkan"))]
        Backend::Vulkan => return Err("vulkan backend disabled (rebuild with `--features vulkan`)".into()),
        Backend::Software => {
            if args.stats {
                println!("backend: software (native BGRA Win32 DIB + dirty rect, zero GPU driver)");
            }
            WindowRenderer::Software { renderer: SoftwareRenderer, fb: None, last_cmds: Vec::new() }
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
                    let ws = process_memory().map(|m| format!(", ws={} KiB", m.working_set / 1024)).unwrap_or_default();
                    println!(
                        "frame {frame_count}: {}x{} @ {}x ({} nodes, {count} {label}{ws})",
                        phys.width,
                        phys.height,
                        scale.as_f32(),
                        tree.node_count()
                    );
                }
                ControlFlow::Continue
            }
            WindowEvent::PointerButton { button: PointerButton::Primary, state: ButtonState::Pressed, x, y } => {
                let focus_before = tree.focused();
                let mut redraw = false;
                if let Some(HandlerDispatch { node, handler, result }) =
                    dispatch_pointer_down(&mut engine, &mut tree, x, y)
                {
                    match result {
                        Ok(changed) => redraw |= changed,
                        Err(err) => eprintln!("js pointerdown handler error: {err}"),
                    }
                    if tree.is_dirty() {
                        redraw = true;
                    }
                    if args.stats {
                        println!("pointerdown ({x:.1}, {y:.1}) -> node {}, handler {}", node.0, handler.0);
                    }
                }
                if let Some(HandlerDispatch { node, handler, result }) = dispatch_click(&mut engine, &mut tree, x, y) {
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
                    other => ("key", key_action(other).map_or(InputDispatch::None, |action| tree.dispatch_key(action))),
                };
                if let Err(err) = dispatch_key_down(&mut engine, &mut tree, key_label(key)) {
                    eprintln!("js keydown handler error: {err}");
                }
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
        wh.schedule_wakeup(engine.next_timer_delay().map(|d| d.as_millis().min(u32::MAX as u128) as u32));
        flow
    });
    if args.stats {
        println!("exited after {frame_count} rendered frames");
    }
    Ok(())
}

struct HandlerDispatch {
    node: NodeId,
    handler: HandlerId,
    result: Result<bool, String>,
}

fn dispatch_pointer_down(engine: &mut JsEngine, tree: &mut UiTree, x: f32, y: f32) -> Option<HandlerDispatch> {
    let (node, handler) = tree.dispatch_pointer_down(x, y)?;
    let result = engine.dispatch_handler_pointer(handler, x, y, tree).map_err(|e| e.to_string());
    Some(HandlerDispatch { node, handler, result })
}

fn dispatch_click(engine: &mut JsEngine, tree: &mut UiTree, x: f32, y: f32) -> Option<HandlerDispatch> {
    let (node, handler) = tree.dispatch_click(x, y)?;
    let result = engine.dispatch_handler(handler, tree).map_err(|e| e.to_string());
    Some(HandlerDispatch { node, handler, result })
}

fn dispatch_press(engine: &mut JsEngine, tree: &mut UiTree, x: f32, y: f32) -> Result<(), String> {
    if let Some(dispatch) = dispatch_pointer_down(engine, tree, x, y) {
        dispatch.result?;
    }
    if let Some(dispatch) = dispatch_click(engine, tree, x, y) {
        dispatch.result?;
    }
    Ok(())
}

fn dispatch_handler_arg(
    engine: &mut JsEngine,
    tree: &mut UiTree,
    handler: HandlerId,
    value: &str,
) -> Result<(), String> {
    engine.dispatch_handler_arg(handler, Some(value), tree).map_err(|e| e.to_string())?;
    Ok(())
}

fn dispatch_key_down(engine: &mut JsEngine, tree: &mut UiTree, label: &str) -> Result<(), String> {
    if let Some(kd) = tree.dispatch_key_down(label) {
        dispatch_handler_arg(engine, tree, kd.handler, &kd.key)?;
    }
    Ok(())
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
                dispatch_press(&mut engine, &mut tree, *cx, *cy)?;
                if tree.focused() != focus_before || tree.is_dirty() {
                    tree.layout(lw, lh);
                }
                actions_run += 1;
            }
            ScriptAction::Drag(x1, y1, x2, y2) => {
                dispatch_press(&mut engine, &mut tree, *x1, *y1)?;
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
                    dispatch_handler_arg(&mut engine, &mut tree, handler, &value)?;
                }
                tree.layout(lw, lh);
                actions_run += 1;
            }
            ScriptAction::Key(key) => {
                dispatch_key_down(&mut engine, &mut tree, key.label())?;
                if let InputDispatch::Callback { handler, value, .. } = tree.dispatch_key(*key) {
                    dispatch_handler_arg(&mut engine, &mut tree, handler, &value)?;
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

fn run_bench(args: &CliArgs) -> Result<(), String> {
    let mem_baseline = process_memory();
    let t_js = Instant::now();
    let (_engine, mut tree) = load_js_app(&args.path)?;
    let js_init_ms = t_js.elapsed();
    let mem_after_js = process_memory();

    let (lw, lh) = (args.width.unwrap_or(760.0), args.height.unwrap_or(480.0));
    let phys = PhysicalSize { width: lw.round() as u32, height: lh.round() as u32 };

    enum BenchTarget {
        Software {
            renderer: SoftwareRenderer,
            fb: Framebuffer,
        },
        #[cfg(feature = "vulkan")]
        Vulkan {
            vk: Box<VulkanContext>,
            target: OffscreenTarget,
        },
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
            let off = vk.create_offscreen(phys).map_err(|e| e.to_string())?;
            let label = vulkan_label(vk.device_info());
            (BenchTarget::Vulkan { vk: Box::new(vk), target: off }, label)
        }
        #[cfg(not(feature = "vulkan"))]
        Backend::Vulkan => return Err("vulkan backend disabled (rebuild with `--features vulkan`)".into()),
    };
    let init_ms = t_init.elapsed();
    let mem_after_backend = process_memory();

    let (mut layout_us, mut render_us, mut total_us) =
        (Vec::with_capacity(args.frames), Vec::with_capacity(args.frames), Vec::with_capacity(args.frames));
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
        let (min, med, max) =
            (samples[0] / 1000.0, samples[samples.len() / 2] / 1000.0, samples[samples.len() - 1] / 1000.0);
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
    let mut c = ProcessMemoryCounters { cb: std::mem::size_of::<ProcessMemoryCounters>() as u32, ..Default::default() };
    // SAFETY: `GetCurrentProcess` returns a pseudo-handle; `c` is a valid PROCESS_MEMORY_COUNTERS.
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    (ok != 0).then_some(MemInfo { working_set: c.working_set_size, peak_working_set: c.peak_working_set_size })
}

#[cfg(not(windows))]
fn process_memory() -> Option<MemInfo> {
    None
}
