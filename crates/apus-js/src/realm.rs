use crate::{eval_err, global_fn, init_err, set_fn, JsEngine, JsError};
use apus_runtime::scope::{ScopeError, ViewScope};
use apus_runtime::{HandlerId, NodeId, TreeOp, UiTree};
use rquickjs::{CatchResultExt, Context, Runtime};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, VecDeque};
use std::rc::Rc;
use std::time::{Duration, Instant};

#[derive(Debug, PartialEq, Eq)]
pub enum Message {
    Request { subject: String, id: u32, token: String, body: String },
    Cancel { subject: String, id: u32 },
}

pub struct PluginRealm {
    context: Context,
    runtime: Runtime,
    deadline: Rc<Cell<Instant>>,
    messages: Rc<RefCell<VecDeque<Message>>>,
    pending: Rc<RefCell<BTreeSet<u32>>>,
}

impl PluginRealm {
    pub fn new(subject: String) -> Result<Self, JsError> {
        let runtime = Runtime::new().map_err(init_err)?;
        runtime.set_memory_limit(16 * 1024 * 1024);
        runtime.set_max_stack_size(512 * 1024);
        let context = Context::full(&runtime).map_err(init_err)?;
        let deadline = Rc::new(Cell::new(Instant::now() + Duration::from_secs(1)));
        let until = deadline.clone();
        runtime.set_interrupt_handler(Some(Box::new(move || Instant::now() >= until.get())));
        let messages = Rc::new(RefCell::new(VecDeque::new()));
        let pending = Rc::new(RefCell::new(BTreeSet::new()));
        let queue = messages.clone();
        let live = pending.clone();
        context
            .with(|ctx| {
                set_fn(&ctx, &ctx.globals(), "__send", move |id: u32, token: String, body: String, cancel: bool| {
                    let mut q = queue.borrow_mut();
                    let mut active = live.borrow_mut();
                    if cancel {
                        if !active.remove(&id) {
                            return false;
                        }
                        q.push_back(Message::Cancel { subject: subject.clone(), id });
                    } else {
                        if token.is_empty()
                            || token.len() > 1024
                            || body.len() > 262144
                            || q.len() >= 64
                            || active.len() >= 64
                            || !active.insert(id)
                        {
                            return false;
                        }
                        q.push_back(Message::Request { subject: subject.clone(), id, token, body });
                    }
                    true
                })
            })
            .map_err(init_err)?;
        let realm = Self { context, runtime, deadline, messages, pending };
        realm.eval(include_str!("realm.js"))?;
        Ok(realm)
    }

    fn start(&self) {
        self.deadline.set(Instant::now() + Duration::from_millis(100));
    }
    fn drain_jobs(&self) -> Result<(), JsError> {
        for _ in 0..1024 {
            if !self.runtime.execute_pending_job().map_err(eval_err)? {
                return Ok(());
            }
            if Instant::now() >= self.deadline.get() {
                break;
            }
        }
        Err(eval_err("plugin job quota exceeded"))
    }
    pub fn eval(&self, source: &str) -> Result<(), JsError> {
        self.start();
        self.context.with(|ctx| ctx.eval::<(), _>(source).catch(&ctx).map_err(eval_err))?;
        self.drain_jobs()
    }
    pub fn take_messages(&self) -> Vec<Message> {
        self.messages.borrow_mut().drain(..).collect()
    }
    pub fn complete(&self, id: u32, result: Result<String, String>) -> Result<bool, JsError> {
        if !self.pending.borrow_mut().remove(&id) {
            return Ok(false);
        }
        self.start();
        let ok = result.is_ok();
        let value = result.unwrap_or_else(|e| e);
        self.context
            .with(|ctx| global_fn(&ctx, "__reply")?.call::<_, ()>((id, ok, value)).catch(&ctx).map_err(eval_err))?;
        self.drain_jobs()?;
        Ok(true)
    }
}

impl JsEngine {
    pub fn decode_view_ops(&self, json: &str) -> Result<Vec<TreeOp>, JsError> {
        if json.len() > 262144 {
            return Err(eval_err("view message quota exceeded"));
        }
        self.context.with(|ctx| {
            let value = ctx.json_parse(json).catch(&ctx).map_err(eval_err)?;
            let array = value.as_array().ok_or_else(|| eval_err("expected view op array"))?;
            crate::ops::parse_ops_array(array).map_err(eval_err)
        })
    }
}

pub struct PluginView {
    realm: PluginRealm,
    scope: ViewScope,
}

#[derive(Debug)]
pub enum MountError {
    Realm(JsError),
    View(ScopeError),
}

impl PluginView {
    pub fn mount(
        tree: &mut UiTree,
        slot: NodeId,
        version: u16,
        subject: String,
        source: &str,
    ) -> Result<Self, MountError> {
        let realm = PluginRealm::new(subject).map_err(MountError::Realm)?;
        realm.eval(source).map_err(MountError::Realm)?;
        let scope = ViewScope::mount(tree, slot, version).map_err(MountError::View)?;
        Ok(Self { realm, scope })
    }
    pub fn root(&self) -> NodeId {
        self.scope.root()
    }
    pub fn dispatch(&self, handler: HandlerId, payload: &str) -> Result<bool, JsError> {
        let Some(local) = self.scope.local_handler(handler) else {
            return Ok(false);
        };
        self.realm.start();
        self.realm.context.with(|ctx| {
            global_fn(&ctx, "__deliver")?.call::<_, ()>((local.0, payload)).catch(&ctx).map_err(eval_err)
        })?;
        self.realm.drain_jobs()?;
        Ok(true)
    }
    pub fn flush(
        &mut self,
        engine: &JsEngine,
        tree: &mut UiTree,
        mut authorize: impl FnMut(&str, &str) -> bool,
    ) -> Result<bool, JsError> {
        self.flush_pending(engine, tree, &mut authorize, usize::MAX)
    }
    fn flush_pending(
        &mut self,
        engine: &JsEngine,
        tree: &mut UiTree,
        authorize: &mut dyn FnMut(&str, &str) -> bool,
        limit: usize,
    ) -> Result<bool, JsError> {
        let mut changed = false;
        let count = self.realm.messages.borrow().len().min(limit);
        for _ in 0..count {
            let Some(message) = self.realm.messages.borrow_mut().pop_front() else { break };
            let Message::Request { subject, id, token, body } = message else {
                continue;
            };
            if !self.realm.pending.borrow().contains(&id) {
                continue;
            }
            let result = if authorize(&subject, &token) {
                engine
                    .decode_view_ops(&body)
                    .map_err(|e| e.to_string())
                    .and_then(|ops| self.scope.apply(tree, &ops).map_err(|e| format!("{e:?}")))
            } else {
                Err("Unauthorized".into())
            };
            changed |= matches!(result, Ok(true));
            self.realm.complete(id, result.map(|applied| applied.to_string()))?;
        }
        Ok(changed)
    }
    pub fn unmount(self, tree: &mut UiTree) -> Result<bool, ScopeError> {
        self.scope.unmount(tree)
    }
}

struct QueuedEvent {
    handler: HandlerId,
    node: Option<NodeId>,
    payload: String,
}

type Authorize = Box<dyn FnMut(&str, &str) -> bool>;

struct Mounted {
    view: PluginView,
    authorize: Authorize,
    events: Vec<QueuedEvent>,
}

#[derive(Default)]
pub(super) struct Plugins {
    views: std::collections::BTreeMap<NodeId, Mounted>,
    staged: Rc<RefCell<Vec<QueuedEvent>>>,
}

impl Plugins {
    pub(super) fn register<'js>(
        &self,
        ctx: &rquickjs::Ctx<'js>,
        globals: &rquickjs::Object<'js>,
    ) -> rquickjs::Result<()> {
        let staged = self.staged.clone();
        set_fn(ctx, globals, "__apus_plugin_event", move |id: u32, node: Option<u32>, payload: String| {
            let mut events = staged.borrow_mut();
            if events.len() < 256 && payload.len() <= 65536 {
                events.push(QueuedEvent { handler: HandlerId(id), node: node.map(NodeId), payload });
            }
        })
    }

    pub(super) fn finish(&mut self, tree: &UiTree, committed: bool) {
        self.views.retain(|_, mounted| mounted.view.scope.mounted(tree));
        for event in self.staged.borrow_mut().drain(..) {
            if committed {
                if let Some(mounted) = self.views.get_mut(&NodeId(event.handler.0 & 0xffff0000)) {
                    if mounted.events.len() < 256 {
                        mounted.events.push(event);
                    }
                }
            }
        }
    }

    pub(super) fn pending(&self) -> bool {
        self.views.values().any(|m| !m.events.is_empty() || !m.view.realm.messages.borrow().is_empty())
    }
}

impl JsEngine {
    pub fn mount_plugin(
        &mut self,
        tree: &mut UiTree,
        slot: NodeId,
        version: u16,
        subject: String,
        source: &str,
        authorize: impl FnMut(&str, &str) -> bool + 'static,
    ) -> Result<NodeId, MountError> {
        let view = PluginView::mount(tree, slot, version, subject, source)?;
        let root = view.root();
        self.plugins.views.insert(root, Mounted { view, authorize: Box::new(authorize), events: Vec::new() });
        Ok(root)
    }

    pub fn unmount_plugin(&mut self, tree: &mut UiTree, root: NodeId) -> Result<bool, ScopeError> {
        let mounted = self.plugins.views.remove(&root).ok_or(ScopeError::InvalidReference)?;
        mounted.view.unmount(tree)
    }

    pub(super) fn poll_plugins(&mut self, tree: &mut UiTree) -> bool {
        let mut changed = false;
        let mut views = std::mem::take(&mut self.plugins.views);
        views.retain(|root, mounted| {
            let view = &mut mounted.view;
            if !view.scope.mounted(tree) {
                return false;
            }
            let result = (|| {
                let count = mounted.events.len().min(8);
                for event in mounted.events.drain(..count) {
                    if view.scope.has_listener(tree, event.handler, event.node) {
                        view.dispatch(event.handler, &event.payload)?;
                    }
                }
                view.flush_pending(self, tree, &mut mounted.authorize, 8)
            })();
            match result {
                Ok(update) => {
                    changed |= update;
                    true
                }
                Err(error) => {
                    eprintln!("plugin {root:?} stopped: {error}");
                    changed |= tree.apply_batch(&[TreeOp::Remove { id: *root }]).unwrap_or(false);
                    false
                }
            }
        });
        self.plugins.views = views;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejected_host_transaction_discards_events_and_faults_are_local() {
        let mut engine = JsEngine::new().unwrap();
        let mut tree = UiTree::new();
        engine
            .eval_module("host.js", "import {mount, View} from '@apus/runtime'; mount(()=>View({}));", &mut tree)
            .unwrap();
        let slot = tree.root().unwrap();
        let source = r#"
            bridge.request('ui',JSON.stringify([{op:'setEvent',id:0,event:'click',handler:8}]));
            bridge.onEvent(()=>{throw Error('failed callback')});
        "#;
        let [a, b] = ["a", "b"].map(|name| {
            engine.mount_plugin(&mut tree, slot, 1, name.into(), source, |_, token| token == "ui").unwrap()
        });
        engine.poll_timers(&mut tree).unwrap();
        let handler = tree.node_snapshot(a).unwrap().events[0].1;
        let failed = format!("__apus_dispatch({}, 'click'); throw Error('abort');", handler.0);
        assert!(engine.eval_module("abort.js", &failed, &mut tree).is_err());
        assert!(!engine.plugins.pending());
        engine.dispatch_handler(handler, &mut tree).unwrap();
        assert!(engine.poll_timers(&mut tree).unwrap());
        assert!(tree.node_snapshot(a).is_none());
        assert!(tree.node_snapshot(b).is_some());
        assert!(tree.node_snapshot(slot).is_some());
    }

    #[test]
    fn scheduled_plugins_route_scoped_events_and_drop_pending_on_unmount() {
        use apus_runtime::{EventPath, EventTarget};
        let mut engine = JsEngine::new().unwrap();
        let mut tree = UiTree::new();
        engine
            .eval_module("host.js", "import {mount, View} from '@apus/runtime'; mount(()=>View({}));", &mut tree)
            .unwrap();
        let slot = tree.root().unwrap();
        let source = r#"
            const post = ops => bridge.request('ui',JSON.stringify(ops));
            post([{op:'create',id:1,kind:'text'}, {op:'setText',id:1,text:'ready'},
              {op:'setEvent',id:1,event:'click',handler:7}, {op:'appendChild',parent:0,child:1}]);
            bridge.onEvent((id,data)=>{
              const event = JSON.parse(data);
              post([{op:'setText',id:1,text:[id,event.type,event.target,event.currentTarget].join('/')}]);
            });
        "#;
        let roots = ["a", "b"].map(|name| {
            engine.mount_plugin(&mut tree, slot, 1, name.into(), source, move |s, t| s == name && t == "ui").unwrap()
        });
        assert!(engine.next_timer_delay().is_some());
        assert!(engine.poll_timers(&mut tree).unwrap());
        let children = roots.map(|root| tree.node_snapshot(root).unwrap().children[0]);
        for node in children {
            let handler = tree.node_snapshot(node).unwrap().events[0].1;
            let path = EventPath { target: node, listeners: vec![EventTarget { node, handler }] };
            engine.dispatch_pointer_event_path("click", &path, 1., 2., &mut tree).unwrap();
            assert_eq!(tree.node_text(node), Some("ready"));
        }
        engine.unmount_plugin(&mut tree, roots[0]).unwrap();
        let mounted = &engine.plugins.views[&roots[1]];
        assert_eq!(mounted.events.len(), 1);
        assert_eq!(mounted.events[0].node, Some(children[1]));
        assert!(engine.poll_timers(&mut tree).unwrap());
        assert_eq!(tree.node_text(children[1]), Some("7/click/1/1"));
        assert!(tree.node_snapshot(children[0]).is_none());
        assert!(engine.next_timer_delay().is_none());
    }
    #[test]
    fn plugin_view_authorization_events_and_unload() {
        let engine = JsEngine::new().unwrap();
        let mut tree = UiTree::new();
        let slot = NodeId(1);
        tree.apply_batch(&[
            TreeOp::Create { id: slot, kind: apus_runtime::NodeKind::View },
            TreeOp::SetRoot { id: slot },
        ])
        .unwrap();
        let mut view = PluginView::mount(
            &mut tree,
            slot,
            1,
            "chat".into(),
            r#"
            const post = (token,ops) => bridge.request(token,JSON.stringify(ops));
            post('ui', [{op:'create',id:1,kind:'text'}, {op:'setText',id:1,text:'start'},
              {op:'setEvent',id:1,event:'click',handler:42}, {op:'appendChild',parent:0,child:1}]);
            post('denied', [{op:'remove',id:1}]).promise.catch(()=>{});
            post('ui', [{op:'remove',id:1}]).cancel();
            bridge.onEvent((handler,payload)=>post('ui',[{op:'setText',id:1,text:handler+payload}]));
        "#,
        )
        .unwrap();
        let authorize = |subject: &str, token: &str| subject == "chat" && token == "ui";
        assert!(view.flush(&engine, &mut tree, authorize).unwrap());
        let child = tree.node_snapshot(view.root()).unwrap().children[0];
        assert_eq!(tree.node_text(child), Some("start"));
        let handler = tree.node_snapshot(child).unwrap().events[0].1;
        assert!(!view.dispatch(HandlerId(42), "outside").unwrap());
        assert!(view.dispatch(handler, "click").unwrap());
        view.flush(&engine, &mut tree, authorize).unwrap();
        assert_eq!(tree.node_text(child), Some("42click"));
        view.unmount(&mut tree).unwrap();
        assert_eq!(tree.node_count(), 1);
    }

    #[test]
    fn isolated_calls_and_cancellation() {
        let a = PluginRealm::new("a".into()).unwrap();
        let b = PluginRealm::new("b".into()).unwrap();
        a.eval("globalThis.privateValue = 1; bridge.request('cap','one').promise.then(x=>bridge.request('cap',x))")
            .unwrap();
        b.eval("if ('privateValue' in globalThis || 'fetch' in globalThis || '__apus_commit' in globalThis) throw Error(); const call=bridge.request('t','x'); call.promise.catch(()=>{});call.cancel()").unwrap();
        assert!(matches!(&b.take_messages()[..], [Message::Request { .. }, Message::Cancel { id: 1, .. }]));
        assert!(!b.complete(1, Ok(String::new())).unwrap());
        drop(b);
        assert_eq!(
            a.take_messages(),
            [Message::Request { subject: "a".into(), id: 1, token: "cap".into(), body: "one".into() }]
        );
        assert!(a.complete(1, Ok("two".into())).unwrap());
        assert!(matches!(&a.take_messages()[..],[Message::Request{body,..}] if body=="two"));
    }
}
