use apus_js::JsEngine;
use apus_platform::{Key, WindowHandle};
use apus_runtime::{HandlerId, InputDispatch, KeyAction, NodeId, UiTree};

pub struct HandlerDispatch {
    pub node: NodeId,
    pub handler: HandlerId,
    pub result: Result<bool, String>,
    pub prevented: bool,
}

pub fn drain_observer_events(engine: &mut JsEngine, tree: &mut UiTree) -> Result<bool, String> {
    engine.drain_observers(tree).map_err(|e| e.to_string())
}

pub fn dispatch_boundaries(engine: &mut JsEngine, tree: &mut UiTree, position: Option<(f32, f32)>, (x, y): (f32, f32)) {
    for (name, path) in tree.pointer_boundaries(position) {
        if let Err(err) = engine.dispatch_pointer_event_path(name, &path, x, y, tree) {
            eprintln!("js {name} handler error: {err}");
        }
    }
}

pub fn dispatch_pointer_down(engine: &mut JsEngine, tree: &mut UiTree, x: f32, y: f32) -> Option<HandlerDispatch> {
    let (path, outside) = tree.dispatch_pointer_down_path(x, y);
    let mut outside_changed = false;
    if !outside.is_empty() {
        match engine.dispatch_outside_targets(&outside, x, y, tree) {
            Ok(c) => outside_changed = c,
            Err(err) => {
                let first = outside[0];
                return Some(HandlerDispatch {
                    node: first.node,
                    handler: first.handler,
                    result: Err(err.to_string()),
                    prevented: false,
                });
            }
        }
    }
    if let Some(path) = path {
        let first = path.listeners[0];
        let res = engine.dispatch_pointer_event_path("pointerdown", &path, x, y, tree);
        let (result, prevented) = match res {
            Ok((changed, prevented)) => (Ok(changed || outside_changed), prevented),
            Err(e) => (Err(e.to_string()), false),
        };
        return Some(HandlerDispatch { node: first.node, handler: first.handler, result, prevented });
    }
    outside.first().map(|first| HandlerDispatch {
        node: first.node,
        handler: first.handler,
        result: Ok(outside_changed),
        prevented: false,
    })
}

pub fn dispatch_click(engine: &mut JsEngine, tree: &mut UiTree, x: f32, y: f32) -> Option<HandlerDispatch> {
    let path = tree.dispatch_click_path(x, y)?;
    let first = path.listeners[0];
    let (result, prevented) = match engine.dispatch_pointer_event_path("click", &path, x, y, tree) {
        Ok((changed, prevented)) => (Ok(changed), prevented),
        Err(e) => (Err(e.to_string()), false),
    };
    Some(HandlerDispatch { node: first.node, handler: first.handler, result, prevented })
}

pub fn dispatch_press(engine: &mut JsEngine, tree: &mut UiTree, x: f32, y: f32) -> Result<(), String> {
    let mut prevented = false;
    if let Some(dispatch) = dispatch_pointer_down(engine, tree, x, y) {
        prevented = dispatch.prevented;
        dispatch.result?;
    }
    if !prevented {
        if let Some(dispatch) = dispatch_click(engine, tree, x, y) {
            dispatch.result?;
        }
    }
    let _ = drain_observer_events(engine, tree)?;
    Ok(())
}

pub fn dispatch_handler_arg(
    engine: &mut JsEngine,
    tree: &mut UiTree,
    handler: HandlerId,
    value: &str,
) -> Result<(), String> {
    engine.dispatch_handler_arg(handler, Some(value), tree).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn dispatch_key_down(engine: &mut JsEngine, tree: &mut UiTree, label: &str) -> Result<(bool, bool), String> {
    if let Some((path, key)) = tree.dispatch_key_down_path(label) {
        return engine.dispatch_key_event_path(&path, &key, tree).map_err(|e| e.to_string());
    }
    Ok((false, false))
}

const KEY_ACTIONS: &[(Key, KeyAction)] = &[
    (Key::Backspace, KeyAction::Backspace),
    (Key::Delete, KeyAction::Delete),
    (Key::Enter, KeyAction::Enter),
    (Key::InsertNewline, KeyAction::InsertNewline),
    (Key::Left, KeyAction::Left),
    (Key::Right, KeyAction::Right),
    (Key::Up, KeyAction::Up),
    (Key::Down, KeyAction::Down),
    (Key::Home, KeyAction::Home),
    (Key::End, KeyAction::End),
    (Key::Escape, KeyAction::Escape),
    (Key::Tab, KeyAction::Tab { backwards: false }),
    (Key::ShiftTab, KeyAction::Tab { backwards: true }),
    (Key::SelectAll, KeyAction::SelectAll),
    (Key::Undo, KeyAction::Undo),
    (Key::Redo, KeyAction::Redo),
];

pub fn key_action(key: Key) -> Option<KeyAction> {
    KEY_ACTIONS.iter().find(|(k, _)| *k == key).map(|(_, action)| *action)
}

pub fn key_label(key: Key) -> &'static str {
    match key {
        Key::Copy => "copy",
        Key::Cut => "cut",
        Key::Paste => "paste",
        Key::Space => "space",
        _ => key_action(key).map_or("key", |action| action.label()),
    }
}

pub fn handle_input_dispatch(
    dispatch: InputDispatch,
    label: &str,
    engine: &mut JsEngine,
    tree: &mut UiTree,
    wh: &WindowHandle,
) {
    match dispatch {
        InputDispatch::None => {}
        InputDispatch::RedrawOnly => wh.request_redraw(),
        InputDispatch::Callback { handler, value, .. } => {
            if let Err(err) = dispatch_handler_arg(engine, tree, handler, &value) {
                eprintln!("js {label} handler error: {err}");
            }
            if let Some(text) = engine.take_copied_text() {
                wh.set_clipboard_text(&text);
            }
            wh.request_redraw();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_actions_and_labels_cover_editing_keys() {
        assert_eq!(key_action(Key::Enter), Some(KeyAction::Enter));
        assert_eq!(key_action(Key::Tab), Some(KeyAction::Tab { backwards: false }));
        assert_eq!(key_action(Key::ShiftTab), Some(KeyAction::Tab { backwards: true }));
        assert_eq!(key_action(Key::Copy), None);
        assert_eq!(key_label(Key::Enter), "enter");
        assert_eq!(key_label(Key::Space), "space");
        assert_eq!(key_label(Key::ShiftTab), "shift+tab");
        assert_eq!(key_label(Key::Copy), "copy");
    }
}
