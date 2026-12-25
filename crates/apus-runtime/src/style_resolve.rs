use std::collections::{BTreeMap, BTreeSet};

use apus_anim::Easing as AnimEasing;
use apus_gpu::{Color, DrawCmd, Rect as GpuRect};
use apus_layout::Rect;
use apus_style::{Style, StyleCondition, TransitionEasing};

use crate::types::{NodeId, NodeKind, RuntimeError, TreeOp, UiNode};

pub(crate) fn to_anim_easing(e: TransitionEasing) -> AnimEasing {
    match e {
        TransitionEasing::Linear => AnimEasing::Linear,
        TransitionEasing::EaseIn => AnimEasing::EaseIn,
        TransitionEasing::EaseOut => AnimEasing::EaseOut,
        TransitionEasing::EaseInOut => AnimEasing::EaseInOut,
    }
}

pub(crate) fn style_affects_layout(a: &Style, b: &Style) -> bool {
    a.display != b.display
        || a.flex_direction != b.flex_direction
        || a.flex_wrap != b.flex_wrap
        || a.align_items != b.align_items
        || a.justify_content != b.justify_content
        || a.width != b.width
        || a.height != b.height
        || a.min_width != b.min_width
        || a.min_height != b.min_height
        || a.max_width != b.max_width
        || a.max_height != b.max_height
        || a.padding != b.padding
        || a.margin != b.margin
        || a.gap != b.gap
        || a.font_size != b.font_size
        || a.font_family != b.font_family
        || a.font_weight != b.font_weight
        || a.flex_grow != b.flex_grow
        || a.flex_shrink != b.flex_shrink
        || a.position != b.position
        || a.top != b.top
        || a.left != b.left
        || a.right != b.right
        || a.bottom != b.bottom
        || a.overflow != b.overflow
        || a.scroll_stick != b.scroll_stick
        || a.grid_template_columns != b.grid_template_columns
        || a.grid_template_rows != b.grid_template_rows
        || a.grid_column_span != b.grid_column_span
        || a.grid_row_span != b.grid_row_span
        || a.z_index != b.z_index
}

pub(crate) fn scale_alpha(c: Color, opacity: f32) -> Color {
    let a = (c[3] as f32 * opacity.clamp(0.0, 1.0) + 0.5).clamp(0.0, 255.0) as u8;
    [c[0], c[1], c[2], a]
}

pub(crate) fn to_gpu_rect(rect: Rect) -> GpuRect {
    gpu_rect(rect.x, rect.y, rect.w, rect.h)
}

pub(crate) fn gpu_rect(x: f32, y: f32, w: f32, h: f32) -> GpuRect {
    GpuRect { x, y, w, h }
}

pub(crate) fn to_gpu_clip(clip: Option<Rect>, radius: f32) -> Option<(GpuRect, f32)> {
    clip.map(|c| (to_gpu_rect(c), radius))
}

pub(crate) fn update_clip(cmds: &mut Vec<DrawCmd>, active: &mut Option<(GpuRect, f32)>, next: Option<(GpuRect, f32)>) {
    if *active == next {
        return;
    }
    if active.is_some() {
        cmds.push(DrawCmd::PopClip);
    }
    if let Some((rect, radius)) = next {
        if radius > 0.0 {
            cmds.push(DrawCmd::PushClipRounded { rect, radius });
        } else {
            cmds.push(DrawCmd::PushClip(rect));
        }
    }
    *active = next;
}

pub(crate) fn validate_style_decl(id: NodeId, key: &str, value: &str) -> Result<(), RuntimeError> {
    if !Style::is_known_property(key) {
        return Err(RuntimeError::InvalidStyle { id, key: key.to_string(), value: value.to_string() });
    }
    if value.contains("var(--") {
        return Ok(());
    }
    let mut probe = Style::default();
    probe.set(key, value).map_err(|_| RuntimeError::InvalidStyle { id, key: key.to_string(), value: value.to_string() })
}

pub(crate) fn lookup_token<'a>(nodes: &'a BTreeMap<NodeId, UiNode>, start: NodeId, name: &str) -> Option<&'a str> {
    let mut cur = Some(start);
    while let Some(id) = cur {
        let node = nodes.get(&id)?;
        if let Some(val) = node.tokens.get(name) {
            return Some(val.as_str());
        }
        cur = node.parent;
    }
    None
}

pub(crate) fn resolve_var_value(nodes: &BTreeMap<NodeId, UiNode>, id: NodeId, raw: &str) -> Option<String> {
    if !raw.contains("var(--") {
        return Some(raw.to_string());
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(start) = rest.find("var(--") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 6..];
        let close = after.find(')')?;
        let inner = &after[..close];
        let (name, fallback) = match inner.split_once(',') {
            Some((n, fb)) => (n.trim(), Some(fb.trim())),
            None => (inner.trim(), None),
        };
        if let Some(resolved) = lookup_token(nodes, id, name) {
            out.push_str(resolved);
        } else {
            out.push_str(fallback?);
        }
        rest = &after[close + 1..];
    }
    out.push_str(rest);
    Some(out)
}

#[derive(Clone, Copy)]
pub(crate) struct InteractionState {
    pub(crate) hovered: Option<NodeId>,
    pub(crate) active: Option<NodeId>,
    pub(crate) focused: Option<NodeId>,
    pub(crate) focus_visible: bool,
}

pub(crate) fn find_group_ancestor(nodes: &BTreeMap<NodeId, UiNode>, id: NodeId) -> Option<NodeId> {
    let mut cur = nodes.get(&id)?.parent;
    while let Some(anc) = cur {
        let node = nodes.get(&anc)?;
        if node.is_group {
            return Some(anc);
        }
        cur = node.parent;
    }
    None
}

pub(crate) fn condition_matches(
    nodes: &BTreeMap<NodeId, UiNode>,
    id: NodeId,
    node: &UiNode,
    group_id: Option<NodeId>,
    state: InteractionState,
    cond: &StyleCondition,
) -> bool {
    match cond {
        StyleCondition::Hover => !node.disabled && state.hovered == Some(id),
        StyleCondition::Active => !node.disabled && state.active == Some(id),
        StyleCondition::Focus => !node.disabled && state.focused == Some(id),
        StyleCondition::FocusVisible => !node.disabled && state.focused == Some(id) && state.focus_visible,
        StyleCondition::Disabled => node.disabled,
        StyleCondition::DataPresent(k) => node.data.contains_key(k),
        StyleCondition::DataEquals { key, value } => node.data.get(key).is_some_and(|v| v == value),
        StyleCondition::GroupHover => {
            group_id.is_some_and(|gid| nodes.get(&gid).is_some_and(|g| !g.disabled) && state.hovered == Some(gid))
        }
        StyleCondition::GroupActive => {
            group_id.is_some_and(|gid| nodes.get(&gid).is_some_and(|g| !g.disabled) && state.active == Some(gid))
        }
        StyleCondition::GroupFocus => {
            group_id.is_some_and(|gid| nodes.get(&gid).is_some_and(|g| !g.disabled) && state.focused == Some(gid))
        }
        StyleCondition::GroupDataPresent(k) => {
            group_id.is_some_and(|gid| nodes.get(&gid).is_some_and(|g| g.data.contains_key(k)))
        }
        StyleCondition::GroupDataEquals { key, value } => {
            group_id.is_some_and(|gid| nodes.get(&gid).is_some_and(|g| g.data.get(key).is_some_and(|v| v == value)))
        }
    }
}

pub(crate) fn resolve_node_style(nodes: &BTreeMap<NodeId, UiNode>, id: NodeId, state: InteractionState) -> Style {
    let Some(node) = nodes.get(&id) else {
        return Style::default();
    };
    let mut style = Style::default();
    let apply = |style: &mut Style, key: &str, value: &str| {
        if let Some(resolved) = resolve_var_value(nodes, id, value) {
            let _ = style.set(key, &resolved);
        }
    };
    for (k, v) in &node.class_base {
        apply(&mut style, k, v);
    }
    if !node.variant_rules.is_empty() {
        let group_id = find_group_ancestor(nodes, id);
        for rule in &node.variant_rules {
            if rule.conditions.iter().all(|c| condition_matches(nodes, id, node, group_id, state, c)) {
                apply(&mut style, &rule.key, &rule.value);
            }
        }
    }
    for (k, v) in &node.inline_decls {
        apply(&mut style, k, v);
    }
    style
}

pub(crate) fn collect_subtree_ids(nodes: &BTreeMap<NodeId, UiNode>, root: NodeId, out: &mut BTreeSet<NodeId>) {
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        if out.insert(id) {
            if let Some(node) = nodes.get(&id) {
                stack.extend(node.children.iter().copied());
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum LeafEffect {
    None,
    Paint,
    Layout,
}

pub(crate) fn leaf_op_id(op: &TreeOp) -> Option<NodeId> {
    match op {
        TreeOp::SetStyle { id, .. }
        | TreeOp::SetInlineStyle { id, .. }
        | TreeOp::SetClassStyle { id, .. }
        | TreeOp::SetTokens { id, .. }
        | TreeOp::SetData { id, .. }
        | TreeOp::SetDisabled { id, .. }
        | TreeOp::SetFocusable { id, .. }
        | TreeOp::SetFocusTrap { id, .. }
        | TreeOp::SetPortal { id, .. }
        | TreeOp::SetRole { id, .. }
        | TreeOp::SetAria { id, .. }
        | TreeOp::SetText { id, .. }
        | TreeOp::SetPlaceholder { id, .. }
        | TreeOp::SetSrc { id, .. }
        | TreeOp::SetMultiline { id, .. }
        | TreeOp::SetAutoScroll { id, .. }
        | TreeOp::SetEvent { id, .. } => Some(*id),
        TreeOp::Create { .. }
        | TreeOp::SetRoot { .. }
        | TreeOp::AppendChild { .. }
        | TreeOp::InsertChild { .. }
        | TreeOp::Remove { .. }
        | TreeOp::Focus { .. } => None,
    }
}

pub(crate) fn apply_leaf_update(node: &mut UiNode, op: &TreeOp) -> LeafEffect {
    match op {
        TreeOp::SetText { text, .. } => {
            let changed = node.set_text(text);
            if changed {
                node.undo_stack.clear();
                node.redo_stack.clear();
            }
            if !changed {
                LeafEffect::None
            } else if node.kind == NodeKind::Text || node.multiline {
                LeafEffect::Layout
            } else {
                LeafEffect::Paint
            }
        }
        TreeOp::SetPlaceholder { text, .. } => {
            if node.set_placeholder(text) {
                LeafEffect::Paint
            } else {
                LeafEffect::None
            }
        }
        TreeOp::SetSrc { src, .. } => {
            if node.set_src(src) {
                LeafEffect::Paint
            } else {
                LeafEffect::None
            }
        }
        TreeOp::SetMultiline { multiline, .. } => {
            if node.set_multiline(*multiline) {
                LeafEffect::Layout
            } else {
                LeafEffect::None
            }
        }
        TreeOp::SetAutoScroll { enabled, .. } => {
            if node.set_auto_scroll(*enabled) {
                LeafEffect::Layout
            } else {
                LeafEffect::None
            }
        }
        TreeOp::SetEvent { event, handler, .. } => {
            node.set_event(*event, *handler);
            LeafEffect::None
        }
        _ => unreachable!(),
    }
}
