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
use net::{HttpRequest, NetEvent};

const APUS_RUNTIME_JS: &str = include_str!("../../../packages/apus-runtime/src/runtime.js");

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
    fn resolve<'js>(
        &mut self,
        _ctx: &Ctx<'js>,
        _base: &str,
        name: &str,
    ) -> rquickjs::Result<String> {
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

struct NetBridge {
    tx: Sender<NetEvent>,
    rx: Receiver<NetEvent>,
    cancels: HashMap<u32, Arc<AtomicBool>>,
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
        let runtime = Runtime::new().map_err(|e| JsError::Init(e.to_string()))?;
        runtime.set_gc_threshold(256 * 1024);
        runtime.set_loader(BuiltinResolver, BuiltinLoader);
        let context = Context::full(&runtime).map_err(|e| JsError::Init(e.to_string()))?;

        let pending_ops: Rc<RefCell<Vec<TreeOp>>> = Rc::new(RefCell::new(Vec::new()));
        let last_bridge_error: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let timers: Rc<RefCell<Vec<TimerEntry>>> = Rc::new(RefCell::new(Vec::new()));
        let copied_text: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let (tx, rx) = mpsc::channel();
        let net: Rc<RefCell<NetBridge>> = Rc::new(RefCell::new(NetBridge {
            tx,
            rx,
            cancels: HashMap::new(),
            wake: None,
        }));
        let epoch = Instant::now();

        let ops_ref = Rc::clone(&pending_ops);
        let err_ref = Rc::clone(&last_bridge_error);
        let timers_set = Rc::clone(&timers);
        let timers_clear = Rc::clone(&timers);
        let net_start = Rc::clone(&net);
        let net_abort = Rc::clone(&net);
        let copied_ref = Rc::clone(&copied_text);
        context
            .with(|ctx| -> rquickjs::Result<()> {
                let globals = ctx.globals();
                let commit_fn = Function::new(ctx.clone(), move |arr: Array<'_>| {
                    match parse_ops_array(&arr) {
                        Ok(parsed) => ops_ref.borrow_mut().extend(parsed),
                        Err(msg) => *err_ref.borrow_mut() = Some(msg),
                    }
                })?;
                globals.set("__apus_commit", commit_fn)?;

                let timer_set =
                    Function::new(ctx.clone(), move |id: u32, delay_ms: f64, repeat: bool| {
                        let ms = if delay_ms.is_finite() && delay_ms > 0.0 {
                            delay_ms.min(86_400_000.0)
                        } else {
                            0.0
                        };
                        let dur = Duration::from_secs_f64(ms * 0.001);
                        let mut list = timers_set.borrow_mut();
                        list.retain(|t| t.id != id);
                        list.push(TimerEntry {
                            id,
                            due: Instant::now() + dur,
                            interval: repeat.then_some(dur.max(Duration::from_millis(1))),
                        });
                    })?;
                globals.set("__apus_timer_set", timer_set)?;

                let timer_clear = Function::new(ctx.clone(), move |id: u32| {
                    timers_clear.borrow_mut().retain(|t| t.id != id);
                })?;
                globals.set("__apus_timer_clear", timer_clear)?;

                let http_start = Function::new(ctx.clone(), move |opts: Object<'_>| {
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
                    net::spawn_http(
                        HttpRequest {
                            id,
                            method,
                            url,
                            headers,
                            body,
                            stream,
                        },
                        cancel,
                        tx,
                        wake,
                    );
                })?;
                globals.set("__apus_http_start", http_start)?;

                let http_abort = Function::new(ctx.clone(), move |id: u32| {
                    if let Some(flag) = net_abort.borrow_mut().cancels.remove(&id) {
                        flag.store(true, Ordering::Relaxed);
                    }
                })?;
                globals.set("__apus_http_abort", http_abort)?;

                let copy_text = Function::new(ctx.clone(), move |text: String| {
                    *copied_ref.borrow_mut() = Some(text);
                })?;
                globals.set("__apus_copy_text", copy_text)?;

                let console = Object::new(ctx.clone())?;
                console.set(
                    "log",
                    Function::new(ctx.clone(), |msg: String| println!("[js] {msg}"))?,
                )?;
                console.set(
                    "warn",
                    Function::new(ctx.clone(), |msg: String| eprintln!("[js warn] {msg}"))?,
                )?;
                console.set(
                    "error",
                    Function::new(ctx.clone(), |msg: String| eprintln!("[js error] {msg}"))?,
                )?;
                globals.set("console", console)?;

                let perf = Object::new(ctx.clone())?;
                perf.set(
                    "now",
                    Function::new(ctx.clone(), move || epoch.elapsed().as_secs_f64() * 1000.0)?,
                )?;
                globals.set("performance", perf)?;

                Ok(())
            })
            .map_err(|e| JsError::Init(e.to_string()))?;

        Ok(Self {
            runtime,
            context,
            pending_ops,
            last_bridge_error,
            timers,
            net,
            copied_text,
        })
    }

    pub fn set_waker(&mut self, wake: WakeFn) {
        self.net.borrow_mut().wake = Some(wake);
    }

    pub fn take_copied_text(&self) -> Option<String> {
        self.copied_text.borrow_mut().take()
    }

    pub fn has_pending_net(&self) -> bool {
        !self.net.borrow().cancels.is_empty()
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

    pub fn eval_module(
        &mut self,
        name: &str,
        source: &str,
        tree: &mut UiTree,
    ) -> Result<bool, JsError> {
        self.last_bridge_error.borrow_mut().take();
        self.context.with(|ctx| -> Result<(), JsError> {
            let module = Module::declare(ctx.clone(), name, source)
                .catch(&ctx)
                .map_err(|e| JsError::Eval(e.to_string()))?;
            let (_mod, promise) = module
                .eval()
                .catch(&ctx)
                .map_err(|e| JsError::Eval(e.to_string()))?;
            promise
                .finish::<()>()
                .catch(&ctx)
                .map_err(|e| JsError::Eval(e.to_string()))?;
            Ok(())
        })?;
        self.drain_jobs()?;
        self.runtime.run_gc();
        self.flush_to_tree(tree)
    }

    pub fn dispatch_handler(
        &mut self,
        handler: HandlerId,
        tree: &mut UiTree,
    ) -> Result<bool, JsError> {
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
            let dispatch: Function<'_> = ctx
                .globals()
                .get("__apus_dispatch")
                .map_err(|e| JsError::Eval(format!("missing __apus_dispatch: {e}")))?;
            match arg {
                Some(s) => dispatch.call::<_, ()>((handler.0, s)),
                None => dispatch.call::<_, ()>((handler.0,)),
            }
            .catch(&ctx)
            .map_err(|e| JsError::Eval(e.to_string()))?;
            Ok(())
        })?;
        self.drain_jobs()?;
        self.flush_to_tree(tree)
    }

    pub fn next_timer_delay(&self) -> Option<Duration> {
        let now = Instant::now();
        self.timers
            .borrow()
            .iter()
            .map(|t| t.due.saturating_duration_since(now))
            .min()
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
                    _ => {}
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
                let fire: Function<'_> = ctx
                    .globals()
                    .get("__apus_timer_fire")
                    .map_err(|e| JsError::Eval(format!("missing __apus_timer_fire: {e}")))?;
                for (id, repeating) in due {
                    fire.call::<_, ()>((id, repeating))
                        .catch(&ctx)
                        .map_err(|e| JsError::Eval(e.to_string()))?;
                }
            }
            if !net_events.is_empty() {
                let on_http: Function<'_> = ctx
                    .globals()
                    .get("__apus_http_event")
                    .map_err(|e| JsError::Eval(format!("missing __apus_http_event: {e}")))?;
                for ev in net_events {
                    let obj = Object::new(ctx.clone())
                        .map_err(|e| JsError::Eval(e.to_string()))?;
                    match ev {
                        NetEvent::Head { id, status, headers } => {
                            let hdrs = Object::new(ctx.clone())
                                .map_err(|e| JsError::Eval(e.to_string()))?;
                            for (k, v) in headers {
                                let _ = hdrs.set(k, v);
                            }
                            let _ = obj.set("type", "head");
                            let _ = obj.set("id", id);
                            let _ = obj.set("status", status);
                            let _ = obj.set("headers", hdrs);
                        }
                        NetEvent::Chunk { id, data } => {
                            let _ = obj.set("type", "chunk");
                            let _ = obj.set("id", id);
                            let _ = obj.set("data", data);
                        }
                        NetEvent::Done { id } => {
                            let _ = obj.set("type", "done");
                            let _ = obj.set("id", id);
                        }
                        NetEvent::Error { id, message } => {
                            let _ = obj.set("type", "error");
                            let _ = obj.set("id", id);
                            let _ = obj.set("message", message);
                        }
                    }
                    on_http
                        .call::<_, ()>((obj,))
                        .catch(&ctx)
                        .map_err(|e| JsError::Eval(e.to_string()))?;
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

fn parse_ops_array(arr: &Array<'_>) -> Result<Vec<TreeOp>, String> {
    let mut out = Vec::with_capacity(arr.len());
    for item in arr.iter::<Object<'_>>() {
        let obj = item.map_err(|e| format!("expected op object: {e}"))?;
        let kind: String = obj
            .get("op")
            .map_err(|e| format!("missing `op` field: {e}"))?;
        let op = match kind.as_str() {
            "create" => {
                let id: u32 = obj.get("id").map_err(|e| format!("create.id: {e}"))?;
                let node_kind: String =
                    obj.get("kind").map_err(|e| format!("create.kind: {e}"))?;
                let kind = match node_kind.as_str() {
                    "view" => NodeKind::View,
                    "text" => NodeKind::Text,
                    "input" => NodeKind::Input,
                    "image" => NodeKind::Image,
                    other => return Err(format!("unknown node kind `{other}`")),
                };
                TreeOp::Create {
                    id: NodeId(id),
                    kind,
                }
            }
            "setRoot" => {
                let id: u32 = obj.get("id").map_err(|e| format!("setRoot.id: {e}"))?;
                TreeOp::SetRoot { id: NodeId(id) }
            }
            "appendChild" => {
                let parent: u32 = obj
                    .get("parent")
                    .map_err(|e| format!("appendChild.parent: {e}"))?;
                let child: u32 = obj
                    .get("child")
                    .map_err(|e| format!("appendChild.child: {e}"))?;
                TreeOp::AppendChild {
                    parent: NodeId(parent),
                    child: NodeId(child),
                }
            }
            "insertChild" => {
                let parent: u32 = obj
                    .get("parent")
                    .map_err(|e| format!("insertChild.parent: {e}"))?;
                let child: u32 = obj
                    .get("child")
                    .map_err(|e| format!("insertChild.child: {e}"))?;
                let index: usize = obj
                    .get("index")
                    .map_err(|e| format!("insertChild.index: {e}"))?;
                TreeOp::InsertChild {
                    parent: NodeId(parent),
                    child: NodeId(child),
                    index,
                }
            }
            "remove" => {
                let id: u32 = obj.get("id").map_err(|e| format!("remove.id: {e}"))?;
                TreeOp::Remove { id: NodeId(id) }
            }
            "setStyle" => {
                let id: u32 = obj.get("id").map_err(|e| format!("setStyle.id: {e}"))?;
                let key: String = obj.get("key").map_err(|e| format!("setStyle.key: {e}"))?;
                let value: String = obj
                    .get("value")
                    .map_err(|e| format!("setStyle.value: {e}"))?;
                TreeOp::SetStyle {
                    id: NodeId(id),
                    key,
                    value,
                }
            }
            "setText" => {
                let id: u32 = obj.get("id").map_err(|e| format!("setText.id: {e}"))?;
                let text: String = obj
                    .get("text")
                    .map_err(|e| format!("setText.text: {e}"))?;
                TreeOp::SetText {
                    id: NodeId(id),
                    text,
                }
            }
            "setPlaceholder" => {
                let id: u32 = obj
                    .get("id")
                    .map_err(|e| format!("setPlaceholder.id: {e}"))?;
                let text: String = obj
                    .get("text")
                    .map_err(|e| format!("setPlaceholder.text: {e}"))?;
                TreeOp::SetPlaceholder {
                    id: NodeId(id),
                    text,
                }
            }
            "setSrc" => {
                let id: u32 = obj.get("id").map_err(|e| format!("setSrc.id: {e}"))?;
                let src: String = obj.get("src").map_err(|e| format!("setSrc.src: {e}"))?;
                TreeOp::SetSrc {
                    id: NodeId(id),
                    src,
                }
            }
            "setMultiline" => {
                let id: u32 = obj.get("id").map_err(|e| format!("setMultiline.id: {e}"))?;
                let multiline: bool = obj
                    .get("multiline")
                    .map_err(|e| format!("setMultiline.multiline: {e}"))?;
                TreeOp::SetMultiline {
                    id: NodeId(id),
                    multiline,
                }
            }
            "setAutoScroll" => {
                let id: u32 = obj.get("id").map_err(|e| format!("setAutoScroll.id: {e}"))?;
                let enabled: bool = obj
                    .get("enabled")
                    .map_err(|e| format!("setAutoScroll.enabled: {e}"))?;
                TreeOp::SetAutoScroll {
                    id: NodeId(id),
                    enabled,
                }
            }
            "setEvent" => {
                let id: u32 = obj.get("id").map_err(|e| format!("setEvent.id: {e}"))?;
                let event: String = obj
                    .get("event")
                    .map_err(|e| format!("setEvent.event: {e}"))?;
                let event = match event.as_str() {
                    "click" => EventKind::Click,
                    "input" => EventKind::Input,
                    "submit" => EventKind::Submit,
                    other => return Err(format!("unknown event `{other}`")),
                };
                let handler: Option<u32> = obj
                    .get("handler")
                    .map_err(|e| format!("setEvent.handler: {e}"))?;
                TreeOp::SetEvent {
                    id: NodeId(id),
                    event,
                    handler: handler.map(HandlerId),
                }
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
        assert_eq!(
            tree.node_text(NodeId(2)),
            Some("[token:Apus][message:SSE]:done")
        );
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
