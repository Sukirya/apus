#[cfg(windows)]
mod accessibility;
mod app;
mod dispatch;
mod hmr;
mod storage;
mod window;

pub use app::App;
use apus_js::JsEngine;
use apus_runtime::UiTree;

pub use dispatch::{
    dispatch_boundaries, dispatch_click, dispatch_handler_arg, dispatch_key_down, dispatch_pointer_down,
    dispatch_press, drain_observer_events, handle_input_dispatch, key_action, key_label, HandlerDispatch,
};
pub use hmr::{append_error_overlay, dev_output_path, parse_watch_event, DevOverlay, DevWatcher, HmrEvent};
pub use window::{process_memory, run_dev_window, run_embedded, run_window, run_window_loop, MemInfo};

pub const CLEAR_COLOR: [u8; 4] = [236, 238, 242, 255];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    Software,
    Gpu,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppMode {
    Module,
    Dev,
}

#[derive(Clone, Debug)]
pub struct AppConfig {
    pub path: String,
    pub mode: AppMode,
    pub backend: Backend,
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub stats: bool,
}

impl AppConfig {
    pub fn new(path: impl Into<String>, mode: AppMode) -> Self {
        Self { path: path.into(), mode, backend: Backend::Software, width: None, height: None, stats: false }
    }
}

/// Creates the window and drives the event loop until close. `AppMode::Dev` spawns the TSX watcher and
/// hot-reloads the module; `AppMode::Module` evaluates the compiled JS module once.
pub fn run(config: &AppConfig) -> Result<(), String> {
    match config.mode {
        AppMode::Module => run_window(config),
        AppMode::Dev => run_dev_window(config),
    }
}

fn load_embedded(source: &str) -> Result<(JsEngine, UiTree), String> {
    load_source("app.js", source, JsEngine::new().map_err(|e| e.to_string())?)
}

/// Evaluates the bundled module without opening a window and requires a mounted UI.
pub fn check_embedded(source: &str) -> Result<(), String> {
    App::new(source).check()
}

pub fn load_js_app(path: &str) -> Result<(JsEngine, UiTree), String> {
    load_with_engine(path, JsEngine::new().map_err(|e| e.to_string())?)
}

pub fn load_with_engine(path: &str, engine: JsEngine) -> Result<(JsEngine, UiTree), String> {
    let src = std::fs::read_to_string(path).map_err(|e| format!("cannot read `{path}`: {e}"))?;
    load_source(path, &src, engine)
}

fn load_source(name: &str, src: &str, mut engine: JsEngine) -> Result<(JsEngine, UiTree), String> {
    let mut tree = UiTree::new();
    engine.eval_module(name, src, &mut tree).map_err(|e| e.to_string())?;
    Ok((engine, tree))
}
