use std::collections::{BTreeMap, BTreeSet};

use apus_anim::Easing as AnimEasing;
use apus_gpu::{Color, DrawCmd, Rect as GpuRect};
use apus_layout::Rect;
use apus_style::{Style, StyleCondition, StyleMutation, TransitionEasing, VariantRule};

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
    a.layout != b.layout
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

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum VarPart {
    Lit(String),
    Token { name: String, fallback: Option<String> },
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum DeclValue {
    Static(StyleMutation),
    Dynamic(Option<Vec<VarPart>>),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct StyleDecl {
    pub(crate) key: String,
    pub(crate) value: DeclValue,
}

fn parse_var_parts(raw: &str) -> Option<Vec<VarPart>> {
    let mut parts = Vec::new();
    let mut rest = raw;
    while let Some(start) = rest.find("var(--") {
        if start > 0 {
            parts.push(VarPart::Lit(rest[..start].to_string()));
        }
        let after = &rest[start + 6..];
        let close = after.find(')')?;
        let inner = &after[..close];
        let (name, fallback) = match inner.split_once(',') {
            Some((n, fb)) => (n.trim().to_string(), Some(fb.trim().to_string())),
            None => (inner.trim().to_string(), None),
        };
        parts.push(VarPart::Token { name, fallback });
        rest = &after[close + 1..];
    }
    if !rest.is_empty() {
        parts.push(VarPart::Lit(rest.to_string()));
    }
    Some(parts)
}

impl StyleDecl {
    pub(crate) fn compile_checked(id: NodeId, key: &str, value: &str) -> Result<StyleDecl, RuntimeError> {
        if !Style::is_known_property(key) {
            return Err(RuntimeError::InvalidStyle { id, key: key.to_string(), value: value.to_string() });
        }
        let decl_value = if value.contains("var(--") {
            DeclValue::Dynamic(parse_var_parts(value))
        } else {
            match StyleMutation::parse(key, value) {
                Ok(mutation) => DeclValue::Static(mutation),
                Err(_) => {
                    return Err(RuntimeError::InvalidStyle { id, key: key.to_string(), value: value.to_string() })
                }
            }
        };
        Ok(StyleDecl { key: key.to_string(), value: decl_value })
    }

    fn apply(&self, nodes: &BTreeMap<NodeId, UiNode>, id: NodeId, style: &mut Style) {
        match &self.value {
            DeclValue::Static(mutation) => mutation.apply(style),
            DeclValue::Dynamic(parts) => {
                let Some(parts) = parts else { return };
                let mut out = String::new();
                for part in parts {
                    match part {
                        VarPart::Lit(s) => out.push_str(s),
                        VarPart::Token { name, fallback } => match lookup_token(nodes, id, name) {
                            Some(resolved) => out.push_str(resolved),
                            None => match fallback {
                                Some(fb) => out.push_str(fb),
                                None => return,
                            },
                        },
                    }
                }
                let _ = style.set(&self.key, &out);
            }
        }
    }
}

pub(crate) fn compile_decls(id: NodeId, decls: &[(String, String)]) -> Result<Vec<StyleDecl>, RuntimeError> {
    decls.iter().map(|(k, v)| StyleDecl::compile_checked(id, k, v)).collect()
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CompiledVariantRule {
    pub(crate) conditions: Vec<StyleCondition>,
    pub(crate) decl: StyleDecl,
}

pub(crate) fn compile_variants(id: NodeId, rules: &[VariantRule]) -> Result<Vec<CompiledVariantRule>, RuntimeError> {
    rules
        .iter()
        .map(|rule| {
            Ok(CompiledVariantRule {
                conditions: rule.conditions.clone(),
                decl: StyleDecl::compile_checked(id, &rule.key, &rule.value)?,
            })
        })
        .collect()
}

fn style_chain(nodes: &BTreeMap<NodeId, UiNode>, mut next: Option<NodeId>) -> impl Iterator<Item = (NodeId, &UiNode)> {
    std::iter::from_fn(move || {
        let id = next?;
        let node = nodes.get(&id)?;
        next = if node.style_boundary.is_some() { None } else { node.parent };
        Some((id, node))
    })
}

pub(crate) fn lookup_token<'a>(nodes: &'a BTreeMap<NodeId, UiNode>, start: NodeId, name: &str) -> Option<&'a str> {
    style_chain(nodes, Some(start)).find_map(|(_, node)| node.tokens.get(name).map(String::as_str))
}

#[derive(Clone, Copy)]
pub(crate) struct InteractionState {
    pub(crate) viewport_width: u16,
    pub(crate) hovered: Option<NodeId>,
    pub(crate) active: Option<NodeId>,
    pub(crate) focused: Option<NodeId>,
    pub(crate) focus_visible: bool,
}

pub(crate) fn find_group_ancestor(nodes: &BTreeMap<NodeId, UiNode>, id: NodeId) -> Option<NodeId> {
    style_chain(nodes, Some(id)).skip(1).find_map(|(id, node)| node.is_group.then_some(id))
}

pub(crate) fn condition_matches(
    nodes: &BTreeMap<NodeId, UiNode>,
    id: NodeId,
    node: &UiNode,
    group_id: Option<NodeId>,
    state: InteractionState,
    cond: &StyleCondition,
) -> bool {
    let group = || group_id.and_then(|gid| nodes.get(&gid));
    let group_focus = |slot: Option<NodeId>| {
        group_id.is_some_and(|gid| nodes.get(&gid).is_some_and(|g| !g.disabled && slot == Some(gid)))
    };
    match cond {
        StyleCondition::MinWidth(min) => state.viewport_width >= *min,
        StyleCondition::Dark => style_chain(nodes, Some(id))
            .find_map(|(_, node)| node.data.get("theme"))
            .is_some_and(|theme| theme == "dark"),
        StyleCondition::Hover => !node.disabled && state.hovered == Some(id),
        StyleCondition::Active => !node.disabled && state.active == Some(id),
        StyleCondition::Focus => !node.disabled && state.focused == Some(id),
        StyleCondition::FocusVisible => !node.disabled && state.focused == Some(id) && state.focus_visible,
        StyleCondition::Disabled => node.disabled,
        StyleCondition::DataPresent(k) => node.data.contains_key(k),
        StyleCondition::DataEquals { key, value } => node.data.get(key).is_some_and(|v| v == value),
        StyleCondition::GroupHover => group_focus(state.hovered),
        StyleCondition::GroupActive => group_focus(state.active),
        StyleCondition::GroupFocus => group_focus(state.focused),
        StyleCondition::GroupDataPresent(k) => group().is_some_and(|g| g.data.contains_key(k)),
        StyleCondition::GroupDataEquals { key, value } => {
            group().is_some_and(|g| g.data.get(key).is_some_and(|v| v == value))
        }
    }
}

pub(crate) fn resolve_node_style(nodes: &BTreeMap<NodeId, UiNode>, id: NodeId, state: InteractionState) -> Style {
    let Some(node) = nodes.get(&id) else {
        return Style::default();
    };
    let mut style = Style::default();
    for decl in &node.class_base {
        decl.apply(nodes, id, &mut style);
    }
    if !node.variant_rules.is_empty() {
        let group_id = find_group_ancestor(nodes, id);
        for rule in &node.variant_rules {
            if rule.conditions.iter().all(|c| condition_matches(nodes, id, node, group_id, state, c)) {
                rule.decl.apply(nodes, id, &mut style);
            }
        }
    }
    for decl in &node.inline_decls {
        decl.apply(nodes, id, &mut style);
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
        | TreeOp::SetScrollY { id, .. }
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
    let effect = |changed: bool, kind: LeafEffect| if changed { kind } else { LeafEffect::None };
    match op {
        TreeOp::SetText { text, .. } => {
            let changed = node.set_text(text);
            let layout = node.is_kind(NodeKind::Text) || node.is_multiline();
            effect(changed, if layout { LeafEffect::Layout } else { LeafEffect::Paint })
        }
        TreeOp::SetPlaceholder { text, .. } => effect(node.set_placeholder(text), LeafEffect::Paint),
        TreeOp::SetSrc { src, .. } => effect(node.set_src(src), LeafEffect::Paint),
        TreeOp::SetMultiline { multiline, .. } => effect(node.set_multiline(*multiline), LeafEffect::Layout),
        TreeOp::SetScrollY { y, .. } => {
            let pinned = node.stick_to_bottom();
            node.set_stick_to_bottom(false);
            effect(node.set_scroll_y(y.max(0.0)) || pinned, LeafEffect::Layout)
        }
        TreeOp::SetAutoScroll { enabled, .. } => effect(node.set_auto_scroll(*enabled), LeafEffect::Layout),
        TreeOp::SetEvent { event, handler, .. } => {
            node.set_event(*event, *handler);
            LeafEffect::None
        }
        _ => unreachable!(),
    }
}
