mod net;
mod ops;

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use apus_runtime::{
    EventPath, EventTarget, FocusEvent, HandlerId, NodeMeasure, ResizeEvent, RuntimeError, ScrollEvent, TreeOp, UiTree,
};
use rquickjs::loader::{Loader, Resolver};
use rquickjs::{Array, CatchResultExt, Context, Ctx, Function, Module, Object, Runtime};

pub use net::WakeFn;
use net::{HttpRequest, NetEvent, WsCommand, WsRequest};

const APUS_RUNTIME_JS: &str = include_str!("../../../packages/apus-runtime/src/runtime.js");

fn init_err(e: impl fmt::Display) -> JsError {
    JsError::Init(e.to_string())
}

fn eval_err(e: impl fmt::Display) -> JsError {
    JsError::Eval(e.to_string())
}

fn set_fn<'js, P, F>(ctx: &Ctx<'js>, target: &Object<'js>, name: &str, f: F) -> rquickjs::Result<()>
where
    F: rquickjs::function::IntoJsFunc<'js, P> + 'js,
{
    target.set(name, Function::new(ctx.clone(), f)?)
}

#[derive(Debug)]
pub enum JsError {
    Init(String),
    Eval(String),
    HostBridge(String),
    Runtime(RuntimeError),
}

impl fmt::Display for JsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            JsError::Init(msg) => write!(f, "js init failed: {msg}"),
            JsError::Eval(msg) => write!(f, "js eval failed: {msg}"),
            JsError::HostBridge(msg) => write!(f, "js host bridge error: {msg}"),
            JsError::Runtime(err) => write!(f, "runtime error: {err}"),
        }
    }
}

impl std::error::Error for JsError {}

impl From<RuntimeError> for JsError {
    fn from(err: RuntimeError) -> Self {
        JsError::Runtime(err)
    }
}

struct BuiltinResolver;

impl Resolver for BuiltinResolver {
    fn resolve<'js>(&mut self, _ctx: &Ctx<'js>, _base: &str, name: &str) -> rquickjs::Result<String> {
        if name == "@apus/runtime" {
            Ok(name.to_string())
        } else {
            Err(rquickjs::Error::new_resolving(_base, name))
        }
    }
}

struct BuiltinLoader;

impl Loader for BuiltinLoader {
    fn load<'js>(&mut self, ctx: &Ctx<'js>, name: &str) -> rquickjs::Result<Module<'js>> {
        if name == "@apus/runtime" {
            Module::declare(ctx.clone(), name, APUS_RUNTIME_JS)
        } else {
            Err(rquickjs::Error::new_loading(name))
        }
    }
}

#[derive(Clone, Copy)]
struct TimerEntry {
    id: u32,
    due: Instant,
    interval: Option<Duration>,
}

struct WsConn {
    cancel: Arc<AtomicBool>,
    commands: Sender<WsCommand>,
}

struct NetBridge {
    tx: Sender<NetEvent>,
    rx: Receiver<NetEvent>,
    cancels: HashMap<u32, Arc<AtomicBool>>,
    ws: HashMap<u32, WsConn>,
    wake: Option<WakeFn>,
}

pub struct JsEngine {
    runtime: Runtime,
    context: Context,
    pending_ops: Rc<RefCell<Vec<TreeOp>>>,
    last_bridge_error: Rc<RefCell<Option<String>>>,
    timers: Rc<RefCell<Vec<TimerEntry>>>,
    net: Rc<RefCell<NetBridge>>,
    copied_text: Rc<RefCell<Option<String>>>,
    layout_metrics: Rc<RefCell<HashMap<u32, NodeMeasure>>>,
}

impl JsEngine {
    pub fn new() -> Result<Self, JsError> {
        let runtime = Runtime::new().map_err(init_err)?;
        runtime.set_gc_threshold(256 * 1024);
        runtime.set_loader(BuiltinResolver, BuiltinLoader);
        let context = Context::full(&runtime).map_err(init_err)?;

        let pending_ops: Rc<RefCell<Vec<TreeOp>>> = Rc::new(RefCell::new(Vec::new()));
        let last_bridge_error: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let timers: Rc<RefCell<Vec<TimerEntry>>> = Rc::new(RefCell::new(Vec::new()));
        let copied_text: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let layout_metrics: Rc<RefCell<HashMap<u32, NodeMeasure>>> = Rc::new(RefCell::new(HashMap::new()));
        let (tx, rx) = mpsc::channel();
        let net: Rc<RefCell<NetBridge>> =
            Rc::new(RefCell::new(NetBridge { tx, rx, cancels: HashMap::new(), ws: HashMap::new(), wake: None }));
        let epoch = Instant::now();

        let ops_ref = Rc::clone(&pending_ops);
        let err_ref = Rc::clone(&last_bridge_error);
        let timers_set = Rc::clone(&timers);
        let timers_clear = Rc::clone(&timers);
        let net_start = Rc::clone(&net);
        let net_abort = Rc::clone(&net);
        let net_ws_start = Rc::clone(&net);
        let net_ws_send = Rc::clone(&net);
        let net_ws_close = Rc::clone(&net);
        let copied_ref = Rc::clone(&copied_text);
        let metrics_ref = Rc::clone(&layout_metrics);
        context
            .with(|ctx| -> rquickjs::Result<()> {
                let globals = ctx.globals();
                set_fn(&ctx, &globals, "__apus_commit", move |arr: Array<'_>| match ops::parse_ops_array(&arr) {
                    Ok(parsed) => ops_ref.borrow_mut().extend(parsed),
                    Err(msg) => *err_ref.borrow_mut() = Some(msg),
                })?;

                set_fn(&ctx, &globals, "__apus_timer_set", move |id: u32, delay_ms: f64, repeat: bool| {
                    let ms = if delay_ms.is_finite() && delay_ms > 0.0 { delay_ms.min(86_400_000.0) } else { 0.0 };
                    let dur = Duration::from_secs_f64(ms * 0.001);
                    let mut list = timers_set.borrow_mut();
                    list.retain(|t| t.id != id);
                    list.push(TimerEntry {
                        id,
                        due: Instant::now() + dur,
                        interval: repeat.then_some(dur.max(Duration::from_millis(1))),
                    });
                })?;

                set_fn(&ctx, &globals, "__apus_timer_clear", move |id: u32| {
                    timers_clear.borrow_mut().retain(|t| t.id != id);
                })?;

                set_fn(&ctx, &globals, "__apus_http_start", move |opts: Object<'_>| {
                    let id: u32 = opts.get("id").unwrap_or(0);
                    let method: String = opts.get("method").unwrap_or_else(|_| "GET".into());
                    let url: String = opts.get("url").unwrap_or_default();
                    let body: Option<String> = opts.get("body").ok();
                    let stream: bool = opts.get("stream").unwrap_or(false);
                    let mut headers = Vec::new();
                    if let Ok(hdr_arr) = opts.get::<_, Array<'_>>("headers") {
                        for pair in hdr_arr.iter::<Array<'_>>().flatten() {
                            if let (Ok(k), Ok(v)) = (pair.get::<String>(0), pair.get::<String>(1)) {
                                headers.push((k, v));
                            }
                        }
                    }
                    let cancel = Arc::new(AtomicBool::new(false));
                    let (tx, wake) = {
                        let mut nb = net_start.borrow_mut();
                        nb.cancels.insert(id, Arc::clone(&cancel));
                        (nb.tx.clone(), nb.wake.clone())
                    };
                    net::spawn_http(HttpRequest { id, method, url, headers, body, stream }, cancel, tx, wake);
                })?;

                set_fn(&ctx, &globals, "__apus_http_abort", move |id: u32| {
                    if let Some(flag) = net_abort.borrow_mut().cancels.remove(&id) {
                        flag.store(true, Ordering::Relaxed);
                    }
                })?;

                set_fn(&ctx, &globals, "__apus_ws_start", move |opts: Object<'_>| {
                    let id: u32 = opts.get("id").unwrap_or(0);
                    let url: String = opts.get("url").unwrap_or_default();
                    let cancel = Arc::new(AtomicBool::new(false));
                    let (cmd_tx, cmd_rx) = mpsc::channel();
                    let (tx, wake) = {
                        let mut nb = net_ws_start.borrow_mut();
                        if let Some(old) = nb.ws.insert(id, WsConn { cancel: Arc::clone(&cancel), commands: cmd_tx }) {
                            old.cancel.store(true, Ordering::Relaxed);
                        }
                        (nb.tx.clone(), nb.wake.clone())
                    };
                    net::spawn_ws(WsRequest { id, url }, cancel, cmd_rx, tx, wake);
                })?;

                set_fn(&ctx, &globals, "__apus_ws_send", move |id: u32, text: String| {
                    let nb = net_ws_send.borrow();
                    if let Some(conn) = nb.ws.get(&id) {
                        let _ = conn.commands.send(WsCommand::Text(text));
                    }
                })?;

                set_fn(
                    &ctx,
                    &globals,
                    "__apus_ws_close",
                    move |id: u32, code: Option<u16>, reason: Option<String>| {
                        let nb = net_ws_close.borrow();
                        if let Some(conn) = nb.ws.get(&id) {
                            let _ = conn.commands.send(WsCommand::Close {
                                code: code.unwrap_or(1000),
                                reason: reason.unwrap_or_default(),
                            });
                        }
                    },
                )?;

                set_fn(&ctx, &globals, "__apus_copy_text", move |text: String| {
                    *copied_ref.borrow_mut() = Some(text);
                })?;

                set_fn(&ctx, &globals, "__apus_measure", move |id: u32| -> Option<Vec<f32>> {
                    let &m = metrics_ref.borrow().get(&id)?;
                    Some(vec![m.x, m.y, m.width, m.height, m.scroll_y, m.scroll_height])
                })?;

                let console = Object::new(ctx.clone())?;
                set_fn(&ctx, &console, "log", |msg: String| println!("[js] {msg}"))?;
                set_fn(&ctx, &console, "warn", |msg: String| eprintln!("[js warn] {msg}"))?;
                set_fn(&ctx, &console, "error", |msg: String| eprintln!("[js error] {msg}"))?;
                globals.set("console", console)?;

                let perf = Object::new(ctx.clone())?;
                set_fn(&ctx, &perf, "now", move || epoch.elapsed().as_secs_f64() * 1000.0)?;
                globals.set("performance", perf)?;

                Ok(())
            })
            .map_err(init_err)?;

        Ok(Self { runtime, context, pending_ops, last_bridge_error, timers, net, copied_text, layout_metrics })
    }

    pub fn sync_layout_metrics(&self, tree: &UiTree) {
        let mut map = self.layout_metrics.borrow_mut();
        map.clear();
        for (id, m) in tree.all_measures() {
            map.insert(id.0, m);
        }
    }

    pub fn set_waker(&mut self, wake: WakeFn) {
        self.net.borrow_mut().wake = Some(wake);
    }

    pub fn take_copied_text(&self) -> Option<String> {
        self.copied_text.borrow_mut().take()
    }

    pub fn has_pending_net(&self) -> bool {
        let nb = self.net.borrow();
        !nb.cancels.is_empty() || !nb.ws.is_empty()
    }

    fn drain_jobs(&self) -> Result<(), JsError> {
        while self.runtime.is_job_pending() {
            match self.runtime.execute_pending_job() {
                Ok(true) => {}
                Ok(false) => break,
                Err(e) => return Err(JsError::Eval(e.to_string())),
            }
        }
        Ok(())
    }

    pub fn eval_module(&mut self, name: &str, source: &str, tree: &mut UiTree) -> Result<bool, JsError> {
        self.last_bridge_error.borrow_mut().take();
        self.context.with(|ctx| -> Result<(), JsError> {
            let module = Module::declare(ctx.clone(), name, source).catch(&ctx).map_err(eval_err)?;
            let (_mod, promise) = module.eval().catch(&ctx).map_err(eval_err)?;
            promise.finish::<()>().catch(&ctx).map_err(eval_err)?;
            Ok(())
        })?;
        self.drain_jobs()?;
        self.runtime.run_gc();
        self.flush_to_tree(tree)
    }

    pub fn reload_module(&mut self, name: &str, source: &str, tree: &mut UiTree) -> Result<bool, JsError> {
        self.last_bridge_error.borrow_mut().take();
        self.pending_ops.borrow_mut().clear();
        let eval_result = self.context.with(|ctx| -> Result<(), JsError> {
            let prepare = global_fn(&ctx, "__apus_hmr_prepare")?;
            prepare.call::<_, ()>(()).catch(&ctx).map_err(eval_err)?;
            let module = Module::declare(ctx.clone(), name, source).catch(&ctx).map_err(eval_err)?;
            let (_mod, promise) = module.eval().catch(&ctx).map_err(eval_err)?;
            promise.finish::<()>().catch(&ctx).map_err(eval_err)?;
            Ok(())
        });
        if let Err(err) = eval_result {
            self.pending_ops.borrow_mut().clear();
            let _ = self.context.with(|ctx| -> Result<(), JsError> {
                if let Ok(rollback) = global_fn(&ctx, "__apus_hmr_rollback") {
                    let _ = rollback.call::<_, ()>(());
                }
                Ok(())
            });
            return Err(err);
        }
        if let Err(err) = self.drain_jobs() {
            self.pending_ops.borrow_mut().clear();
            let _ = self.context.with(|ctx| -> Result<(), JsError> {
                if let Ok(rollback) = global_fn(&ctx, "__apus_hmr_rollback") {
                    let _ = rollback.call::<_, ()>(());
                }
                Ok(())
            });
            return Err(err);
        }
        self.runtime.run_gc();
        self.flush_to_tree(tree)
    }

    pub fn dispatch_handler(&mut self, handler: HandlerId, tree: &mut UiTree) -> Result<bool, JsError> {
        self.dispatch_handler_arg(handler, None, tree)
    }

    pub fn dispatch_handler_arg(
        &mut self,
        handler: HandlerId,
        arg: Option<&str>,
        tree: &mut UiTree,
    ) -> Result<bool, JsError> {
        self.last_bridge_error.borrow_mut().take();
        self.context.with(|ctx| -> Result<(), JsError> {
            let dispatch = global_fn(&ctx, "__apus_dispatch")?;
            match arg {
                Some(s) => dispatch.call::<_, ()>((handler.0, s)),
                None => dispatch.call::<_, ()>((handler.0,)),
            }
            .catch(&ctx)
            .map_err(eval_err)?;
            Ok(())
        })?;
        self.drain_jobs()?;
        self.flush_to_tree(tree)
    }

    pub fn dispatch_handler_pointer(
        &mut self,
        handler: HandlerId,
        x: f32,
        y: f32,
        tree: &mut UiTree,
    ) -> Result<bool, JsError> {
        self.last_bridge_error.borrow_mut().take();
        self.context.with(|ctx| -> Result<(), JsError> {
            let dispatch = global_fn(&ctx, "__apus_dispatch")?;
            let arg = Object::new(ctx.clone()).map_err(eval_err)?;
            arg.set("x", x).map_err(eval_err)?;
            arg.set("y", y).map_err(eval_err)?;
            dispatch.call::<_, ()>((handler.0, arg)).catch(&ctx).map_err(eval_err)?;
            Ok(())
        })?;
        self.drain_jobs()?;
        self.flush_to_tree(tree)
    }

    pub fn dispatch_pointer_event_path(
        &mut self,
        event_type: &str,
        path: &EventPath,
        x: f32,
        y: f32,
        tree: &mut UiTree,
    ) -> Result<(bool, bool), JsError> {
        self.last_bridge_error.borrow_mut().take();
        let prevented = self.context.with(|ctx| -> Result<bool, JsError> {
            let dispatch = global_fn(&ctx, "__apus_dispatch_event")?;
            let listeners = build_listeners_array(&ctx, &path.listeners)?;
            let payload = Object::new(ctx.clone()).map_err(eval_err)?;
            payload.set("x", x).map_err(eval_err)?;
            payload.set("y", y).map_err(eval_err)?;
            dispatch.call::<_, bool>((event_type, path.target.0, listeners, payload)).catch(&ctx).map_err(eval_err)
        })?;
        self.drain_jobs()?;
        let changed = self.flush_to_tree(tree)?;
        Ok((changed, prevented))
    }

    pub fn dispatch_outside_targets(
        &mut self,
        targets: &[EventTarget],
        x: f32,
        y: f32,
        tree: &mut UiTree,
    ) -> Result<bool, JsError> {
        if targets.is_empty() {
            return Ok(false);
        }
        self.last_bridge_error.borrow_mut().take();
        self.context.with(|ctx| -> Result<(), JsError> {
            let dispatch = global_fn(&ctx, "__apus_dispatch_event")?;
            for target in targets {
                let listeners = build_listeners_array(&ctx, &[*target])?;
                let payload = Object::new(ctx.clone()).map_err(eval_err)?;
                payload.set("x", x).map_err(eval_err)?;
                payload.set("y", y).map_err(eval_err)?;
                let _: bool = dispatch
                    .call(("pointerdownoutside", target.node.0, listeners, payload))
                    .catch(&ctx)
                    .map_err(eval_err)?;
            }
            Ok(())
        })?;
        self.drain_jobs()?;
        self.flush_to_tree(tree)
    }

    pub fn dispatch_key_event_path(
        &mut self,
        path: &EventPath,
        key: &str,
        tree: &mut UiTree,
    ) -> Result<(bool, bool), JsError> {
        self.last_bridge_error.borrow_mut().take();
        let prevented = self.context.with(|ctx| -> Result<bool, JsError> {
            let dispatch = global_fn(&ctx, "__apus_dispatch_event")?;
            let listeners = build_listeners_array(&ctx, &path.listeners)?;
            let payload = Object::new(ctx.clone()).map_err(eval_err)?;
            payload.set("key", key).map_err(eval_err)?;
            dispatch.call::<_, bool>(("keydown", path.target.0, listeners, payload)).catch(&ctx).map_err(eval_err)
        })?;
        self.drain_jobs()?;
        let changed = self.flush_to_tree(tree)?;
        Ok((changed, prevented))
    }

    pub fn dispatch_focus_events(&mut self, events: &[FocusEvent], tree: &mut UiTree) -> Result<bool, JsError> {
        if events.is_empty() {
            return Ok(false);
        }
        self.last_bridge_error.borrow_mut().take();
        self.context.with(|ctx| -> Result<(), JsError> {
            let dispatch = global_fn(&ctx, "__apus_dispatch")?;
            for ev in events {
                let handler = match *ev {
                    FocusEvent::Focus { handler, .. } | FocusEvent::Blur { handler, .. } => handler,
                };
                dispatch.call::<_, ()>((handler.0,)).catch(&ctx).map_err(eval_err)?;
            }
            Ok(())
        })?;
        self.drain_jobs()?;
        self.flush_to_tree(tree)
    }

    pub fn dispatch_scroll_events(&mut self, events: &[ScrollEvent], tree: &mut UiTree) -> Result<bool, JsError> {
        if events.is_empty() {
            return Ok(false);
        }
        self.last_bridge_error.borrow_mut().take();
        self.context.with(|ctx| -> Result<(), JsError> {
            let dispatch = global_fn(&ctx, "__apus_dispatch")?;
            for ev in events {
                let obj = Object::new(ctx.clone()).map_err(eval_err)?;
                obj.set("scrollY", ev.scroll_y).map_err(eval_err)?;
                obj.set("scrollHeight", ev.scroll_height).map_err(eval_err)?;
                obj.set("viewportHeight", ev.viewport_height).map_err(eval_err)?;
                dispatch.call::<_, ()>((ev.handler.0, obj)).catch(&ctx).map_err(eval_err)?;
            }
            Ok(())
        })?;
        self.drain_jobs()?;
        self.flush_to_tree(tree)
    }

    pub fn dispatch_resize_events(&mut self, events: &[ResizeEvent], tree: &mut UiTree) -> Result<bool, JsError> {
        if events.is_empty() {
            return Ok(false);
        }
        self.last_bridge_error.borrow_mut().take();
        self.context.with(|ctx| -> Result<(), JsError> {
            let dispatch = global_fn(&ctx, "__apus_dispatch")?;
            for ev in events {
                let obj = Object::new(ctx.clone()).map_err(eval_err)?;
                obj.set("width", ev.width).map_err(eval_err)?;
                obj.set("height", ev.height).map_err(eval_err)?;
                dispatch.call::<_, ()>((ev.handler.0, obj)).catch(&ctx).map_err(eval_err)?;
            }
            Ok(())
        })?;
        self.drain_jobs()?;
        self.flush_to_tree(tree)
    }

    pub fn next_timer_delay(&self) -> Option<Duration> {
        let now = Instant::now();
        self.timers.borrow().iter().map(|t| t.due.saturating_duration_since(now)).min()
    }

    pub fn poll_timers(&mut self, tree: &mut UiTree) -> Result<bool, JsError> {
        let now = Instant::now();
        let mut due: Vec<(u32, bool)> = Vec::new();
        {
            let mut list = self.timers.borrow_mut();
            let mut i = 0;
            while i < list.len() {
                if list[i].due <= now {
                    let entry = list[i];
                    if let Some(iv) = entry.interval {
                        list[i].due = now + iv;
                        due.push((entry.id, true));
                        i += 1;
                    } else {
                        list.swap_remove(i);
                        due.push((entry.id, false));
                    }
                } else {
                    i += 1;
                }
            }
        }
        let mut net_events = Vec::new();
        {
            let mut nb = self.net.borrow_mut();
            while let Ok(ev) = nb.rx.try_recv() {
                match &ev {
                    NetEvent::Done { id } | NetEvent::Error { id, .. } => {
                        nb.cancels.remove(id);
                    }
                    NetEvent::WsClose { id, .. } | NetEvent::WsError { id, .. } => {
                        nb.ws.remove(id);
                    }
                    NetEvent::Head { .. }
                    | NetEvent::Chunk { .. }
                    | NetEvent::WsOpen { .. }
                    | NetEvent::WsText { .. } => {}
                }
                net_events.push(ev);
            }
        }
        if due.is_empty() && net_events.is_empty() {
            return Ok(false);
        }
        self.last_bridge_error.borrow_mut().take();
        self.context.with(|ctx| -> Result<(), JsError> {
            if !due.is_empty() {
                let fire = global_fn(&ctx, "__apus_timer_fire")?;
                for (id, repeating) in due {
                    fire.call::<_, ()>((id, repeating)).catch(&ctx).map_err(eval_err)?;
                }
            }
            if !net_events.is_empty() {
                for ev in net_events {
                    let (obj, is_ws) = net_event_object(&ctx, ev)?;
                    let handler_name = if is_ws { "__apus_ws_event" } else { "__apus_http_event" };
                    let handler = global_fn(&ctx, handler_name)?;
                    handler.call::<_, ()>((obj,)).catch(&ctx).map_err(eval_err)?;
                }
            }
            Ok(())
        })?;
        self.drain_jobs()?;
        self.flush_to_tree(tree)
    }

    fn flush_to_tree(&mut self, tree: &mut UiTree) -> Result<bool, JsError> {
        if let Some(msg) = self.last_bridge_error.borrow_mut().take() {
            self.pending_ops.borrow_mut().clear();
            return Err(JsError::HostBridge(msg));
        }
        let ops: Vec<TreeOp> = self.pending_ops.borrow_mut().drain(..).collect();
        if ops.is_empty() {
            return Ok(false);
        }
        Ok(tree.apply_batch(&ops)?)
    }
}

fn global_fn<'js>(ctx: &Ctx<'js>, name: &str) -> Result<Function<'js>, JsError> {
    ctx.globals().get(name).map_err(|e| JsError::Eval(format!("missing {name}: {e}")))
}

pub(crate) fn get_field<'js, T: rquickjs::FromJs<'js>>(obj: &Object<'js>, op: &str, name: &str) -> Result<T, String> {
    obj.get(name).map_err(|e| format!("{op}.{name}: {e}"))
}

fn net_event_object<'js>(ctx: &Ctx<'js>, ev: NetEvent) -> Result<(Object<'js>, bool), JsError> {
    let object = || Object::new(ctx.clone()).map_err(|e| JsError::Eval(e.to_string()));
    let obj = object()?;
    let is_ws = match ev {
        NetEvent::Head { id, status, headers } => {
            let hdrs = object()?;
            for (k, v) in headers {
                let _ = hdrs.set(k, v);
            }
            let _ = obj.set("type", "head");
            let _ = obj.set("id", id);
            let _ = obj.set("status", status);
            let _ = obj.set("headers", hdrs);
            false
        }
        NetEvent::Chunk { id, data } => {
            let _ = obj.set("type", "chunk");
            let _ = obj.set("id", id);
            let _ = obj.set("data", data);
            false
        }
        NetEvent::Done { id } => {
            let _ = obj.set("type", "done");
            let _ = obj.set("id", id);
            false
        }
        NetEvent::Error { id, message } => {
            let _ = obj.set("type", "error");
            let _ = obj.set("id", id);
            let _ = obj.set("message", message);
            false
        }
        NetEvent::WsOpen { id } => {
            let _ = obj.set("type", "open");
            let _ = obj.set("id", id);
            true
        }
        NetEvent::WsText { id, data } => {
            let _ = obj.set("type", "message");
            let _ = obj.set("id", id);
            let _ = obj.set("data", data);
            true
        }
        NetEvent::WsClose { id, code, reason } => {
            let _ = obj.set("type", "close");
            let _ = obj.set("id", id);
            let _ = obj.set("code", code);
            let _ = obj.set("reason", reason);
            true
        }
        NetEvent::WsError { id, message } => {
            let _ = obj.set("type", "error");
            let _ = obj.set("id", id);
            let _ = obj.set("message", message);
            true
        }
    };
    Ok((obj, is_ws))
}

fn build_listeners_array<'js>(ctx: &Ctx<'js>, listeners: &[EventTarget]) -> Result<Array<'js>, JsError> {
    let arr = Array::new(ctx.clone()).map_err(eval_err)?;
    for (idx, target) in listeners.iter().enumerate() {
        let pair = Array::new(ctx.clone()).map_err(eval_err)?;
        pair.set(0, target.node.0).map_err(eval_err)?;
        pair.set(1, target.handler.0).map_err(eval_err)?;
        arr.set(idx, pair).map_err(eval_err)?;
    }
    Ok(arr)
}

#[cfg(test)]
mod tests;
