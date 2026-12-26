mod bench;
mod dump;
mod selector;

use std::process::ExitCode;

use apus_app::{AppConfig, AppMode, Backend};
use apus_runtime::KeyAction;

const USAGE: &str = "\
apus — Apus CLI

USAGE:
    apus dev <app.tsx> [--backend software|gpu] [--width <px>] [--height <px>] [--stats]
    apus run-js <app.js> [--backend software|gpu] [--width <px>] [--height <px>] [--stats]
    apus render-js <app.js> [--backend software|gpu] [--width <px>] [--height <px>] [--scale <f>] [--click <x,y>]... [--click-on <selector>]... [--expect <selector>]... [--drag <x1,y1,x2,y2>]... [--wheel <x,y,dy>]... [--type <text>]... [--ime-preedit <text>]... [--ime-commit <text>]... [--ime-cancel]... [--key <name>]... [--wait <ms>]... [--advance <ms>]... [--out <out.png>] [--dump-layout <path.json>] [--dump-commands <path.json>] [--dump-tree <path.json>] [--stats]
    apus bench <app.js> [--backend software|gpu] [--width <px>] [--height <px>] [--frames <n>]
    apus style-manifest

    Selectors match one in-viewport node by text, role, aria-label or data-testid (key=value).
";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("error: {msg}");
            ExitCode::FAILURE
        }
    }
}

#[derive(Clone, Copy)]
enum Subcommand {
    Dev,
    RunJs,
    RenderJs,
    Bench,
}

pub(crate) enum ClickTarget {
    Point(f32, f32),
    Selector(String),
}

pub(crate) enum ScriptAction {
    Expect(String),
    Click(ClickTarget),
    Drag(f32, f32, f32, f32),
    Wheel(f32, f32, f32),
    Type(String),
    ImePreedit(String),
    ImeCommit(String),
    Key(KeyAction),
    Wait(u64),
    Advance(u32),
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

impl CliArgs {
    fn new(cmd: Subcommand) -> Self {
        Self {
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
        }
    }
}

fn need(it: &mut impl Iterator<Item = String>, flag: &str, shape: &str) -> Result<String, String> {
    it.next().ok_or_else(|| format!("--{flag} needs {shape}"))
}

fn parse_key(raw: &str) -> Result<KeyAction, String> {
    Ok(match raw.to_ascii_lowercase().as_str() {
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
        "select-all" => KeyAction::SelectAll,
        _ => return Err(format!("unknown --key `{raw}`")),
    })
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
    let mut args = CliArgs::new(cmd);

    while let Some(a) = it.next() {
        match a.as_str() {
            "--backend" => {
                args.backend = match need(&mut it, "backend", "a value")?.as_str() {
                    "software" => Backend::Software,
                    "gpu" => Backend::Gpu,
                    other => return Err(format!("unknown backend `{other}` (expected software|gpu)")),
                };
            }
            "--width" => args.width = Some(parse_pos(&need(&mut it, "width", "a value")?)?),
            "--height" => args.height = Some(parse_pos(&need(&mut it, "height", "a value")?)?),
            "--scale" => args.scale = parse_pos(&need(&mut it, "scale", "a value")?)?,
            "--click-on" | "--expect" => {
                if !matches!(args.cmd, Subcommand::RenderJs) {
                    return Err(format!("{a} requires render-js"));
                }
                let selector = need(&mut it, &a[2..], "a selector")?;
                args.actions.push(if a == "--expect" {
                    ScriptAction::Expect(selector)
                } else {
                    ScriptAction::Click(ClickTarget::Selector(selector))
                });
            }
            "--click" => {
                let raw = need(&mut it, "click", "x,y")?;
                let (xs, ys) = raw.split_once(',').ok_or_else(|| format!("invalid --click `{raw}`"))?;
                args.actions.push(ScriptAction::Click(ClickTarget::Point(parse_f32(xs)?, parse_f32(ys)?)));
            }
            "--drag" => {
                let raw = need(&mut it, "drag", "x1,y1,x2,y2")?;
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
                let raw = need(&mut it, "wheel", "x,y,dy")?;
                let p: Vec<&str> = raw.split(',').collect();
                if p.len() != 3 {
                    return Err(format!("invalid --wheel `{raw}` (expected x,y,dy)"));
                }
                args.actions.push(ScriptAction::Wheel(parse_f32(p[0])?, parse_f32(p[1])?, parse_f32(p[2])?));
            }
            "--type" => args.actions.push(ScriptAction::Type(need(&mut it, "type", "a value")?)),
            "--ime-preedit" | "--ime-commit" | "--ime-cancel" => {
                if !matches!(args.cmd, Subcommand::RenderJs) {
                    return Err(format!("{a} requires render-js"));
                }
                let text = if a == "--ime-cancel" { String::new() } else { need(&mut it, &a[2..], "text")? };
                args.actions.push(if a == "--ime-commit" {
                    ScriptAction::ImeCommit(text)
                } else {
                    ScriptAction::ImePreedit(text)
                });
            }
            "--key" => {
                let raw = need(&mut it, "key", "a name")?;
                args.actions.push(ScriptAction::Key(parse_key(&raw)?));
            }
            "--advance" => {
                let raw = need(&mut it, "advance", "milliseconds")?;
                let ms = raw.parse().map_err(|_| format!("invalid --advance {raw}"))?;
                args.actions.push(ScriptAction::Advance(ms));
            }
            "--wait" => {
                let raw = need(&mut it, "wait", "milliseconds")?;
                let ms = raw.parse::<u64>().map_err(|_| format!("invalid --wait `{raw}`"))?;
                args.actions.push(ScriptAction::Wait(ms));
            }
            "--frames" => {
                let raw = need(&mut it, "frames", "a value")?;
                args.frames = raw
                    .parse::<usize>()
                    .ok()
                    .filter(|&n| n > 0)
                    .ok_or_else(|| format!("invalid frame count `{raw}`"))?;
            }
            "--out" => args.out = Some(need(&mut it, "out", "a value")?),
            "--dump-layout" => args.dump_layout = Some(need(&mut it, "dump-layout", "a path")?),
            "--dump-commands" => args.dump_commands = Some(need(&mut it, "dump-commands", "a path")?),
            "--dump-tree" => args.dump_tree = Some(need(&mut it, "dump-tree", "a path")?),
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
    if args.actions.iter().any(|a| matches!(a, ScriptAction::Advance(_))) {
        if !matches!(args.cmd, Subcommand::RenderJs) {
            return Err("--advance is only supported by render-js".into());
        }
        if args.actions.iter().any(|a| matches!(a, ScriptAction::Wait(_))) {
            return Err("cannot mix --advance and --wait".into());
        }
    }
    let has_dump = args.dump_layout.is_some() || args.dump_commands.is_some() || args.dump_tree.is_some();
    if !matches!(args.cmd, Subcommand::RenderJs) && has_dump {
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
        Subcommand::Dev => apus_app::run(&AppConfig {
            path: args.path,
            mode: AppMode::Dev,
            backend: args.backend,
            width: args.width,
            height: args.height,
            stats: args.stats,
        }),
        Subcommand::RunJs => apus_app::run(&AppConfig {
            path: args.path,
            mode: AppMode::Module,
            backend: args.backend,
            width: args.width,
            height: args.height,
            stats: args.stats,
        }),
        Subcommand::RenderJs => bench::run_render_js(&args),
        Subcommand::Bench => bench::run_bench(&args),
    }
}
