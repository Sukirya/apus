use super::{eval_err, set_fn, JsError, NetworkWake};
use rquickjs::{Ctx, Object};
use std::cell::RefCell;
use std::rc::Rc;

pub(super) enum NetEvent {
    Http(u32),
    WebSocket(u32),
}

#[derive(Default)]
pub(super) struct NetBridge {
    failures: Vec<NetEvent>,
    pub(super) wake: NetworkWake,
}

impl NetBridge {
    pub(super) fn pending(&self) -> bool {
        !self.failures.is_empty()
    }

    pub(super) fn events(&mut self) -> Vec<NetEvent> {
        std::mem::take(&mut self.failures)
    }

    pub(super) fn cancel_all(&mut self) {
        self.failures.clear();
    }
}

pub(super) fn register<'js>(
    ctx: &Ctx<'js>,
    globals: &Object<'js>,
    net: Rc<RefCell<NetBridge>>,
) -> rquickjs::Result<()> {
    for (name, ws) in [("__apus_http_start", false), ("__apus_ws_start", true)] {
        let queue = net.clone();
        set_fn(ctx, globals, name, move |opts: Object<'_>| {
            let id = opts.get("id").unwrap_or(0);
            let mut queue = queue.borrow_mut();
            queue.failures.push(if ws { NetEvent::WebSocket(id) } else { NetEvent::Http(id) });
            queue.wake.notify();
        })?;
    }
    set_fn(ctx, globals, "__apus_http_abort", move |id: u32| {
        net.borrow_mut().failures.retain(|ev| !matches!(ev, NetEvent::Http(key) if *key == id));
    })
}

pub(super) fn net_event_object<'js>(ctx: &Ctx<'js>, event: NetEvent) -> Result<(Object<'js>, bool), JsError> {
    let (id, ws) = match event {
        NetEvent::Http(id) => (id, false),
        NetEvent::WebSocket(id) => (id, true),
    };
    let obj = Object::new(ctx.clone()).map_err(eval_err)?;
    obj.set("type", "error").map_err(eval_err)?;
    obj.set("id", id).map_err(eval_err)?;
    obj.set("message", "network requires Windows WinHTTP in this build").map_err(eval_err)?;
    Ok((obj, ws))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsupported_network_preserves_async_delivery_and_cancellation() {
        let runtime = rquickjs::Runtime::new().unwrap();
        let context = rquickjs::Context::full(&runtime).unwrap();
        let net = Rc::new(RefCell::new(NetBridge::default()));
        context.with(|ctx| {
            register(&ctx, &ctx.globals(), net.clone()).unwrap();
            ctx.eval::<(), _>("__apus_http_start({id:1}); __apus_ws_start({id:2}); __apus_http_abort(1)").unwrap();
            assert!(net.borrow().pending());
            let mut events = net.borrow_mut().events();
            assert_eq!(events.len(), 1);
            let (event, ws) = net_event_object(&ctx, events.pop().unwrap()).unwrap();
            assert!(ws);
            assert_eq!(event.get::<_, u32>("id").unwrap(), 2);
            assert_eq!(event.get::<_, String>("type").unwrap(), "error");
            ctx.eval::<(), _>("__apus_http_start({id:3})").unwrap();
            net.borrow_mut().cancel_all();
            assert!(!net.borrow().pending());
        });
    }
}
