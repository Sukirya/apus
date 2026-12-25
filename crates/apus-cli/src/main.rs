mod bench;
mod dump;
mod hmr;
mod window;

use std::process::ExitCode;

use apus_js::JsEngine;
use apus_runtime::{KeyAction, UiTree};

const USAGE: &str = "\
apus — Apus CLI

USAGE:
    apus dev <app.tsx> [--backend software|gpu] [--width <px>] [--height <px>] [--stats]
    apus run-js <app.js> [--backend software|gpu] [--width <px>] [--height <px>] [--stats]
    apus render-js <app.js> [--backend software|gpu] [--width <px>] [--height <px>] [--scale <f>] [--click <x,y>]... [--drag <x1,y1,x2,y2>]... [--wheel <x,y,dy>]... [--type <text>]... [--key <name>]... [--wait <ms>]... [--out <out.png>] [--dump-layout <path.json>] [--dump-commands <path.json>] [--dump-tree <path.json>] [--stats]
    apus bench <app.js> [--backend software|gpu] [--width <px>] [--height <px>] [--frames <n>]
    apus style-manifest
";

pub(crate) const CLEAR_COLOR: [u8; 4] = [236, 238, 242, 255];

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
pub(crate) enum Backend {
    Software,
    Gpu,
}

#[derive(Clone, Copy)]
enum Subcommand {
    Dev,
    RunJs,
    RenderJs,
    Bench,
}

pub(crate) enum ScriptAction {
    Click(f32, f32),
    Drag(f32, f32, f32, f32),
    Wheel(f32, f32, f32),
    Type(String),
    Key(KeyAction),
    Wait(u64),
}

pub(crate) struct CliArgs {
    cmd: Subcommand,
    pub path: String,
    pub backend: Backend,
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub scale: f32,
    pub actions: Vec<ScriptAction>,
    pub frames: usize,
    pub out: Option<String>,
    pub dump_layout: Option<String>,
    pub dump_commands: Option<String>,
    pub dump_tree: Option<String>,
    pub stats: bool,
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
        dump::print_style_manifest();
        std::process::exit(0);
    }
    let cmd = match raw_cmd.as_str() {
        "dev" => Subcommand::Dev,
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
                    "gpu" => Backend::Gpu,
                    other => return Err(format!("unknown backend `{other}` (expected software|gpu)")),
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
            "--type" => args.actions.push(ScriptAction::Type(it.next().ok_or("--type needs a value")?)),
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
            "--dump-layout" => args.dump_layout = Some(it.next().ok_or("--dump-layout needs a path")?),
            "--dump-commands" => args.dump_commands = Some(it.next().ok_or("--dump-commands needs a path")?),
            "--dump-tree" => args.dump_tree = Some(it.next().ok_or("--dump-tree needs a path")?),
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
        Subcommand::Dev => window::run_dev_window(&args),
        Subcommand::RunJs => window::run_js_window(&args),
        Subcommand::RenderJs => bench::run_render_js(&args),
        Subcommand::Bench => bench::run_bench(&args),
    }
}

pub(crate) fn load_js_app(path: &str) -> Result<(JsEngine, UiTree), String> {
    let src = std::fs::read_to_string(path).map_err(|e| format!("cannot read `{path}`: {e}"))?;
    let mut engine = JsEngine::new().map_err(|e| e.to_string())?;
    let mut tree = UiTree::new();
    engine.eval_module(path, &src, &mut tree).map_err(|e| e.to_string())?;
    Ok((engine, tree))
}
