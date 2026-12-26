use apus_gpu::{Renderer, SurfaceDesc};
use apus_js::{DesktopRequest, JsEngine};
use apus_render::{encode_png, SoftwareRenderer};
use apus_runtime::UiTree;

use crate::{load_embedded, storage::Reply, window, AppConfig, AppMode, CLEAR_COLOR};

type Handler<'a> = dyn FnMut(&str, &str) -> Result<String, String> + 'a;
pub(crate) type Commands<'a> = Option<Box<Handler<'a>>>;

/// A bundled JavaScript application with an optional Rust command handler.
pub struct App<'a> {
    source: &'a str,
    commands: Commands<'a>,
}

impl<'a> App<'a> {
    pub fn new(source: &'a str) -> Self {
        Self { source, commands: None }
    }

    /// Handles invoke requests on the host thread. Payload and response are passed through unchanged.
    pub fn on_command(mut self, handler: impl FnMut(&str, &str) -> Result<String, String> + 'a) -> Self {
        self.commands = Some(Box::new(handler));
        self
    }

    pub fn run(self) -> Result<(), String> {
        window::run_bundle(self.source, self.commands)
    }

    /// Watches the TSX entry in place of the bundle, retaining command state across reloads.
    pub fn dev(self, entry: &str) -> Result<(), String> {
        window::run_dev(&AppConfig::new(entry, AppMode::Dev), self.commands)
    }

    pub fn check(self) -> Result<(), String> {
        self.initialize(720, 320).map(|_| ())
    }

    pub fn preview(self, width: u32, height: u32) -> Result<Vec<u8>, String> {
        width.checked_mul(4).and_then(|row| (row + 1).checked_mul(height)).ok_or("preview is too large")?;
        let mut renderer = SoftwareRenderer::new();
        let mut fb = renderer.create_surface(SurfaceDesc { width, height, scale: 1.0 }).map_err(|e| e.to_string())?;
        let tree = self.initialize(width, height)?;
        renderer.submit(&mut fb, &tree.build_display_list(CLEAR_COLOR)).map_err(|e| e.to_string())?;
        Ok(encode_png(&fb))
    }

    fn initialize(mut self, width: u32, height: u32) -> Result<UiTree, String> {
        let (mut engine, mut tree) = load_embedded(self.source)?;
        for _ in 0..64 {
            let pending = engine.advance_layout(&mut tree, width as f32, height as f32).map_err(|e| e.to_string())?;
            let requests = engine.take_desktop_requests();
            if requests.is_empty() && !pending {
                tree.root().ok_or("app.js did not mount a UI root")?;
                return Ok(tree);
            }
            for request in requests {
                let reply = dispatch(&mut self.commands, &request, || Err(("UNSUPPORTED", request.method.clone())));
                complete(&mut engine, &mut tree, request.id, reply)?;
            }
        }
        Err("app.js initialization did not stabilize within 64 rounds".into())
    }
}

pub(crate) fn dispatch(
    commands: &mut Commands<'_>,
    request: &DesktopRequest,
    platform: impl FnOnce() -> Reply,
) -> Reply {
    if request.method != "invoke" {
        return platform();
    }
    let handler = commands.as_mut().ok_or_else(|| ("UNSUPPORTED", "invoke".into()))?;
    handler(&request.argument, &request.extra).map(Some).map_err(|detail| ("COMMAND_ERROR", detail))
}

pub(crate) fn complete(engine: &mut JsEngine, tree: &mut UiTree, id: u32, reply: Reply) -> Result<bool, String> {
    let (code, value) = match reply {
        Ok(value) => ("", value),
        Err((code, detail)) => (code, Some(detail)),
    };
    engine.complete_desktop(id, code, value, tree).map_err(|e| e.to_string())
}
