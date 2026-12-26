#![cfg(any(test, target_os = "android"))]
use apus_gpu::{DrawCmd, PhysicalSize, Rect, ScaleFactor};
use apus_js::JsEngine;
use apus_render::{diff_display_list, DirtyRegion, Framebuffer, SoftwareRenderer};
use apus_runtime::{InputDispatch, KeyAction, NodeKind, UiTree};
use std::time::{Duration, Instant};

const CLEAR_COLOR: [u8; 4] = [236, 238, 242, 255];

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[cfg(target_os = "android")]
mod bridge;
#[cfg(test)]
mod tests;

struct App {
    engine: JsEngine,
    tree: UiTree,
    renderer: SoftwareRenderer,
    frame: Option<Framebuffer>,
    previous: Vec<DrawCmd>,
    tick: Option<Instant>,
}

impl App {
    fn new(source: &str) -> Result<Self> {
        let mut engine = JsEngine::new()?;
        let mut tree = UiTree::new();
        engine.eval_module("main.js", source, &mut tree)?;
        Ok(Self { engine, tree, renderer: SoftwareRenderer::new(), frame: None, previous: Vec::new(), tick: None })
    }

    fn pause(&mut self) {
        self.frame = None;
        self.tick = None;
        self.previous.clear();
        self.tree.dispatch_pointer_up();
    }

    fn tap(&mut self, x: f32, y: f32) -> Result<bool> {
        let Some(frame) = &self.frame else { return Ok(false) };
        let (x, y) = (x / frame.scale, y / frame.scale);
        let result = self.press(x, y);
        self.tree.dispatch_pointer_up();
        result?;
        Ok(self.tree.focused().and_then(|id| self.tree.node_snapshot(id)).is_some_and(|n| n.kind == NodeKind::Input))
    }

    fn press(&mut self, x: f32, y: f32) -> Result<()> {
        let (down, outside) = self.tree.dispatch_pointer_down_path(x, y);
        self.engine.dispatch_outside_targets(&outside, x, y, &mut self.tree)?;
        if let Some(path) = down {
            if self.engine.dispatch_pointer_event_path("pointerdown", &path, x, y, &mut self.tree)?.1 {
                return Ok(());
            }
        }
        if let Some(path) = self.tree.dispatch_click_path(x, y) {
            self.engine.dispatch_pointer_event_path("click", &path, x, y, &mut self.tree)?;
        }
        Ok(())
    }

    fn scroll(&mut self, x: f32, y: f32, delta: f32) {
        if let Some(frame) = &self.frame {
            let s = frame.scale;
            self.tree.dispatch_wheel(x / s, y / s, delta / s);
        }
    }

    fn edit(&mut self, action: i32, text: &str) -> Result<()> {
        let dispatch = match action {
            0 | 1 => self.tree.dispatch_ime(text, action == 1 && !text.is_empty()),
            2..=4 => {
                let key = match action {
                    2 => KeyAction::Backspace,
                    3 => KeyAction::Enter,
                    _ => KeyAction::Delete,
                };
                if let Some((path, label)) = self.tree.dispatch_key_down_path(key.label()) {
                    if self.engine.dispatch_key_event_path(&path, &label, &mut self.tree)?.1 {
                        return Ok(());
                    }
                }
                self.tree.dispatch_key(key)
            }
            _ => return Err("Unknown input action".into()),
        };
        if let InputDispatch::Callback { handler, value, .. } = dispatch {
            self.engine.dispatch_handler_arg(handler, Some(&value), &mut self.tree)?;
        }
        Ok(())
    }

    fn draw(&mut self, size: PhysicalSize, scale: ScaleFactor) -> Result<(Option<Duration>, bool)> {
        let (w, h) = (size.width, size.height);
        if w == 0
            || h == 0
            || !scale.0.is_finite()
            || !(0.5..=4.).contains(&scale.0)
            || u64::from(w) * u64::from(h) > 4_194_304
        {
            return Err("Invalid surface size or density".into());
        }
        let now = Instant::now();
        if let Some(prev) = self.tick.take() {
            self.tree.tick_animations((now - prev).as_secs_f32() * 1000.);
        }
        if let Err(err) = self.engine.poll_timers(&mut self.tree) {
            eprintln!("js async callback error: {err}");
        }
        let (lw, lh) = (scale.logical_width(size), scale.logical_height(size));
        for request in self.engine.take_desktop_requests() {
            let (code, value) = if request.method == "clientSize" {
                ("", format!("[{lw},{lh}]"))
            } else {
                ("UNSUPPORTED", request.method)
            };
            if let Err(err) = self.engine.complete_desktop(request.id, code, Some(value), &mut self.tree) {
                eprintln!("desktop callback error: {err}");
            }
        }
        let pending = self.engine.advance_layout(&mut self.tree, lw, lh).unwrap_or_else(|err| {
            eprintln!("js observer error: {err}");
            self.tree.has_pending_observers()
        });
        let commands = self.tree.build_display_list(CLEAR_COLOR);
        let dirty = if self.frame.as_ref().is_some_and(|b| (b.width, b.height, b.scale) == (w, h, scale.0)) {
            diff_display_list(&self.previous, &commands, Rect { x: 0., y: 0., w: lw, h: lh })
        } else {
            self.frame = Some(Framebuffer::with_scale(w, h, scale.0));
            DirtyRegion::Full
        };
        let repaint = dirty != DirtyRegion::None;
        if repaint {
            let clip = if let DirtyRegion::Rect(r) = dirty { Some(r) } else { None };
            self.renderer.submit_clipped(self.frame.as_mut().unwrap(), &commands, clip)?;
        }
        self.previous = commands;
        let delay = self.engine.next_timer_delay();
        let next = if pending || self.tree.has_active_animations() {
            self.tick = Some(now);
            Some(Duration::ZERO)
        } else if self.engine.has_pending_net() {
            Some(delay.unwrap_or(Duration::MAX).min(Duration::from_millis(50)))
        } else {
            delay
        };
        Ok((next, repaint))
    }
}
