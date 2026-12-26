use apus_js::JsEngine;
use apus_platform::{AccessibleAction, AccessibleNode};
use apus_runtime::{EventKind, EventPath, EventTarget, NodeId, NodeKind, NodeSnapshot, UiTree};

#[derive(Default)]
pub(super) struct AccessibilityCache {
    published: Option<(u64, Option<NodeId>, f32, bool)>,
}

impl AccessibilityCache {
    pub(super) fn needs_update(&mut self, tree: &UiTree, scale: f32, active: bool, dirty_before_tick: bool) -> bool {
        let stamp = (tree.layout_generation(), tree.focused(), scale, active);
        self.published.replace(stamp) != Some(stamp) || dirty_before_tick
    }
}

fn hidden(node: &NodeSnapshot) -> bool {
    node.style.layout.display == apus_style::Display::None
        || node.aria.iter().any(|(k, v)| k == "hidden" && v.eq_ignore_ascii_case("true"))
}

pub(super) fn focus_name(tree: &UiTree) -> Option<String> {
    let node = tree.node_snapshot(tree.focused()?)?;
    let mut parent = node.parent;
    while let Some(id) = parent {
        let ancestor = tree.node_snapshot(id)?;
        if hidden(&ancestor) {
            return None;
        }
        parent = ancestor.parent;
    }
    let mut pending = vec![node];
    let mut words = Vec::new();
    while let Some(current) = pending.pop() {
        if hidden(&current) {
            continue;
        }
        let label = current.aria.iter().find(|(k, v)| k == "label" && !v.trim().is_empty());
        let text = match (label, current.kind) {
            (Some((_, value)), _) => Some(value.as_str()),
            (_, NodeKind::Input) => current.placeholder.as_deref(),
            (_, NodeKind::Text) => current.text.as_deref(),
            _ => None,
        };
        if let Some(s) = text {
            words.extend(s.split_whitespace().map(str::to_owned));
        } else if current.kind == NodeKind::View {
            pending.extend(current.children.iter().rev().filter_map(|&id| tree.node_snapshot(id)));
        }
    }
    (!words.is_empty()).then(|| words.join(" ").replace('\0', " "))
}

fn aria<'a>(n: &'a NodeSnapshot, key: &str) -> Option<&'a str> {
    n.aria.iter().find(|(k, _)| k == key).map(|(_, v)| v.trim())
}
fn flag(n: &NodeSnapshot, key: &str) -> Option<bool> {
    let value = aria(n, key)?;
    if value.eq_ignore_ascii_case("true") {
        Some(true)
    } else if value.eq_ignore_ascii_case("false") {
        Some(false)
    } else {
        None
    }
}
fn listens(n: &NodeSnapshot, event: EventKind) -> bool {
    n.events.iter().any(|(kind, _)| *kind == event)
}
fn can_focus(n: &NodeSnapshot, focused: bool) -> bool {
    focused
        || n.kind == NodeKind::Input
        || listens(n, EventKind::KeyDown)
        || listens(n, EventKind::Focus)
        || matches!(
            n.role.as_deref(),
            Some("button" | "checkbox" | "switch" | "radio" | "option" | "tab" | "menuitem" | "link" | "combobox")
        )
}

pub(super) fn controls(tree: &UiTree, scale: f32) -> Vec<AccessibleNode> {
    let mut result: Vec<AccessibleNode> = vec![];
    let Some(root) = tree.active_focus_trap().or_else(|| tree.root()) else { return result };
    let mut ancestor = tree.node_snapshot(root).and_then(|n| n.parent);
    while let Some(id) = ancestor {
        let Some(n) = tree.node_snapshot(id) else { return result };
        if hidden(&n) || n.disabled || flag(&n, "disabled") == Some(true) {
            return result;
        }
        ancestor = n.parent;
    }
    let mut stack = vec![(root, None::<usize>, false, false)];
    while let Some((id, parent, inherited_disabled, collect_text)) = stack.pop() {
        let Some(n) = tree.node_snapshot(id) else { continue };
        if hidden(&n) {
            continue;
        }
        let disabled = inherited_disabled || n.disabled || flag(&n, "disabled") == Some(true);
        let focused = tree.focused() == Some(id);
        let clickable = listens(&n, EventKind::Click);
        let focusable = can_focus(&n, focused);
        let label = aria(&n, "label").filter(|v| !v.is_empty());
        let role = n.role.as_deref().filter(|r| !matches!(*r, "none" | "presentation" | ""));
        let name = label
            .or(match n.kind {
                NodeKind::Input => n.placeholder.as_deref(),
                NodeKind::Text => n.text.as_deref(),
                _ => None,
            })
            .unwrap_or_default()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .replace('\0', " ");
        if let Some(index) = parent {
            if n.kind == NodeKind::Text
                && !clickable
                && !focusable
                && role.is_none()
                && is_leaf_role(&result[index].role)
            {
                if collect_text && !name.is_empty() {
                    let dest = &mut result[index].name;
                    if !dest.is_empty() {
                        dest.push(' ');
                    }
                    dest.push_str(&name);
                }
                continue;
            }
        }
        let expose = n.kind != NodeKind::View || role.is_some() || label.is_some() || clickable || focusable;
        let (parent, collect_text) = if expose {
            let role = role.unwrap_or(match n.kind {
                NodeKind::Input => "textbox",
                NodeKind::Text => "text",
                NodeKind::Image => "img",
                NodeKind::View if clickable => "button",
                _ => "group",
            });
            let bounds = tree
                .node_rect(id)
                .map(|r| [r.x, r.y, r.w, r.h].map(|v| (v * scale).round() as i32))
                .unwrap_or_default();
            let checked = flag(&n, "checked").or_else(|| flag(&n, "pressed"));
            let radio = matches!(role, "radio" | "menuitemradio");
            result.push(AccessibleNode {
                id: id.0,
                parent: parent.map(|p| result[p].id),
                role: role.into(),
                name,
                bounds,
                disabled,
                focused,
                focusable,
                clickable,
                checked: if radio { None } else { checked },
                mixed: matches!(aria(&n, "checked").or_else(|| aria(&n, "pressed")), Some("mixed")),
                selected: if radio { checked } else { flag(&n, "selected") },
                expanded: flag(&n, "expanded"),
                read_only: flag(&n, "readonly") == Some(true),
                required: flag(&n, "required") == Some(true),
            });
            (Some(result.len() - 1), label.is_none())
        } else {
            (parent, collect_text)
        };
        stack.extend(n.children.iter().rev().map(|&child| (child, parent, disabled, collect_text)));
    }
    result
}
fn is_leaf_role(role: &str) -> bool {
    matches!(
        role,
        "button"
            | "checkbox"
            | "switch"
            | "radio"
            | "option"
            | "tab"
            | "link"
            | "menuitem"
            | "menuitemcheckbox"
            | "menuitemradio"
            | "heading"
            | "tooltip"
            | "status"
    )
}

pub(super) fn perform(
    engine: &mut JsEngine,
    tree: &mut UiTree,
    id: u32,
    action: AccessibleAction,
) -> Result<bool, String> {
    let target = NodeId(id);
    let Some(n) = tree.node_snapshot(target) else { return Ok(false) };
    let Some(scope) = tree.active_focus_trap().or_else(|| tree.root()) else { return Ok(false) };
    let mut in_scope = false;
    let mut cursor = Some(n.clone());
    let mut listeners = vec![];
    while let Some(node) = cursor {
        if hidden(&node) || node.disabled || flag(&node, "disabled") == Some(true) {
            return Ok(false);
        }
        if !in_scope {
            if let Some(&(_, handler)) = node.events.iter().find(|(kind, _)| *kind == EventKind::Click) {
                listeners.push(EventTarget { node: node.id, handler });
            }
            in_scope = node.id == scope;
        }
        cursor = node.parent.and_then(|p| tree.node_snapshot(p));
    }
    if !in_scope {
        return Ok(false);
    }
    if action == AccessibleAction::Focus {
        return Ok(can_focus(&n, tree.focused() == Some(target))
            && tree.focused() != Some(target)
            && tree.set_focus(Some(target)));
    }
    if !listens(&n, EventKind::Click) {
        return Ok(false);
    }
    let applicable = match action {
        AccessibleAction::Select => flag(&n, "selected").or_else(|| flag(&n, "checked")) == Some(false),
        AccessibleAction::Expand => flag(&n, "expanded") == Some(false),
        AccessibleAction::Collapse => flag(&n, "expanded") == Some(true),
        AccessibleAction::Toggle => aria(&n, "checked").is_some() || aria(&n, "pressed").is_some(),
        AccessibleAction::Invoke => true,
        AccessibleAction::Focus => false,
    };
    if !applicable {
        return Ok(false);
    }
    let (x, y) = tree.node_rect(target).map(|r| (r.x + r.w * 0.5, r.y + r.h * 0.5)).unwrap_or_default();
    let path = EventPath { target, listeners };
    engine
        .dispatch_pointer_event_path("click", &path, x, y, tree)
        .map(|(changed, _)| changed)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use apus_runtime::TreeOp::*;

    #[test]
    fn cached_frames_skip_automation_but_keep_aria_only_updates() {
        let mut tree = UiTree::new();
        let id = NodeId(1);
        tree.apply_batch(&[Create { id, kind: NodeKind::View }, SetRoot { id }]).unwrap();
        tree.layout(200., 100.);
        let mut cache = AccessibilityCache::default();
        assert!(cache.needs_update(&tree, 1., false, false));
        assert!(cache.needs_update(&tree, 1., true, false));
        for _ in 0..120 {
            let dirty = tree.is_dirty();
            tree.tick_animations(16.);
            tree.layout(200., 100.);
            assert!(!cache.needs_update(&tree, 1., true, dirty));
        }
        tree.apply_batch(&[SetAria { id, key: "label".into(), value: Some("New".into()) }]).unwrap();
        let dirty = tree.is_dirty();
        tree.layout(200., 100.);
        assert!(cache.needs_update(&tree, 1., true, dirty));
        assert!(cache.needs_update(&tree, 1.5, true, false));
        tree.layout(320., 100.);
        assert!(cache.needs_update(&tree, 1.5, true, false));
    }

    #[test]
    fn focus_trap_rejects_background_actions_and_stops_bubbling() {
        let mut tree = UiTree::new();
        let mut engine = JsEngine::new().unwrap();
        engine
            .eval_module(
                "trap.js",
                r#"
            import { Text, View, mount, signal } from "@apus/runtime";
            const status = signal("Inside");
            mount(() => View({onClick:()=>status.set("escaped"),children:[
                View({role:"button",focusable:true,"aria-label":"Behind",onClick:()=>status.set("background")}),
                View({trapFocus:true,children:[
                    View({role:"button",focusable:true,onClick:()=>status.set("Clicked"),
                        children:[Text({get children(){return status()}})]})
                ]})
            ]}));
        "#,
                &mut tree,
            )
            .unwrap();
        let behind = tree.snapshot_tree().into_iter().find(|n| aria(n, "label") == Some("Behind")).unwrap().id;
        let inside = tree.focused().unwrap();
        assert!(controls(&tree, 1.).iter().all(|n| n.id != behind.0 || n.disabled));
        for action in [AccessibleAction::Focus, AccessibleAction::Invoke] {
            assert!(!perform(&mut engine, &mut tree, behind.0, action).unwrap());
        }
        assert_eq!(tree.focused(), Some(inside));
        assert_eq!(focus_name(&tree).as_deref(), Some("Inside"));
        perform(&mut engine, &mut tree, inside.0, AccessibleAction::Invoke).unwrap();
        assert_eq!(focus_name(&tree).as_deref(), Some("Clicked"));
    }

    #[test]
    fn controls_dispatch_to_js_and_revalidate_disabled_ancestors() {
        let mut tree = UiTree::new();
        let mut engine = JsEngine::new().unwrap();
        engine
            .eval_module(
                "accessible.js",
                r#"
            import { Text, View, mount, signal } from "@apus/runtime";
            const status = signal("Ready");
            mount(() => View({role:"group",onClick:()=>status.set("bubbled"),children:[
                View({children:[View({role:"checkbox",focusable:true,"aria-checked":"false",
                    style:{width:90,height:30},onClick:(e)=>{e.stopPropagation();status.set("Done")},
                    children:[Text({get children(){return status()}})]})]}),
                View({"aria-hidden":true,children:[Text({children:"secret"})]})
            ]}));
        "#,
                &mut tree,
            )
            .unwrap();
        tree.layout(300., 200.);
        let nodes = controls(&tree, 2.);
        assert_eq!(nodes.len(), 2);
        let id = nodes[1].id;
        assert_eq!(nodes[1].parent, Some(nodes[0].id));
        assert_eq!(nodes[1].name, "Ready");
        assert_eq!(nodes[1].checked, Some(false));
        assert_eq!(nodes[1].bounds[2], 180);
        assert!(perform(&mut engine, &mut tree, id, AccessibleAction::Focus).unwrap());
        assert_eq!(tree.focused(), Some(NodeId(id)));
        perform(&mut engine, &mut tree, id, AccessibleAction::Toggle).unwrap();
        assert_eq!(controls(&tree, 1.)[1].name, "Done");
        tree.apply_batch(&[SetDisabled { id: NodeId(nodes[0].id), disabled: true }]).unwrap();
        assert!(controls(&tree, 1.)[1].disabled);
        assert!(!perform(&mut engine, &mut tree, id, AccessibleAction::Invoke).unwrap());
    }

    #[test]
    fn focus_name_follows_labels_hidden_ancestors_and_blur() {
        let mut tree = UiTree::new();
        let (root, id, child) = (NodeId(1), NodeId(2), NodeId(3));
        tree.apply_batch(&[
            Create { id: root, kind: NodeKind::View },
            SetRoot { id: root },
            Create { id, kind: NodeKind::View },
            AppendChild { parent: root, child: id },
            SetFocusable { id, focusable: true },
            Create { id: child, kind: NodeKind::Text },
            AppendChild { parent: id, child },
            SetText { id: child, text: "  Save  changes ".into() },
        ])
        .unwrap();
        tree.set_focus(Some(id));
        assert_eq!(focus_name(&tree).as_deref(), Some("Save changes"));
        tree.apply_batch(&[SetAria { id, key: "label".into(), value: Some("保存".into()) }]).unwrap();
        assert_eq!(focus_name(&tree).as_deref(), Some("保存"));
        tree.apply_batch(&[SetAria { id: root, key: "hidden".into(), value: Some("true".into()) }]).unwrap();
        assert_eq!(focus_name(&tree), None);
        tree.apply_batch(&[SetAria { id: root, key: "hidden".into(), value: None }]).unwrap();
        tree.set_focus(None);
        assert_eq!(focus_name(&tree), None);
    }

    #[test]
    fn input_value_is_never_the_name() {
        let mut tree = UiTree::new();
        let id = NodeId(1);
        tree.apply_batch(&[
            Create { id, kind: NodeKind::Input },
            SetRoot { id },
            SetText { id, text: "private".into() },
        ])
        .unwrap();
        tree.set_focus(Some(id));
        assert_eq!(focus_name(&tree), None);
        tree.apply_batch(&[SetPlaceholder { id, text: "Search".into() }]).unwrap();
        assert_eq!(focus_name(&tree).as_deref(), Some("Search"));
    }
}
