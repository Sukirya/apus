#[cfg_attr(not(windows), path = "unsupported.rs")]
mod net;
mod ops;
pub mod realm;
#[cfg(all(test, windows))]
mod unsupported;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use apus_runtime::{
    EventPath, EventTarget, FocusEvent, HandlerId, NodeMeasure, ResizeEvent, RuntimeError, ScrollEvent, TreeOp, UiTree,
};
use rquickjs::loader::{Loader, Resolver};
use rquickjs::{Array, CatchResultExt, Context, Ctx, Function, Module, Object, Runtime};

use net::{net_event_object, NetBridge};

pub type WakeFn = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone, Default)]
struct NetworkWake(Arc<std::sync::Mutex<Option<WakeFn>>>);

impl NetworkWake {
    fn notify(&self) {
        let wake = self.0.lock().unwrap().clone();
        if let Some(wake) = wake {
            wake();
        }
    }
}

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

fn callback_results(results: impl IntoIterator<Item = Result<bool, JsError>>) -> Result<bool, JsError> {
    let mut changed = false;
    let mut first_error = None;
    for result in results {
        match result {
            Ok(updated) => changed |= updated,
            Err(error) => {
                first_error.get_or_insert(error);
            }
        }
    }
    first_error.map_or(Ok(changed), Err)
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
    due: Duration,
    interval: Option<Duration>,
}

#[derive(Clone)]
pub struct DesktopRequest {
    pub id: u32,
    pub method: String,
    pub argument: String,
    pub extra: String,
}

#[derive(Default)]
struct DesktopQueue {
    ready: Vec<DesktopRequest>,
    staged: Vec<DesktopRequest>,
}

struct BridgeSnapshot {
    copied_text: Option<String>,
    timers: Rc<Vec<TimerEntry>>,
}

const INTERRUPT_LIMIT: usize = 100_000;
const JOB_LIMIT: usize = 4096;
const ROLLBACK_LIMIT: usize = 16;

#[derive(Default)]
struct JobBudget {
    used: usize,
}

impl JobBudget {
    fn charge(&mut self) -> Result<(), JsError> {
        self.used += 1;
        if self.used > JOB_LIMIT {
            return Err(budget_error());
        }
        Ok(())
    }
}

fn budget_error() -> JsError {
    eval_err("bridge execution budget exceeded; reload the application to recover")
}

#[derive(Clone, Default)]
pub struct ManualClock(Rc<Cell<Duration>>);

impl ManualClock {
    pub fn advance(&self, delta: Duration) {
        self.0.set(self.0.get().saturating_add(delta));
    }
}

#[derive(Clone)]
enum Clock {
    Real(Instant),
    Manual(ManualClock),
}

impl Clock {
    fn now(&self) -> Duration {
        match self {
            Self::Real(epoch) => epoch.elapsed(),
            Self::Manual(clock) => clock.0.get(),
        }
    }
}

pub struct JsEngine {
    exhausted: bool,
    interrupts: Rc<Cell<usize>>,
    plugins: realm::Plugins,
    clock: Clock,
    desktop: Rc<RefCell<DesktopQueue>>,
    runtime: Runtime,
    context: Context,
    pending_ops: Rc<RefCell<Vec<TreeOp>>>,
    last_bridge_error: Rc<RefCell<Option<String>>>,
    timers: Rc<RefCell<Rc<Vec<TimerEntry>>>>,
    net: Rc<RefCell<NetBridge>>,
    copied_text: Rc<RefCell<Option<String>>>,
    layout_metrics: Rc<RefCell<HashMap<u32, NodeMeasure>>>,
}

fn register_globals(ctx: &Ctx<'_>, engine: &JsEngine) -> rquickjs::Result<()> {
    let globals = ctx.globals();
    globals.set("__apus_transactional", true)?;
    engine.plugins.register(ctx, &globals)?;
    let ops_ref = Rc::clone(&engine.pending_ops);
    let err_ref = Rc::clone(&engine.last_bridge_error);
    let timers = Rc::clone(&engine.timers);

    let desktop = Rc::clone(&engine.desktop);
    let copied_ref = Rc::clone(&engine.copied_text);
    let metrics_ref = Rc::clone(&engine.layout_metrics);
    let clock = engine.clock.clone();

    set_fn(ctx, &globals, "__apus_commit", move |arr: Array<'_>| match ops::parse_ops_array(&arr) {
        Ok(parsed) => ops_ref.borrow_mut().extend(parsed),
        Err(msg) => *err_ref.borrow_mut() = Some(msg),
    })?;

    let timers_set = Rc::clone(&timers);
    set_fn(ctx, &globals, "__apus_timer_set", move |id: u32, delay_ms: f64, repeat: bool| {
        let ms = if delay_ms.is_finite() && delay_ms > 0.0 { delay_ms.min(86_400_000.0) } else { 0.0 };
        let dur = Duration::from_secs_f64(ms * 0.001);
        let mut timers = timers_set.borrow_mut();
        let list = Rc::make_mut(&mut timers);
        list.retain(|t| t.id != id);
        list.push(TimerEntry {
            id,
            due: clock.now().saturating_add(dur),
            interval: repeat.then_some(dur.max(Duration::from_millis(1))),
        });
    })?;

    set_fn(ctx, &globals, "__apus_timer_clear", move |id: u32| {
        Rc::make_mut(&mut timers.borrow_mut()).retain(|t| t.id != id);
    })?;

    net::register(ctx, &globals, engine.net.clone())?;

    let requests = Rc::clone(&desktop);
    set_fn(ctx, &globals, "__apus_desktop", move |id: u32, method: String, argument: String, extra: String| {
        requests.borrow_mut().staged.push(DesktopRequest { id, method, argument, extra });
    })?;
    set_fn(ctx, &globals, "__apus_desktop_cancel", move |id: u32| {
        let mut queue = desktop.borrow_mut();
        queue.ready.retain(|r| r.id != id);
        queue.staged.retain(|r| r.id != id);
    })?;
    set_fn(ctx, &globals, "__apus_copy_text", move |text: String| {
        *copied_ref.borrow_mut() = Some(text);
    })?;

    set_fn(ctx, &globals, "__apus_measure", move |id: u32| -> Option<Vec<f32>> {
        let metrics = metrics_ref.borrow();
        let m = metrics.get(&id)?;
        Some(vec![m.x, m.y, m.width, m.height, m.scroll_y, m.scroll_height])
    })?;

    let console = Object::new(ctx.clone())?;
    set_fn(ctx, &console, "log", |msg: String| println!("[js] {msg}"))?;
    set_fn(ctx, &console, "warn", |msg: String| eprintln!("[js warn] {msg}"))?;
    set_fn(ctx, &console, "error", |msg: String| eprintln!("[js error] {msg}"))?;
    globals.set("console", console)?;

    let perf = Object::new(ctx.clone())?;
    let clock = engine.clock.clone();
    set_fn(ctx, &perf, "now", move || clock.now().as_nanos() as f64 / 1_000_000.0)?;
    globals.set("performance", perf)?;
    Ok(())
}

impl JsEngine {
    pub fn new() -> Result<Self, JsError> {
        Self::create(Clock::Real(Instant::now()))
    }

    pub fn with_manual_clock(clock: ManualClock) -> Result<Self, JsError> {
        Self::create(Clock::Manual(clock))
    }

    fn create(clock: Clock) -> Result<Self, JsError> {
        let runtime = Runtime::new().map_err(init_err)?;
        let interrupts = Rc::new(Cell::new(0usize));
        let polls = interrupts.clone();
        runtime.set_interrupt_handler(Some(Box::new(move || {
            polls.set(polls.get().saturating_add(1));
            polls.get() > INTERRUPT_LIMIT
        })));
        runtime.set_gc_threshold(8 * 1024 * 1024);
        runtime.set_loader(BuiltinResolver, BuiltinLoader);
        let context = Context::full(&runtime).map_err(init_err)?;

        let engine = Self {
            exhausted: false,
            interrupts,
            plugins: realm::Plugins::default(),
            clock,
            desktop: Rc::default(),
            runtime,
            context,
            pending_ops: Rc::new(RefCell::new(Vec::new())),
            last_bridge_error: Rc::new(RefCell::new(None)),
            timers: Rc::new(RefCell::new(Rc::new(Vec::new()))),
            net: Rc::default(),
            copied_text: Rc::new(RefCell::new(None)),
            layout_metrics: Rc::new(RefCell::new(HashMap::new())),
        };
        engine.context.with(|ctx| register_globals(&ctx, &engine)).map_err(init_err)?;
        Ok(engine)
    }

    pub fn sync_layout_metrics(&self, tree: &UiTree) {
        let mut map = self.layout_metrics.borrow_mut();
        map.clear();
        map.extend(tree.all_measures().into_iter().map(|(id, m)| (id.0, m)));
    }

    pub fn set_waker(&mut self, wake: WakeFn) {
        let net = self.net.borrow();
        *net.wake.0.lock().unwrap() = Some(wake);
        if net.pending() {
            net.wake.notify();
        }
    }

    pub fn take_desktop_requests(&self) -> Vec<DesktopRequest> {
        std::mem::take(&mut self.desktop.borrow_mut().ready)
    }

    pub fn complete_desktop(
        &mut self,
        id: u32,
        code: &str,
        value: Option<String>,
        tree: &mut UiTree,
    ) -> Result<bool, JsError> {
        self.run_effect(tree, |ctx| {
            let call = global_fn(ctx, "__apus_desktop_result")?;
            call.call::<_, ()>((id, code, value)).catch(ctx).map_err(eval_err)?;
            Ok(())
        })
    }

    pub fn take_copied_text(&self) -> Option<String> {
        self.copied_text.borrow_mut().take()
    }

    pub fn has_pending_net(&self) -> bool {
        self.net.borrow().pending()
    }

    fn drain_jobs(&self, budget: &mut JobBudget) -> Result<(), JsError> {
        let mut error = None;
        while self.runtime.is_job_pending() {
            budget.charge()?;
            match self.runtime.execute_pending_job() {
                Ok(true) => {}
                Ok(false) => break,
                Err(e) => {
                    error.get_or_insert_with(|| eval_err(e));
                }
            }
        }
        error.map_or(Ok(()), Err)
    }

    pub fn eval_module(&mut self, name: &str, source: &str, tree: &mut UiTree) -> Result<bool, JsError> {
        let (changed, ()) = self.run_bridge(tree, |ctx, budget| eval_in_ctx(ctx, name, source, budget))?;
        self.runtime.run_gc();
        Ok(changed)
    }

    pub fn is_exhausted(&self) -> bool {
        self.exhausted
    }

    pub fn reload_module(&mut self, name: &str, source: &str, tree: &mut UiTree) -> Result<bool, JsError> {
        if self.exhausted {
            let mut engine = Self::create(self.clock.clone())?;
            engine.net.borrow_mut().wake = self.net.borrow().wake.clone();
            let mut fresh = UiTree::new();
            engine.eval_module(name, source, &mut fresh)?;
            *self = engine;
            *tree = fresh;
            return Ok(true);
        }
        let (changed, ()) = self.run_bridge(tree, |ctx, budget| {
            global_fn(ctx, "__apus_hmr_prepare")?.call::<_, ()>(()).catch(ctx).map_err(eval_err)?;
            eval_in_ctx(ctx, name, source, budget)
        })?;
        self.runtime.run_gc();
        Ok(changed)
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
        self.run_effect(tree, |ctx| {
            let dispatch = global_fn(ctx, "__apus_dispatch")?;
            match arg {
                Some(s) => dispatch.call::<_, ()>((handler.0, s)),
                None => dispatch.call::<_, ()>((handler.0,)),
            }
            .catch(ctx)
            .map_err(eval_err)?;
            Ok(())
        })
    }

    pub fn dispatch_handler_pointer(
        &mut self,
        handler: HandlerId,
        x: f32,
        y: f32,
        tree: &mut UiTree,
    ) -> Result<bool, JsError> {
        self.run_effect(tree, |ctx| {
            let dispatch = global_fn(ctx, "__apus_dispatch")?;
            let arg = xy_object(ctx, x, y)?;
            dispatch.call::<_, ()>((handler.0, arg)).catch(ctx).map_err(eval_err)?;
            Ok(())
        })
    }

    pub fn dispatch_pointer_event_path(
        &mut self,
        event_type: &str,
        path: &EventPath,
        x: f32,
        y: f32,
        tree: &mut UiTree,
    ) -> Result<(bool, bool), JsError> {
        self.run_path_dispatch(tree, |ctx| {
            let listeners = build_listeners_array(ctx, &path.listeners)?;
            let payload = xy_object(ctx, x, y)?;
            dispatch_event(ctx, event_type, path.target, listeners, payload)
        })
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
        self.run_effect(tree, |ctx| {
            for target in targets {
                let listeners = build_listeners_array(ctx, &[*target])?;
                let payload = xy_object(ctx, x, y)?;
                let _ = dispatch_event(ctx, "pointerdownoutside", target.node, listeners, payload)?;
            }
            Ok(())
        })
    }

    pub fn dispatch_key_event_path(
        &mut self,
        path: &EventPath,
        key: &str,
        tree: &mut UiTree,
    ) -> Result<(bool, bool), JsError> {
        self.run_path_dispatch(tree, |ctx| {
            let listeners = build_listeners_array(ctx, &path.listeners)?;
            let payload = Object::new(ctx.clone()).map_err(eval_err)?;
            payload.set("key", key).map_err(eval_err)?;
            dispatch_event(ctx, "keydown", path.target, listeners, payload)
        })
    }

    /// Successful handlers stay committed even when another handler fails.
    pub fn drain_observers(&mut self, tree: &mut UiTree) -> Result<bool, JsError> {
        callback_results([
            self.dispatch_focus_events(&tree.take_focus_events(), tree),
            self.dispatch_scroll_events(&tree.take_scroll_events(), tree),
            self.dispatch_resize_events(&tree.take_resize_events(), tree),
        ])
    }

    /// Returns true when the host must schedule another frame to deliver pending observations.
    /// On error the layout is current. Check UiTree::has_pending_observers for remaining work.
    pub fn advance_layout(&mut self, tree: &mut UiTree, width: f32, height: f32) -> Result<bool, JsError> {
        const OBSERVER_ROUNDS: usize = 8;
        let mut first_error = None;
        tree.layout(width, height);
        self.sync_layout_metrics(tree);
        for _ in 0..OBSERVER_ROUNDS {
            if !tree.has_pending_observers() {
                break;
            }
            match self.drain_observers(tree) {
                Ok(false) => continue,
                Ok(true) => {}
                Err(error) => {
                    first_error.get_or_insert(error);
                }
            }
            let previous = tree.layout_generation();
            tree.layout(width, height);
            if tree.layout_generation() != previous {
                self.sync_layout_metrics(tree);
            }
        }
        first_error.map_or(Ok(tree.has_pending_observers()), Err)
    }

    pub fn dispatch_focus_events(&mut self, events: &[FocusEvent], tree: &mut UiTree) -> Result<bool, JsError> {
        callback_results(events.iter().map(|ev| {
            let handler = match *ev {
                FocusEvent::Focus { handler, .. } | FocusEvent::Blur { handler, .. } => handler,
            };
            self.dispatch_handler(handler, tree)
        }))
    }

    pub fn dispatch_scroll_events(&mut self, events: &[ScrollEvent], tree: &mut UiTree) -> Result<bool, JsError> {
        callback_results(events.iter().map(|ev| {
            self.run_effect(tree, |ctx| {
                let obj = Object::new(ctx.clone()).map_err(eval_err)?;
                obj.set("scrollY", ev.scroll_y).map_err(eval_err)?;
                obj.set("scrollHeight", ev.scroll_height).map_err(eval_err)?;
                obj.set("viewportHeight", ev.viewport_height).map_err(eval_err)?;
                dispatch_handler(ctx, ev.handler, obj)
            })
        }))
    }

    pub fn dispatch_resize_events(&mut self, events: &[ResizeEvent], tree: &mut UiTree) -> Result<bool, JsError> {
        callback_results(events.iter().map(|ev| {
            self.run_effect(tree, |ctx| {
                let obj = Object::new(ctx.clone()).map_err(eval_err)?;
                obj.set("width", ev.width).map_err(eval_err)?;
                obj.set("height", ev.height).map_err(eval_err)?;
                dispatch_handler(ctx, ev.handler, obj)
            })
        }))
    }

    pub fn next_timer_delay(&self) -> Option<Duration> {
        if self.exhausted {
            return None;
        }
        if matches!(self.clock, Clock::Real(_)) && (!self.desktop.borrow().ready.is_empty() || self.plugins.pending()) {
            return Some(Duration::from_millis(1));
        }
        let now = self.clock.now();
        self.timers.borrow().iter().map(|t| t.due.saturating_sub(now)).min()
    }

    /// Each callback commits independently. Other callbacks may have changed the tree even on error.
    pub fn poll_timers(&mut self, tree: &mut UiTree) -> Result<bool, JsError> {
        if self.exhausted {
            return Err(budget_error());
        }
        let plugin_changed = self.poll_plugins(tree);
        let now = self.clock.now();
        let mut due: Vec<(u32, bool)> = Vec::new();
        Rc::make_mut(&mut self.timers.borrow_mut()).retain_mut(|entry| {
            if entry.due > now {
                return true;
            }
            due.push((entry.id, entry.interval.is_some()));
            if let Some(interval) = entry.interval {
                entry.due = now.saturating_add(interval);
                true
            } else {
                false
            }
        });
        let net_events = self.net.borrow_mut().events();
        let timers = callback_results(due.into_iter().map(|(id, repeating)| {
            self.run_effect(tree, |ctx| {
                global_fn(ctx, "__apus_timer_fire")?.call::<_, ()>((id, repeating)).catch(ctx).map_err(eval_err)
            })
        }));
        let network = callback_results(net_events.into_iter().map(|ev| {
            self.run_effect(tree, |ctx| {
                let (obj, is_ws) = net_event_object(ctx, ev)?;
                let name = if is_ws { "__apus_ws_event" } else { "__apus_http_event" };
                global_fn(ctx, name)?.call::<_, ()>((obj,)).catch(ctx).map_err(eval_err)
            })
        }));
        callback_results([Ok(plugin_changed), timers, network])
    }

    fn bridge_snapshot(&self) -> BridgeSnapshot {
        BridgeSnapshot { copied_text: self.copied_text.borrow_mut().take(), timers: self.timers.borrow().clone() }
    }

    fn discard_bridge_state(&self, snapshot: BridgeSnapshot) {
        self.pending_ops.borrow_mut().clear();
        *self.copied_text.borrow_mut() = snapshot.copied_text;
        *self.timers.borrow_mut() = snapshot.timers;
        self.last_bridge_error.borrow_mut().take();
    }

    fn abort_staged_requests(&self) {
        let requests = std::mem::take(&mut self.desktop.borrow_mut().staged);
        self.context.with(|ctx| {
            if let Ok(reply) = global_fn(&ctx, "__apus_desktop_result") {
                for request in requests {
                    let args = (request.id, "ABORTED", "Bridge transaction rejected");
                    if let Err(err) = reply.call::<_, ()>(args).catch(&ctx) {
                        eprintln!("desktop rollback failed: {err}");
                    }
                }
            }
        });
    }

    fn run_bridge<R>(
        &mut self,
        tree: &mut UiTree,
        exec: impl FnOnce(&Ctx<'_>, &mut JobBudget) -> Result<R, JsError>,
    ) -> Result<(bool, R), JsError> {
        if self.exhausted {
            return Err(budget_error());
        }
        let mut budget = JobBudget::default();
        self.interrupts.set(0);
        let (mut changed, result) = self.run_transaction(tree, &mut budget, exec)?;
        while self.runtime.is_job_pending() {
            changed |= self.run_transaction(tree, &mut budget, |_, _| Ok(()))?.0;
        }
        Ok((changed, result))
    }

    fn run_transaction<R>(
        &mut self,
        tree: &mut UiTree,
        budget: &mut JobBudget,
        exec: impl FnOnce(&Ctx<'_>, &mut JobBudget) -> Result<R, JsError>,
    ) -> Result<(bool, R), JsError> {
        self.pending_ops.borrow_mut().clear();
        let snapshot = self.bridge_snapshot();
        self.last_bridge_error.borrow_mut().take();
        let outcome = (|| {
            let result = self.context.with(|ctx| exec(&ctx, budget));
            let jobs = self.drain_jobs(budget);
            if self.interrupts.get() > INTERRUPT_LIMIT {
                return Err(budget_error());
            }
            let result = result?;
            jobs?;
            let changed = self.flush_to_tree(tree)?;
            Ok((changed, result))
        })();
        for round in 0..=ROLLBACK_LIMIT {
            self.context.with(|ctx| {
                if let Ok(finish) = global_fn(&ctx, "__apus_finish_bridge") {
                    if let Err(err) = finish.call::<_, ()>((outcome.is_ok(),)).catch(&ctx) {
                        eprintln!("js bridge cleanup failed: {err}");
                    }
                }
            });
            self.exhausted = budget.used > JOB_LIMIT || self.interrupts.get() > INTERRUPT_LIMIT;
            if outcome.is_ok()
                || self.exhausted
                || (self.desktop.borrow().staged.is_empty() && !self.runtime.is_job_pending())
            {
                break;
            }
            if round == ROLLBACK_LIMIT {
                self.exhausted = true;
                break;
            }
            self.abort_staged_requests();
            if let Err(err) = self.drain_jobs(budget) {
                eprintln!("rollback job failed: {err}");
            }
        }
        if outcome.is_err() {
            self.discard_bridge_state(snapshot);
            self.desktop.borrow_mut().staged.clear();
        } else {
            if self.copied_text.borrow().is_none() {
                *self.copied_text.borrow_mut() = snapshot.copied_text;
            }
            let DesktopQueue { ready, staged } = &mut *self.desktop.borrow_mut();
            ready.append(staged);
        }
        self.plugins.finish(tree, outcome.is_ok());
        if self.exhausted {
            *self.timers.borrow_mut() = Rc::default();
            *self.desktop.borrow_mut() = DesktopQueue::default();
            self.net.borrow_mut().cancel_all();
            return Err(budget_error());
        }
        outcome
    }

    fn run_effect(
        &mut self,
        tree: &mut UiTree,
        exec: impl FnOnce(&Ctx<'_>) -> Result<(), JsError>,
    ) -> Result<bool, JsError> {
        self.run_bridge(tree, |ctx, _| exec(ctx)).map(|(changed, ())| changed)
    }

    fn run_path_dispatch(
        &mut self,
        tree: &mut UiTree,
        exec: impl FnOnce(&Ctx<'_>) -> Result<bool, JsError>,
    ) -> Result<(bool, bool), JsError> {
        self.run_bridge(tree, |ctx, _| exec(ctx))
    }

    fn flush_to_tree(&mut self, tree: &mut UiTree) -> Result<bool, JsError> {
        if let Some(msg) = self.last_bridge_error.borrow_mut().take() {
            self.pending_ops.borrow_mut().clear();
            return Err(JsError::HostBridge(msg));
        }
        let mut ops = self.pending_ops.borrow_mut();
        let result = tree.apply_batch(&ops);
        ops.clear();
        Ok(result?)
    }
}

fn eval_in_ctx(ctx: &Ctx<'_>, name: &str, source: &str, budget: &mut JobBudget) -> Result<(), JsError> {
    let module = Module::declare(ctx.clone(), name, source).catch(ctx).map_err(eval_err)?;
    let (_module, promise) = module.eval().catch(ctx).map_err(eval_err)?;
    loop {
        if let Some(result) = promise.result::<()>() {
            return result.catch(ctx).map_err(eval_err);
        }
        budget.charge()?;
        if !ctx.execute_pending_job() {
            return Err(eval_err(rquickjs::Error::WouldBlock));
        }
    }
}

fn global_fn<'js>(ctx: &Ctx<'js>, name: &str) -> Result<Function<'js>, JsError> {
    ctx.globals().get(name).map_err(|e| JsError::Eval(format!("missing {name}: {e}")))
}

pub(crate) fn get_field<'js, T: rquickjs::FromJs<'js>>(obj: &Object<'js>, op: &str, name: &str) -> Result<T, String> {
    obj.get(name).map_err(|e| format!("{op}.{name}: {e}"))
}

fn xy_object<'js>(ctx: &Ctx<'js>, x: f32, y: f32) -> Result<Object<'js>, JsError> {
    let payload = Object::new(ctx.clone()).map_err(eval_err)?;
    payload.set("x", x).map_err(eval_err)?;
    payload.set("y", y).map_err(eval_err)?;
    Ok(payload)
}

fn dispatch_event<'js>(
    ctx: &Ctx<'js>,
    event_type: &str,
    target: apus_runtime::NodeId,
    listeners: Array<'js>,
    payload: Object<'js>,
) -> Result<bool, JsError> {
    let dispatch = global_fn(ctx, "__apus_dispatch_event")?;
    dispatch.call::<_, bool>((event_type, target.0, listeners, payload)).catch(ctx).map_err(eval_err)
}

fn dispatch_handler<'js>(ctx: &Ctx<'js>, handler: HandlerId, arg: Object<'js>) -> Result<(), JsError> {
    let dispatch = global_fn(ctx, "__apus_dispatch")?;
    dispatch.call::<_, ()>((handler.0, arg)).catch(ctx).map_err(eval_err)?;
    Ok(())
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
