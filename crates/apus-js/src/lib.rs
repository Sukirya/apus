mod net;

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use apus_runtime::{EventKind, HandlerId, NodeId, NodeKind, RuntimeError, TreeOp, UiTree};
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
        context
            .with(|ctx| -> rquickjs::Result<()> {
                let globals = ctx.globals();
                set_fn(&ctx, &globals, "__apus_commit", move |arr: Array<'_>| match parse_ops_array(&arr) {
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

        Ok(Self { runtime, context, pending_ops, last_bridge_error, timers, net, copied_text })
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

fn get_field<'js, T: rquickjs::FromJs<'js>>(obj: &Object<'js>, op: &str, name: &str) -> Result<T, String> {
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

fn parse_ops_array(arr: &Array<'_>) -> Result<Vec<TreeOp>, String> {
    let mut out = Vec::with_capacity(arr.len());
    for item in arr.iter::<Object<'_>>() {
        let obj = item.map_err(|e| format!("expected op object: {e}"))?;
        let kind: String = obj.get("op").map_err(|e| format!("missing `op` field: {e}"))?;
        let op = match kind.as_str() {
            "create" => {
                let id: u32 = get_field(&obj, "create", "id")?;
                let node_kind: String = get_field(&obj, "create", "kind")?;
                let kind = match node_kind.as_str() {
                    "view" => NodeKind::View,
                    "text" => NodeKind::Text,
                    "input" => NodeKind::Input,
                    "image" => NodeKind::Image,
                    other => return Err(format!("unknown node kind `{other}`")),
                };
                TreeOp::Create { id: NodeId(id), kind }
            }
            "setRoot" => {
                let id: u32 = get_field(&obj, "setRoot", "id")?;
                TreeOp::SetRoot { id: NodeId(id) }
            }
            "appendChild" => {
                let parent: u32 = get_field(&obj, "appendChild", "parent")?;
                let child: u32 = get_field(&obj, "appendChild", "child")?;
                TreeOp::AppendChild { parent: NodeId(parent), child: NodeId(child) }
            }
            "insertChild" => {
                let parent: u32 = get_field(&obj, "insertChild", "parent")?;
                let child: u32 = get_field(&obj, "insertChild", "child")?;
                let index: usize = get_field(&obj, "insertChild", "index")?;
                TreeOp::InsertChild { parent: NodeId(parent), child: NodeId(child), index }
            }
            "remove" => {
                let id: u32 = get_field(&obj, "remove", "id")?;
                TreeOp::Remove { id: NodeId(id) }
            }
            "setStyle" => {
                let id: u32 = get_field(&obj, "setStyle", "id")?;
                let key: String = get_field(&obj, "setStyle", "key")?;
                let value: String = get_field(&obj, "setStyle", "value")?;
                TreeOp::SetStyle { id: NodeId(id), key, value }
            }
            "setText" => {
                let id: u32 = get_field(&obj, "setText", "id")?;
                let text: String = get_field(&obj, "setText", "text")?;
                TreeOp::SetText { id: NodeId(id), text }
            }
            "setPlaceholder" => {
                let id: u32 = get_field(&obj, "setPlaceholder", "id")?;
                let text: String = get_field(&obj, "setPlaceholder", "text")?;
                TreeOp::SetPlaceholder { id: NodeId(id), text }
            }
            "setSrc" => {
                let id: u32 = get_field(&obj, "setSrc", "id")?;
                let src: String = get_field(&obj, "setSrc", "src")?;
                TreeOp::SetSrc { id: NodeId(id), src }
            }
            "setMultiline" => {
                let id: u32 = get_field(&obj, "setMultiline", "id")?;
                let multiline: bool = get_field(&obj, "setMultiline", "multiline")?;
                TreeOp::SetMultiline { id: NodeId(id), multiline }
            }
            "setAutoScroll" => {
                let id: u32 = get_field(&obj, "setAutoScroll", "id")?;
                let enabled: bool = get_field(&obj, "setAutoScroll", "enabled")?;
                TreeOp::SetAutoScroll { id: NodeId(id), enabled }
            }
            "setEvent" => {
                let id: u32 = get_field(&obj, "setEvent", "id")?;
                let event: String = get_field(&obj, "setEvent", "event")?;
                let event = match event.as_str() {
                    "click" => EventKind::Click,
                    "input" => EventKind::Input,
                    "submit" => EventKind::Submit,
                    "pointerdown" => EventKind::PointerDown,
                    "keydown" => EventKind::KeyDown,
                    other => return Err(format!("unknown event `{other}`")),
                };
                let handler: Option<u32> = get_field(&obj, "setEvent", "handler")?;
                TreeOp::SetEvent { id: NodeId(id), event, handler: handler.map(HandlerId) }
            }
            other => return Err(format!("unknown op `{other}`")),
        };
        out.push(op);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quickjs_reactive_counter_updates_rust_ui_tree_on_click() {
        let mut engine = JsEngine::new().expect("create JsEngine");
        let mut tree = UiTree::new();

        let script = r#"
            import { signal, memo, mount, view, text } from "@apus/runtime";

            const count = signal(0);
            const doubled = memo(() => count() * 2);

            mount(() =>
                view(
                    { style: "padding: 20px; gap: 12px" },
                    text(() => `Count: ${count()} (x2 = ${doubled()})`, {
                        style: "font-size: 20px",
                    }),
                    view(
                        {
                            style: "width: 120px; height: 40px; background: #3b82f6",
                            onClick: () => count.update((n) => n + 1),
                        },
                        text("Increment")
                    )
                )
            );
        "#;

        assert!(engine.eval_module("counter.js", script, &mut tree).unwrap());
        tree.layout(400.0, 300.0).unwrap();

        let label_id = NodeId(1);
        let btn_id = NodeId(3);
        assert_eq!(tree.node_text(label_id), Some("Count: 0 (x2 = 0)"));

        let btn_rect = tree.node_rect(btn_id).expect("button layout rect");
        assert_eq!(btn_rect.w, 120.0);
        assert_eq!(btn_rect.h, 40.0);

        let (_btn, handler) = tree
            .dispatch_click(btn_rect.x + btn_rect.w / 2.0, btn_rect.y + btn_rect.h / 2.0)
            .expect("click inside Increment button");
        assert!(engine.dispatch_handler(handler, &mut tree).unwrap());
        assert_eq!(tree.node_text(label_id), Some("Count: 1 (x2 = 2)"));

        assert!(engine.dispatch_handler(handler, &mut tree).unwrap());
        assert_eq!(tree.node_text(label_id), Some("Count: 2 (x2 = 4)"));
    }

    #[test]
    fn quickjs_show_and_for_reconcile_rust_ui_tree() {
        let mut engine = JsEngine::new().expect("create JsEngine");
        let mut tree = UiTree::new();

        let script = r#"
            import { For, Show, mount, signal, text, view } from "@apus/runtime";

            const open = signal(false);
            const items = signal([
                { id: "a", title: "First" },
                { id: "b", title: "Second" },
            ]);

            mount(() =>
                view(
                    { style: "padding: 10px" },
                    view(
                        {
                            style: "width: 100px; height: 30px",
                            onClick: () => {
                                open.set(true);
                                items.set([
                                    { id: "b", title: "Second-Updated" },
                                    { id: "c", title: "Third" },
                                ]);
                            },
                        },
                        text("Mutate")
                    ),
                    Show({
                        when: () => open(),
                        children: () => [text("Panel Open")],
                    }),
                    For({
                        each: () => items(),
                        key: (x) => x.id,
                        children: (item) => text(() => item().title),
                    })
                )
            );
        "#;

        assert!(engine.eval_module("list.js", script, &mut tree).unwrap());
        tree.layout(400.0, 300.0).unwrap();
        let before_nodes = tree.node_count();

        let (_btn, handler) = tree.dispatch_click(20.0, 20.0).expect("click Mutate");
        assert!(engine.dispatch_handler(handler, &mut tree).unwrap());
        assert_eq!(tree.node_count(), before_nodes + 1);
    }

    #[test]
    fn quickjs_timers_microtasks_and_performance_now() {
        let mut engine = JsEngine::new().expect("create JsEngine");
        let mut tree = UiTree::new();

        let script = r#"
            import { mount, signal, text, view } from "@apus/runtime";

            const status = signal("init");
            const t0 = performance.now();
            let ticks = 0;

            Promise.resolve().then(() => {
                status.set(status() + ":micro");
            });

            const iv = setInterval(() => {
                ticks += 1;
                status.set(status() + `:iv${ticks}`);
                if (ticks >= 2) {
                    clearInterval(iv);
                }
            }, 5);

            setTimeout(() => {
                const elapsed = performance.now() - t0;
                status.set(status() + (elapsed >= 0 ? ":to" : ":bad"));
            }, 15);

            mount(() => view({}, text(() => status())));
        "#;

        assert!(engine.eval_module("timers.js", script, &mut tree).unwrap());
        assert_eq!(tree.node_text(NodeId(1)), Some("init:micro"));
        assert!(engine.next_timer_delay().is_some());

        let deadline = Instant::now() + Duration::from_millis(250);
        while engine.next_timer_delay().is_some() && Instant::now() < deadline {
            if let Some(wait) = engine.next_timer_delay() {
                if !wait.is_zero() {
                    std::thread::sleep(wait.min(Duration::from_millis(5)));
                }
            }
            let _ = engine.poll_timers(&mut tree).unwrap();
        }
        assert!(engine.next_timer_delay().is_none());
        let final_text = tree.node_text(NodeId(1)).unwrap_or("");
        assert!(final_text.contains(":iv1"), "got {final_text}");
        assert!(final_text.contains(":iv2"), "got {final_text}");
        assert!(final_text.contains(":to"), "got {final_text}");
    }

    #[test]
    fn quickjs_fetch_json_and_sse_streaming_over_loopback() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            for _ in 0..2 {
                let Ok((mut conn, _)) = listener.accept() else { break };
                let _ = conn.set_read_timeout(Some(Duration::from_secs(2)));
                let mut req_bytes = Vec::new();
                let mut chunk = [0u8; 512];
                while !req_bytes.windows(4).any(|w| w == b"\r\n\r\n") {
                    match conn.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => req_bytes.extend_from_slice(&chunk[..n]),
                    }
                }
                let head = String::from_utf8_lossy(&req_bytes);
                if head.starts_with("POST /echo") {
                    let body = r#"{"ok":true,"msg":"hello-apus"}"#;
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = conn.write_all(resp.as_bytes());
                    let _ = conn.flush();
                    let _ = conn.shutdown(std::net::Shutdown::Write);
                    let mut drain = [0u8; 64];
                    while conn.read(&mut drain).unwrap_or(0) > 0 {}
                } else {
                    let header = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
                    let _ = conn.write_all(header.as_bytes());
                    for part in ["event: token\ndata: Apus\n\n", "data: SSE\n\n"] {
                        let chunk = format!("{:x}\r\n{}\r\n", part.len(), part);
                        let _ = conn.write_all(chunk.as_bytes());
                        let _ = conn.flush();
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    let _ = conn.write_all(b"0\r\n\r\n");
                    let _ = conn.flush();
                    let _ = conn.shutdown(std::net::Shutdown::Write);
                }
            }
        });

        let mut engine = JsEngine::new().expect("create JsEngine");
        let mut tree = UiTree::new();
        let script = format!(
            r#"
            import {{ mount, signal, streamSSE, text, view }} from "@apus/runtime";

            const fetched = signal("");
            const streamed = signal("");

            fetch("http://127.0.0.1:{port}/echo", {{
                method: "POST",
                headers: {{ "Content-Type": "application/json" }},
                body: JSON.stringify({{ ping: 1 }}),
            }})
                .then((r) => r.json())
                .then((d) => fetched.set(d.ok ? d.msg : "fail"))
                .catch((e) => fetched.set("err:" + e.message));

            streamSSE("http://127.0.0.1:{port}/sse", {{
                onEvent: (ev) => streamed.update((s) => s + `[${{ev.event}}:${{ev.data}}]`),
                onDone: () => streamed.update((s) => s + ":done"),
                onError: (e) => streamed.set("err:" + e.message),
            }});

            mount(() => view({{}}, text(() => fetched()), text(() => streamed())));
            "#
        );

        engine.eval_module("net.js", &script, &mut tree).unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        while engine.has_pending_net() && Instant::now() < deadline {
            let _ = engine.poll_timers(&mut tree).unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = engine.poll_timers(&mut tree).unwrap();
        let _ = server.join();

        assert_eq!(tree.node_text(NodeId(1)), Some("hello-apus"));
        assert_eq!(tree.node_text(NodeId(2)), Some("[token:Apus][message:SSE]:done"));
    }

    #[test]
    fn quickjs_pointer_down_and_key_down_events_bind_and_dispatch() {
        let mut engine = JsEngine::new().expect("create JsEngine");
        let mut tree = UiTree::new();
        let script = r#"
            import { input, mount, signal, text, view } from "@apus/runtime";

            const pos = signal("none");
            const key = signal("none");

            mount(() =>
                view(
                    {
                        style: "width: 200px; height: 80px",
                        onPointerDown: (e) => pos.set(`${e.x},${e.y}`),
                        onKeyDown: (k) => key.set(k),
                    },
                    input({ style: "width: 120px; height: 30px" }),
                    text(() => `${pos()}|${key()}`)
                )
            );
        "#;
        assert!(engine.eval_module("events.js", script, &mut tree).unwrap());
        tree.layout(300.0, 200.0).unwrap();

        let (node, handler) = tree.dispatch_pointer_down(12.0, 7.0).expect("pointerdown handler");
        assert_eq!(node, NodeId(3));
        engine.dispatch_handler_pointer(handler, 12.0, 7.0, &mut tree).unwrap();
        assert_eq!(tree.node_text(NodeId(2)), Some("12,7|none"));
        tree.dispatch_pointer_up();

        let input_rect = tree.node_rect(NodeId(1)).unwrap();
        tree.dispatch_click(input_rect.x + 5.0, input_rect.y + 5.0);
        tree.dispatch_pointer_up();
        let kd = tree.dispatch_key_down("undo").expect("keydown handler");
        assert_eq!(kd.node, NodeId(3));
        engine.dispatch_handler_arg(kd.handler, Some(&kd.key), &mut tree).unwrap();
        assert_eq!(tree.node_text(NodeId(2)), Some("12,7|undo"));
    }

    fn read_client_ws_frame(conn: &mut std::net::TcpStream) -> (u8, Vec<u8>) {
        use std::io::Read;

        let mut head = [0u8; 2];
        conn.read_exact(&mut head).expect("read ws header");
        let opcode = head[0] & 0x0f;
        assert!(head[1] & 0x80 != 0, "client frame must be masked");
        let len = match head[1] & 0x7f {
            126 => {
                let mut ext = [0u8; 2];
                conn.read_exact(&mut ext).expect("read ws length");
                u16::from_be_bytes(ext) as usize
            }
            127 => {
                let mut ext = [0u8; 8];
                conn.read_exact(&mut ext).expect("read ws length");
                u64::from_be_bytes(ext) as usize
            }
            n => n as usize,
        };
        let mut mask = [0u8; 4];
        conn.read_exact(&mut mask).expect("read ws mask");
        let mut payload = vec![0u8; len];
        conn.read_exact(&mut payload).expect("read ws payload");
        for (i, byte) in payload.iter_mut().enumerate() {
            *byte ^= mask[i % 4];
        }
        (opcode, payload)
    }

    #[test]
    fn quickjs_websocket_loopback_sends_receives_ping_and_closes() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut conn, _) = listener.accept().expect("accept ws");
            let _ = conn.set_read_timeout(Some(Duration::from_secs(3)));
            let _ = conn.set_write_timeout(Some(Duration::from_secs(3)));
            let mut req = Vec::new();
            let mut chunk = [0u8; 512];
            while !req.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = conn.read(&mut chunk).expect("read handshake");
                assert!(n > 0, "connection closed before handshake");
                req.extend_from_slice(&chunk[..n]);
            }
            let head = String::from_utf8_lossy(&req);
            let key = head
                .lines()
                .find_map(|line| {
                    let (k, v) = line.split_once(':')?;
                    k.trim().eq_ignore_ascii_case("sec-websocket-key").then(|| v.trim().to_string())
                })
                .expect("Sec-WebSocket-Key header");
            let response = format!(
                "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n",
                net::ws_accept(&key)
            );
            conn.write_all(response.as_bytes()).unwrap();

            let (opcode, payload) = read_client_ws_frame(&mut conn);
            assert_eq!(opcode, 0x1);
            assert_eq!(String::from_utf8_lossy(&payload), "hello");

            conn.write_all(&[0x01, 5]).unwrap();
            conn.write_all(b"echo:").unwrap();
            conn.write_all(&[0x89, 0x02, b'h', b'b']).unwrap();
            conn.write_all(&[0x80, 5]).unwrap();
            conn.write_all(b"hello").unwrap();
            conn.flush().unwrap();

            let (opcode, payload) = read_client_ws_frame(&mut conn);
            assert_eq!(opcode, 0xA);
            assert_eq!(payload, b"hb");

            let (opcode, payload) = read_client_ws_frame(&mut conn);
            assert_eq!(opcode, 0x8);
            assert_eq!(u16::from_be_bytes([payload[0], payload[1]]), 1000);
            let mut reply = vec![0x88, payload.len() as u8];
            reply.extend_from_slice(&payload);
            conn.write_all(&reply).unwrap();
            conn.flush().unwrap();
        });

        let mut engine = JsEngine::new().expect("create JsEngine");
        let mut tree = UiTree::new();
        let script = format!(
            r#"
            import {{ mount, signal, text, view, WebSocket }} from "@apus/runtime";

            const status = signal("init");
            const ws = new WebSocket("ws://127.0.0.1:{port}/chat");
            ws.onopen = () => {{ status.set("open"); ws.send("hello"); }};
            ws.onmessage = (ev) => {{ status.set(status() + ":" + ev.data); ws.close(); }};
            ws.onclose = (ev) => {{ status.set(status() + ":closed:" + ev.code); }};
            ws.onerror = (ev) => {{ status.set("err:" + ev.message); }};
            mount(() => view({{}}, text(() => status())));
            "#
        );

        engine.eval_module("ws.js", &script, &mut tree).unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        while engine.has_pending_net() && Instant::now() < deadline {
            let _ = engine.poll_timers(&mut tree).unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = engine.poll_timers(&mut tree).unwrap();
        server.join().unwrap();

        assert_eq!(tree.node_text(NodeId(1)), Some("open:echo:hello:closed:1000"));
    }

    #[test]
    fn quickjs_copy_text_bridge_exposes_requested_text() {
        let mut engine = JsEngine::new().expect("create JsEngine");
        let mut tree = UiTree::new();
        let script = r#"
            import { copyText, mount, text, view } from "@apus/runtime";
            mount(() => view({}, text(copyText("const x = 1;") ? "copied" : "missing")));
        "#;
        engine.eval_module("copy.js", script, &mut tree).unwrap();
        assert_eq!(tree.node_text(NodeId(1)), Some("copied"));
        assert_eq!(engine.take_copied_text().as_deref(), Some("const x = 1;"));
        assert_eq!(engine.take_copied_text(), None);
    }
}
