#![forbid(unsafe_code)]

mod input;
mod paint;
mod style_resolve;
mod types;

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use apus_anim::{AnimProp, Animator, Easing as AnimEasing};
use apus_layout::{LayoutBox, LayoutKind, LayoutNode, LayoutResult, LayoutTree, Rect};
use apus_style::{Color as StyleColor, Overflow, Style};
pub use apus_style::{StyleCondition, VariantRule};

use crate::paint::{input_layout, input_padding};
use crate::style_resolve::{
    apply_leaf_update, collect_subtree_ids, leaf_op_id, resolve_node_style, style_affects_layout, to_anim_easing,
    validate_style_decl, InteractionState, LeafEffect,
};
pub use crate::types::{
    AnchorPlacement, CursorStyle, EventKind, EventPath, EventTarget, FocusEvent, HandlerId, InputDispatch, KeyAction,
    KeyDownDispatch, NodeId, NodeKind, NodeMeasure, NodeSnapshot, PortalAnchor, ResizeEvent, RuntimeError, ScrollEvent,
    TreeOp,
};
use crate::types::{Drag, HitBox, Scrollbar, UiNode};

const MAX_NODES: usize = 65_536;
const MAX_BATCH_OPS: usize = 16_384;

#[derive(Default)]
pub struct UiTree {
    pub(crate) nodes: BTreeMap<NodeId, UiNode>,
    pub(crate) root: Option<NodeId>,
    pub(crate) focused: Option<NodeId>,
    pub(crate) focus_visible: bool,
    pub(crate) focus_restore_stack: Vec<(NodeId, Option<NodeId>)>,
    pub(crate) pending_focus_events: Vec<FocusEvent>,
    pub(crate) pending_scroll_events: Vec<ScrollEvent>,
    pub(crate) pending_resize_events: Vec<ResizeEvent>,
    pub(crate) last_sizes: BTreeMap<NodeId, (f32, f32)>,
    pub(crate) portal_offsets: BTreeMap<NodeId, (f32, f32)>,
    pub(crate) hovered: Option<NodeId>,
    pub(crate) active: Option<NodeId>,
    pub(crate) selected_text_node: Option<NodeId>,
    pub(crate) drag: Option<Drag>,
    pub(crate) scrollbars: Vec<Scrollbar>,
    pub(crate) dirty: bool,
    pub(crate) layout_dirty: bool,
    pub(crate) last_viewport: Option<(u32, u32)>,
    pub(crate) last_layout: Option<LayoutResult>,
    pub(crate) hit_boxes: Vec<HitBox>,
    pub(crate) max_scroll: BTreeMap<NodeId, f32>,
    pub(crate) animator: Animator,
}

impl UiTree {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    pub fn root(&self) -> Option<NodeId> {
        self.root
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn clear_dirty(&mut self) {
        self.dirty = false;
    }

    pub fn has_active_animations(&self) -> bool {
        self.animator.is_active()
    }

    pub fn tick_animations(&mut self, dt_ms: f32) -> bool {
        if self.animator.tick(dt_ms) {
            self.dirty = true;
            true
        } else {
            false
        }
    }

    fn animate_color_transition(
        &mut self,
        id: NodeId,
        prop: AnimProp,
        old: Option<StyleColor>,
        new: Option<StyleColor>,
        dur: f32,
        easing: AnimEasing,
    ) {
        if old == new {
            return;
        }
        let (Some(old_color), Some(new_color)) = (old, new) else {
            return;
        };
        let from = self.animator.color(id.0, prop).unwrap_or(old_color.to_array());
        self.animator.animate_color(id.0, prop, from, new_color.to_array(), dur, easing);
    }

    fn trigger_style_transitions(&mut self, id: NodeId, old: &Style, new: &Style) {
        let Some(tr) = new.transition.filter(|t| t.duration_ms > 0) else {
            return;
        };
        let dur = tr.duration_ms as f32;
        let easing = to_anim_easing(tr.easing);
        if (old.opacity - new.opacity).abs() > 1e-4 {
            let from = self.animator.scalar(id.0, AnimProp::Opacity).unwrap_or(old.opacity);
            self.animator.animate_scalar(id.0, AnimProp::Opacity, from, new.opacity, dur, easing);
        }
        self.animate_color_transition(id, AnimProp::Background, old.background, new.background, dur, easing);
        self.animate_color_transition(id, AnimProp::Color, old.color, new.color, dur, easing);
    }

    pub fn node_text(&self, id: NodeId) -> Option<&str> {
        self.nodes.get(&id).and_then(|n| n.text.as_deref())
    }

    pub fn scroll_y(&self, id: NodeId) -> f32 {
        self.nodes.get(&id).map_or(0.0, |n| n.scroll_y)
    }

    pub fn node_snapshot(&self, id: NodeId) -> Option<NodeSnapshot> {
        self.nodes.get(&id).map(|node| node.to_node_snapshot(id))
    }

    /// Depth-first document order from the root, including `display: none` subtrees.
    pub fn snapshot_tree(&self) -> Vec<NodeSnapshot> {
        self.document_order()
            .into_iter()
            .filter_map(|id| self.nodes.get(&id).map(|node| node.to_node_snapshot(id)))
            .collect()
    }

    fn document_order(&self) -> Vec<NodeId> {
        let Some(root) = self.root else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            let Some(node) = self.nodes.get(&id) else {
                continue;
            };
            out.push(id);
            for &child in node.children.iter().rev() {
                stack.push(child);
            }
        }
        out
    }

    fn interaction_state(&self) -> InteractionState {
        InteractionState {
            hovered: self.hovered,
            active: self.active,
            focused: self.focused,
            focus_visible: self.focus_visible,
        }
    }

    fn refresh_node_styles(&mut self, targets: &BTreeSet<NodeId>, animate: bool) -> bool {
        let state = self.interaction_state();
        let mut any_changed = false;
        let resolved: Vec<(NodeId, Style)> = targets
            .iter()
            .copied()
            .filter(|id| self.nodes.contains_key(id))
            .map(|id| (id, resolve_node_style(&self.nodes, id, state)))
            .collect();
        for (id, next_style) in resolved {
            let old_style = self.nodes.get(&id).expect("node exists").style.clone();
            if old_style != next_style {
                if style_affects_layout(&old_style, &next_style) {
                    self.layout_dirty = true;
                }
                if animate {
                    self.trigger_style_transitions(id, &old_style, &next_style);
                }
                let node = self.nodes.get_mut(&id).expect("node exists");
                node.style = next_style;
                node.sync_scroll_stick();
                self.dirty = true;
                any_changed = true;
            }
        }
        any_changed
    }

    fn refresh_interaction_targets(&mut self, ids: &[Option<NodeId>]) {
        let mut targets = BTreeSet::new();
        for id in ids.iter().flatten().copied() {
            if let Some(node) = self.nodes.get(&id) {
                if node.is_group {
                    collect_subtree_ids(&self.nodes, id, &mut targets);
                } else {
                    targets.insert(id);
                }
            }
        }
        if !targets.is_empty() {
            self.refresh_node_styles(&targets, true);
        }
    }

    pub fn focused(&self) -> Option<NodeId> {
        self.focused
    }

    fn is_focusable(&self, id: NodeId) -> bool {
        self.nodes.get(&id).is_some_and(|n| (n.kind == NodeKind::Input || n.focusable) && !n.disabled)
    }

    fn node_enabled(&self, id: NodeId) -> bool {
        self.nodes.get(&id).is_some_and(|n| !n.disabled)
    }

    pub fn take_focus_events(&mut self) -> Vec<FocusEvent> {
        std::mem::take(&mut self.pending_focus_events)
    }

    pub fn take_scroll_events(&mut self) -> Vec<ScrollEvent> {
        std::mem::take(&mut self.pending_scroll_events)
    }

    pub fn take_resize_events(&mut self) -> Vec<ResizeEvent> {
        std::mem::take(&mut self.pending_resize_events)
    }

    pub fn measure_node(&self, id: NodeId) -> Option<NodeMeasure> {
        let layout = self.last_layout.as_ref()?;
        let flat = layout.flat.iter().find(|n| n.id == id.0)?;
        let scroll_y = self.nodes.get(&id).map_or(0.0, |n| n.scroll_y);
        Some(NodeMeasure {
            x: flat.rect.x,
            y: flat.rect.y,
            width: flat.rect.w,
            height: flat.rect.h,
            scroll_y,
            scroll_height: flat.content_height,
        })
    }

    pub fn all_measures(&self) -> Vec<(NodeId, NodeMeasure)> {
        let Some(layout) = self.last_layout.as_ref() else {
            return Vec::new();
        };
        layout
            .flat
            .iter()
            .map(|flat| {
                let id = NodeId(flat.id);
                let scroll_y = self.nodes.get(&id).map_or(0.0, |n| n.scroll_y);
                (
                    id,
                    NodeMeasure {
                        x: flat.rect.x,
                        y: flat.rect.y,
                        width: flat.rect.w,
                        height: flat.rect.h,
                        scroll_y,
                        scroll_height: flat.content_height,
                    },
                )
            })
            .collect()
    }

    pub fn set_focus(&mut self, id: Option<NodeId>) -> bool {
        self.set_focus_inner(id, false)
    }

    fn set_focus_inner(&mut self, id: Option<NodeId>, visible: bool) -> bool {
        let next = id.filter(|&nid| self.is_focusable(nid));
        let next_visible = next.is_some() && visible;
        if self.focused == next && self.focus_visible == next_visible {
            return false;
        }
        let prev = self.focused;
        if let Some(prev_id) = prev {
            if let Some(node) = self.nodes.get_mut(&prev_id) {
                node.composing = None;
                node.selection_anchor = None;
            }
        }
        if let Some(nid) = next {
            if let Some(node) = self.nodes.get_mut(&nid) {
                if node.kind == NodeKind::Input {
                    node.caret = node.text.as_deref().map_or(0, str::len);
                    node.selection_anchor = None;
                }
            }
        }
        self.focused = next;
        self.focus_visible = next_visible;
        if prev != next {
            if let Some(prev_id) = prev {
                if let Some(&handler) = self.nodes.get(&prev_id).and_then(|n| n.events.get(&EventKind::Blur)) {
                    self.pending_focus_events.push(FocusEvent::Blur { node: prev_id, handler });
                }
            }
            if let Some(next_id) = next {
                if let Some(&handler) = self.nodes.get(&next_id).and_then(|n| n.events.get(&EventKind::Focus)) {
                    self.pending_focus_events.push(FocusEvent::Focus { node: next_id, handler });
                }
            }
        }
        self.refresh_interaction_targets(&[prev, next]);
        self.dirty = true;
        true
    }

    fn subtree_contains(&self, ancestor: NodeId, candidate: NodeId) -> bool {
        let mut cur = Some(candidate);
        while let Some(id) = cur {
            if id == ancestor {
                return true;
            }
            cur = self.nodes.get(&id).and_then(|n| n.parent);
        }
        false
    }

    fn subtree_order(&self, root: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            let Some(node) = self.nodes.get(&id) else {
                continue;
            };
            if node.style.display == apus_style::Display::None {
                continue;
            }
            out.push(id);
            for &child in node.children.iter().rev() {
                stack.push(child);
            }
        }
        out
    }

    fn activate_focus_trap(&mut self, trap_id: NodeId, restore_focus: bool) {
        if restore_focus && !self.focus_restore_stack.iter().any(|(id, _)| *id == trap_id) {
            self.focus_restore_stack.push((trap_id, self.focused));
        }
        let already_inside = self.focused.is_some_and(|fid| self.subtree_contains(trap_id, fid));
        if !already_inside {
            let first = self.subtree_order(trap_id).into_iter().find(|&id| self.is_focusable(id));
            if let Some(target) = first {
                self.set_focus_inner(Some(target), false);
            }
        }
    }

    fn release_focus_trap(&mut self, trap_id: NodeId) {
        if let Some(pos) = self.focus_restore_stack.iter().rposition(|(id, _)| *id == trap_id) {
            let (_, prev) = self.focus_restore_stack.remove(pos);
            if let Some(prev_id) = prev.filter(|&id| self.is_focusable(id)) {
                self.set_focus_inner(Some(prev_id), false);
            }
        }
    }

    fn reconcile_focus_traps(&mut self) {
        let mut restore_target: Option<NodeId> = None;
        let mut kept = Vec::with_capacity(self.focus_restore_stack.len());
        for (trap_id, prev) in std::mem::take(&mut self.focus_restore_stack) {
            if self.nodes.get(&trap_id).is_some_and(|n| n.focus_trap && !n.disabled) {
                kept.push((trap_id, prev));
            } else if let Some(prev_id) = prev {
                restore_target = Some(prev_id);
            }
        }
        self.focus_restore_stack = kept;
        if let Some(prev_id) = restore_target.filter(|&id| self.is_focusable(id)) {
            self.set_focus_inner(Some(prev_id), false);
        }
    }

    fn active_focus_trap(&self) -> Option<NodeId> {
        let mut found = None;
        for id in self.document_order() {
            if let Some(node) = self.nodes.get(&id) {
                if node.focus_trap && !node.disabled && node.style.display != apus_style::Display::None {
                    found = Some(id);
                }
            }
        }
        found
    }

    fn reconcile_disabled_state(&mut self) {
        if self.focused.is_some_and(|id| !self.is_focusable(id)) {
            self.set_focus(None);
        }
        if self.hovered.is_some_and(|id| !self.node_enabled(id)) {
            let prev = self.hovered.take();
            self.refresh_interaction_targets(&[prev]);
            self.dirty = true;
        }
        if self.active.is_some_and(|id| !self.node_enabled(id)) {
            let prev = self.active.take();
            self.refresh_interaction_targets(&[prev]);
            self.dirty = true;
        }
        if let Some(d) = self.drag {
            let target = match d {
                Drag::Scrollbar { bar, .. } => bar.container,
                Drag::TextSelect { node } | Drag::InputSelect { node } => node,
            };
            if !self.node_enabled(target) {
                self.drag = None;
                self.dirty = true;
            }
        }
    }

    fn apply_leaf_batch(&mut self, ops: &[TreeOp]) -> Result<bool, RuntimeError> {
        for op in ops {
            let id = leaf_op_id(op).expect("leaf op");
            if !self.nodes.contains_key(&id) {
                return Err(RuntimeError::UnknownNode(id));
            }
            match op {
                TreeOp::SetStyle { key, value, .. } => validate_style_decl(id, key, value)?,
                TreeOp::SetInlineStyle { decls, .. } => {
                    for (k, v) in decls {
                        validate_style_decl(id, k, v)?;
                    }
                }
                TreeOp::SetClassStyle { base, variants, .. } => {
                    for (k, v) in base {
                        validate_style_decl(id, k, v)?;
                    }
                    for rule in variants {
                        validate_style_decl(id, &rule.key, &rule.value)?;
                    }
                }
                _ => {}
            }
        }

        let mut changed = false;
        let mut layout_changed = false;
        let mut restyle_single = BTreeSet::new();
        let mut restyle_subtrees = BTreeSet::new();

        for op in ops {
            let id = leaf_op_id(op).expect("leaf op");
            match op {
                TreeOp::SetStyle { key, value, .. } => {
                    let node = self.nodes.get_mut(&id).expect("validated node");
                    node.set_inline_decl(key.clone(), value.clone());
                    restyle_single.insert(id);
                }
                TreeOp::SetInlineStyle { decls, .. } => {
                    let node = self.nodes.get_mut(&id).expect("validated node");
                    if node.inline_decls != *decls {
                        node.inline_decls = decls.clone();
                        restyle_single.insert(id);
                    }
                }
                TreeOp::SetClassStyle { base, variants, is_group, .. } => {
                    let node = self.nodes.get_mut(&id).expect("validated node");
                    let group_changed = node.is_group != *is_group;
                    if node.class_base != *base || node.variant_rules != *variants || group_changed {
                        node.class_base = base.clone();
                        node.variant_rules = variants.clone();
                        node.is_group = *is_group;
                        if group_changed {
                            restyle_subtrees.insert(id);
                        } else {
                            restyle_single.insert(id);
                        }
                    }
                }
                TreeOp::SetTokens { tokens, .. } => {
                    let next: BTreeMap<String, String> = tokens
                        .iter()
                        .map(|(k, v)| (k.strip_prefix("--").unwrap_or(k).to_string(), v.clone()))
                        .collect();
                    let node = self.nodes.get_mut(&id).expect("validated node");
                    if node.tokens != next {
                        node.tokens = next;
                        restyle_subtrees.insert(id);
                    }
                }
                TreeOp::SetData { key, value, .. } => {
                    let node = self.nodes.get_mut(&id).expect("validated node");
                    let mutated = match value {
                        Some(v) => node.data.insert(key.clone(), v.clone()).as_deref() != Some(v.as_str()),
                        None => node.data.remove(key).is_some(),
                    };
                    if mutated {
                        if node.is_group {
                            restyle_subtrees.insert(id);
                        } else {
                            restyle_single.insert(id);
                        }
                    }
                }
                TreeOp::SetDisabled { disabled, .. } => {
                    let node = self.nodes.get_mut(&id).expect("validated node");
                    if node.disabled != *disabled {
                        node.disabled = *disabled;
                        changed = true;
                        layout_changed = true;
                        if node.is_group {
                            restyle_subtrees.insert(id);
                        } else {
                            restyle_single.insert(id);
                        }
                    }
                }
                TreeOp::SetFocusable { focusable, .. } => {
                    let node = self.nodes.get_mut(&id).expect("validated node");
                    if node.focusable != *focusable {
                        node.focusable = *focusable;
                        changed = true;
                    }
                }
                TreeOp::SetFocusTrap { enabled, restore_focus, .. } => {
                    let node = self.nodes.get_mut(&id).expect("validated node");
                    let was_enabled = node.focus_trap;
                    node.focus_trap = *enabled;
                    node.restore_focus = *restore_focus;
                    if *enabled && !was_enabled {
                        self.activate_focus_trap(id, *restore_focus);
                        changed = true;
                    } else if !*enabled && was_enabled {
                        self.release_focus_trap(id);
                        changed = true;
                    }
                }
                TreeOp::SetPortal { enabled, anchor, .. } => {
                    let node = self.nodes.get_mut(&id).expect("validated node");
                    if node.portal != *enabled || node.portal_anchor != *anchor {
                        node.portal = *enabled;
                        node.portal_anchor = *anchor;
                        if !*enabled {
                            self.portal_offsets.remove(&id);
                        }
                        changed = true;
                        layout_changed = true;
                    }
                }
                TreeOp::SetRole { role, .. } => {
                    let node = self.nodes.get_mut(&id).expect("validated node");
                    if node.role != *role {
                        node.role = role.clone();
                        changed = true;
                    }
                }
                TreeOp::SetAria { key, value, .. } => {
                    let node = self.nodes.get_mut(&id).expect("validated node");
                    let mutated = match value {
                        Some(v) => node.aria.insert(key.clone(), v.clone()).as_deref() != Some(v.as_str()),
                        None => node.aria.remove(key).is_some(),
                    };
                    if mutated {
                        changed = true;
                    }
                }
                _ => {
                    let node = self.nodes.get_mut(&id).expect("validated node");
                    match apply_leaf_update(node, op) {
                        LeafEffect::None => {}
                        LeafEffect::Paint => changed = true,
                        LeafEffect::Layout => {
                            changed = true;
                            layout_changed = true;
                        }
                    }
                }
            }
        }

        for root in restyle_subtrees {
            collect_subtree_ids(&self.nodes, root, &mut restyle_single);
        }
        if !restyle_single.is_empty() && self.refresh_node_styles(&restyle_single, true) {
            changed = true;
        }
        if changed {
            self.dirty = true;
        }
        if layout_changed {
            self.layout_dirty = true;
        }
        self.reconcile_disabled_state();
        Ok(changed)
    }

    pub fn apply_batch(&mut self, ops: &[TreeOp]) -> Result<bool, RuntimeError> {
        if ops.len() > MAX_BATCH_OPS {
            return Err(RuntimeError::QuotaExceeded { limit: MAX_BATCH_OPS });
        }
        if ops.is_empty() {
            return Ok(false);
        }
        let all_leaf_updates = ops.iter().all(|op| leaf_op_id(op).is_some());
        if all_leaf_updates {
            return self.apply_leaf_batch(ops);
        }

        let mut next_nodes = self.nodes.clone();
        let mut next_root = self.root;
        let mut changed = false;
        let mut pending_focus_ops: Vec<Option<NodeId>> = Vec::new();
        let mut activated_traps: Vec<(NodeId, bool)> = Vec::new();
        let mut released_traps: Vec<NodeId> = Vec::new();

        for op in ops {
            match op {
                TreeOp::Create { id, kind } => {
                    if next_nodes.len() >= MAX_NODES {
                        return Err(RuntimeError::QuotaExceeded { limit: MAX_NODES });
                    }
                    if next_nodes.contains_key(id) {
                        return Err(RuntimeError::DuplicateNode(*id));
                    }
                    next_nodes.insert(*id, UiNode::new(*kind));
                    changed = true;
                }
                TreeOp::SetRoot { id } => {
                    if !next_nodes.contains_key(id) {
                        return Err(RuntimeError::UnknownNode(*id));
                    }
                    if next_root != Some(*id) {
                        next_root = Some(*id);
                        changed = true;
                    }
                }
                TreeOp::AppendChild { parent, child } => {
                    let index = next_nodes.get(parent).ok_or(RuntimeError::UnknownNode(*parent))?.children.len();
                    attach_child(&mut next_nodes, *parent, *child, index)?;
                    changed = true;
                }
                TreeOp::InsertChild { parent, child, index } => {
                    attach_child(&mut next_nodes, *parent, *child, *index)?;
                    changed = true;
                }
                TreeOp::Remove { id } => {
                    if !next_nodes.contains_key(id) {
                        return Err(RuntimeError::UnknownNode(*id));
                    }
                    remove_subtree(&mut next_nodes, &mut next_root, *id);
                    changed = true;
                }
                TreeOp::SetStyle { id, key, value } => {
                    validate_style_decl(*id, key, value)?;
                    let node = next_nodes.get_mut(id).ok_or(RuntimeError::UnknownNode(*id))?;
                    node.set_inline_decl(key.clone(), value.clone());
                    changed = true;
                }
                TreeOp::SetInlineStyle { id, decls } => {
                    for (k, v) in decls {
                        validate_style_decl(*id, k, v)?;
                    }
                    let node = next_nodes.get_mut(id).ok_or(RuntimeError::UnknownNode(*id))?;
                    node.inline_decls = decls.clone();
                    changed = true;
                }
                TreeOp::SetClassStyle { id, base, variants, is_group } => {
                    for (k, v) in base {
                        validate_style_decl(*id, k, v)?;
                    }
                    for rule in variants {
                        validate_style_decl(*id, &rule.key, &rule.value)?;
                    }
                    let node = next_nodes.get_mut(id).ok_or(RuntimeError::UnknownNode(*id))?;
                    node.class_base = base.clone();
                    node.variant_rules = variants.clone();
                    node.is_group = *is_group;
                    changed = true;
                }
                TreeOp::SetTokens { id, tokens } => {
                    let node = next_nodes.get_mut(id).ok_or(RuntimeError::UnknownNode(*id))?;
                    node.tokens = tokens
                        .iter()
                        .map(|(k, v)| (k.strip_prefix("--").unwrap_or(k).to_string(), v.clone()))
                        .collect();
                    changed = true;
                }
                TreeOp::SetData { id, key, value } => {
                    let node = next_nodes.get_mut(id).ok_or(RuntimeError::UnknownNode(*id))?;
                    match value {
                        Some(v) => {
                            node.data.insert(key.clone(), v.clone());
                        }
                        None => {
                            node.data.remove(key);
                        }
                    }
                    changed = true;
                }
                TreeOp::SetDisabled { id, disabled } => {
                    let node = next_nodes.get_mut(id).ok_or(RuntimeError::UnknownNode(*id))?;
                    node.disabled = *disabled;
                    changed = true;
                }
                TreeOp::SetFocusable { id, focusable } => {
                    let node = next_nodes.get_mut(id).ok_or(RuntimeError::UnknownNode(*id))?;
                    node.focusable = *focusable;
                    changed = true;
                }
                TreeOp::SetFocusTrap { id, enabled, restore_focus } => {
                    let node = next_nodes.get_mut(id).ok_or(RuntimeError::UnknownNode(*id))?;
                    let was_enabled = node.focus_trap;
                    node.focus_trap = *enabled;
                    node.restore_focus = *restore_focus;
                    if *enabled && !was_enabled {
                        activated_traps.push((*id, *restore_focus));
                    } else if !*enabled && was_enabled {
                        released_traps.push(*id);
                    }
                    changed = true;
                }
                TreeOp::Focus { id } => {
                    if let Some(target) = id {
                        if !next_nodes.contains_key(target) {
                            return Err(RuntimeError::UnknownNode(*target));
                        }
                    }
                    pending_focus_ops.push(*id);
                    changed = true;
                }
                TreeOp::SetPortal { id, enabled, anchor } => {
                    let node = next_nodes.get_mut(id).ok_or(RuntimeError::UnknownNode(*id))?;
                    node.portal = *enabled;
                    node.portal_anchor = *anchor;
                    changed = true;
                }
                TreeOp::SetRole { id, role } => {
                    let node = next_nodes.get_mut(id).ok_or(RuntimeError::UnknownNode(*id))?;
                    node.role = role.clone();
                    changed = true;
                }
                TreeOp::SetAria { id, key, value } => {
                    let node = next_nodes.get_mut(id).ok_or(RuntimeError::UnknownNode(*id))?;
                    match value {
                        Some(v) => {
                            node.aria.insert(key.clone(), v.clone());
                        }
                        None => {
                            node.aria.remove(key);
                        }
                    }
                    changed = true;
                }
                TreeOp::SetText { id, .. }
                | TreeOp::SetPlaceholder { id, .. }
                | TreeOp::SetSrc { id, .. }
                | TreeOp::SetMultiline { id, .. }
                | TreeOp::SetAutoScroll { id, .. }
                | TreeOp::SetEvent { id, .. } => {
                    let node = next_nodes.get_mut(id).ok_or(RuntimeError::UnknownNode(*id))?;
                    changed |= apply_leaf_update(node, op) != LeafEffect::None;
                }
            }
        }

        let state = self.interaction_state();
        let all_ids: Vec<NodeId> = next_nodes.keys().copied().collect();
        let resolved: Vec<(NodeId, Style)> =
            all_ids.into_iter().map(|id| (id, resolve_node_style(&next_nodes, id, state))).collect();
        for (id, style) in resolved {
            if let Some(node) = next_nodes.get_mut(&id) {
                node.style = style;
                node.sync_scroll_stick();
            }
        }

        self.nodes = next_nodes;
        self.root = next_root;
        self.portal_offsets.retain(|id, _| self.nodes.get(id).is_some_and(|n| n.portal));
        self.last_sizes.retain(|id, _| self.nodes.contains_key(id));
        for trap_id in released_traps {
            self.release_focus_trap(trap_id);
        }
        self.reconcile_focus_traps();
        for (trap_id, restore_focus) in activated_traps {
            if self.nodes.contains_key(&trap_id) {
                self.activate_focus_trap(trap_id, restore_focus);
            }
        }
        for target in pending_focus_ops {
            self.set_focus_inner(target, false);
        }
        self.reconcile_disabled_state();
        if changed {
            self.dirty = true;
            self.layout_dirty = true;
        }
        Ok(changed)
    }

    fn collect_portals(&self, root_id: NodeId) -> Vec<NodeId> {
        let mut portals = Vec::new();
        let mut stack = vec![root_id];
        while let Some(id) = stack.pop() {
            let Some(node) = self.nodes.get(&id) else {
                continue;
            };
            if node.style.display == apus_style::Display::None {
                continue;
            }
            if id != root_id && node.portal {
                portals.push(id);
            }
            for &child in node.children.iter().rev() {
                stack.push(child);
            }
        }
        portals
    }

    fn layout_and_collect(&mut self, root_id: NodeId, width: f32, height: f32) -> Option<LayoutResult> {
        let mut root_layout = self.to_layout_node(root_id, false)?;
        let portals = self.collect_portals(root_id);
        for portal_id in portals {
            if let Some(mut portal_node) = self.to_layout_node(portal_id, true) {
                portal_node.style.position = apus_style::Position::Absolute;
                if portal_node.style.z_index < 1000 {
                    portal_node.style.z_index = 1000;
                }
                if let Some(&(x, y)) = self.portal_offsets.get(&portal_id) {
                    portal_node.style.left = Some(x);
                    portal_node.style.top = Some(y);
                    portal_node.style.right = None;
                    portal_node.style.bottom = None;
                }
                root_layout.children.push(portal_node);
            }
        }
        let tree = LayoutTree { root: root_layout };
        let result = apus_layout::layout(&tree, width, height);
        self.hit_boxes.clear();
        self.max_scroll.clear();
        collect_hit_boxes(&result.root, &mut self.hit_boxes, &mut self.max_scroll);
        Some(result)
    }

    fn update_anchored_portals(&mut self, root_id: NodeId, vp_w: f32, vp_h: f32) -> bool {
        let portals = self.collect_portals(root_id);
        let mut moved = false;
        for portal_id in portals {
            let Some(anchor) = self.nodes.get(&portal_id).and_then(|n| n.portal_anchor) else {
                continue;
            };
            let (Some(anchor_rect), Some(portal_rect)) = (self.node_rect(anchor.target), self.node_rect(portal_id))
            else {
                continue;
            };
            let (x, y) = resolve_anchor_position(anchor_rect, portal_rect.w, portal_rect.h, vp_w, vp_h, anchor);
            let prev = self.portal_offsets.get(&portal_id).copied();
            if prev.is_none_or(|(px, py)| (px - x).abs() > 0.5 || (py - y).abs() > 0.5) {
                self.portal_offsets.insert(portal_id, (x, y));
                moved = true;
            }
        }
        moved
    }

    fn record_resize_events(&mut self, result: &LayoutResult) {
        for flat in &result.flat {
            let id = NodeId(flat.id);
            let Some(&handler) = self.nodes.get(&id).and_then(|n| n.events.get(&EventKind::Resize)) else {
                continue;
            };
            let prev = self.last_sizes.get(&id).copied();
            if prev.is_none_or(|(pw, ph)| (pw - flat.rect.w).abs() > 0.5 || (ph - flat.rect.h).abs() > 0.5) {
                self.last_sizes.insert(id, (flat.rect.w, flat.rect.h));
                self.pending_resize_events.push(ResizeEvent {
                    node: id,
                    handler,
                    width: flat.rect.w,
                    height: flat.rect.h,
                });
            }
        }
    }

    fn emit_scroll_event(&mut self, id: NodeId) {
        let Some((handler, scroll_y)) =
            self.nodes.get(&id).and_then(|n| n.events.get(&EventKind::Scroll).copied().map(|h| (h, n.scroll_y)))
        else {
            return;
        };
        let (scroll_height, viewport_height) = self
            .last_layout
            .as_ref()
            .and_then(|l| l.flat.iter().find(|n| n.id == id.0))
            .map_or((0.0, 0.0), |n| (n.content_height, n.rect.h));
        self.pending_scroll_events.push(ScrollEvent { node: id, handler, scroll_y, scroll_height, viewport_height });
    }

    pub fn layout(&mut self, width: f32, height: f32) -> Option<&LayoutResult> {
        let root_id = self.root?;
        let vp_key = ((width * 4.0).round() as u32, (height * 4.0).round() as u32);
        if !self.layout_dirty && self.last_viewport == Some(vp_key) && self.last_layout.is_some() {
            self.dirty = false;
            return self.last_layout.as_ref();
        }
        let mut result = self.layout_and_collect(root_id, width, height)?;
        let mut needs_relayout = false;
        let mut scrolled_ids = Vec::new();
        for (&id, &max_y) in &self.max_scroll {
            if let Some(node) = self.nodes.get_mut(&id) {
                let target =
                    if node.auto_scroll && node.stick_to_bottom { max_y } else { node.scroll_y.clamp(0.0, max_y) };
                if (target - node.scroll_y).abs() > 0.01 {
                    node.scroll_y = target;
                    needs_relayout = true;
                    scrolled_ids.push(id);
                }
            }
        }
        if self.update_anchored_portals(root_id, width, height) {
            needs_relayout = true;
        }
        if needs_relayout {
            result = self.layout_and_collect(root_id, width, height)?;
        }
        self.rebuild_scrollbars(&result);
        if let Some(focused) = self.focused {
            self.sync_input_scroll(focused);
        }
        self.record_resize_events(&result);
        self.last_layout = Some(result);
        for id in scrolled_ids {
            self.emit_scroll_event(id);
        }
        self.last_viewport = Some(vp_key);
        self.layout_dirty = false;
        self.dirty = false;
        self.last_layout.as_ref()
    }

    fn rebuild_scrollbars(&mut self, result: &LayoutResult) {
        self.scrollbars.clear();
        for n in &result.flat {
            if n.kind != LayoutKind::View
                || n.style.overflow != Overflow::Scroll
                || n.content_height <= n.rect.h + 1.0
                || n.rect.w < 12.0
                || n.rect.h < 20.0
            {
                continue;
            }
            let max_scroll = (n.content_height - n.rect.h).max(0.0);
            if max_scroll <= 0.0 {
                continue;
            }
            let scroll_y = self.nodes.get(&NodeId(n.id)).map_or(0.0, |u| u.scroll_y).clamp(0.0, max_scroll);
            let pad_y = 6.0f32;
            let track_h = (n.rect.h - pad_y * 2.0).max(8.0);
            let thumb_h = (track_h * (n.rect.h / n.content_height)).clamp(20.0, track_h);
            let frac = (scroll_y / max_scroll).clamp(0.0, 1.0);
            let thumb_y = n.rect.y + pad_y + (track_h - thumb_h) * frac;
            self.scrollbars.push(Scrollbar {
                container: NodeId(n.id),
                rect: n.rect,
                clip: n.clip,
                clip_radius: n.clip_radius,
                thumb: Rect { x: n.rect.right() - 8.0, y: thumb_y, w: 4.5, h: thumb_h },
                track_top: n.rect.y + pad_y,
                track_h,
                thumb_h,
                max_scroll,
            });
        }
    }

    fn sync_input_scroll(&mut self, id: NodeId) {
        let Some(rect) = self.node_rect(id) else {
            return;
        };
        let Some(node) = self.nodes.get(&id) else {
            return;
        };
        if node.kind != NodeKind::Input {
            return;
        }
        let value = node.text.as_deref().unwrap_or("");
        let scroll = if value.is_empty() {
            0.0
        } else {
            let pad = input_padding(&node.style);
            let inner_w = (rect.w - pad.horizontal()).max(0.0);
            let visible_h = (rect.h - pad.vertical()).max(0.0);
            let layout = input_layout(node, inner_w);
            let caret = node.caret.min(value.len());
            let (top, _) = layout.caret_position(caret);
            let bottom = top + layout.line_height;
            let max_scroll = (layout.height - visible_h).max(0.0);
            let mut scroll = node.scroll_y;
            if top - scroll < 0.0 {
                scroll = top;
            }
            if bottom - scroll > visible_h {
                scroll = bottom - visible_h;
            }
            scroll.clamp(0.0, max_scroll)
        };
        if (scroll - node.scroll_y).abs() > 0.01 {
            if let Some(n) = self.nodes.get_mut(&id) {
                n.scroll_y = scroll;
            }
            self.dirty = true;
        }
    }

    pub fn invalidate_layout(&mut self) {
        self.layout_dirty = true;
    }

    pub fn node_rect(&self, id: NodeId) -> Option<Rect> {
        self.hit_boxes.iter().find(|hb| hb.id == id).map(|hb| hb.rect)
    }

    fn to_layout_node(&self, id: NodeId, as_portal_root: bool) -> Option<LayoutNode> {
        let node = self.nodes.get(&id)?;
        if node.portal && !as_portal_root {
            return None;
        }
        let (kind, children, style) = match node.kind {
            NodeKind::Text => (LayoutKind::Text, Vec::new(), node.style.clone()),
            NodeKind::Image => {
                let mut s = node.style.clone();
                if s.width.is_none() {
                    s.width = Some(apus_style::Dimension::Px(48.0));
                }
                if s.height.is_none() {
                    s.height = Some(apus_style::Dimension::Px(48.0));
                }
                (LayoutKind::View, Vec::new(), s)
            }
            NodeKind::Input => {
                let mut s = node.style.clone();
                s.padding = input_padding(&s);
                if s.height.is_none() {
                    let fs = s.font_size.unwrap_or(14.0);
                    let lh = apus_text::line_height(fs);
                    let lines = if node.multiline {
                        node.text.as_deref().map(|t| t.split('\n').count().clamp(2, 6)).unwrap_or(2)
                    } else {
                        1
                    };
                    let h = lh * (lines as f32) + s.padding.vertical();
                    s.height = Some(apus_style::Dimension::Px(h));
                }
                (LayoutKind::View, Vec::new(), s)
            }
            NodeKind::View => (
                LayoutKind::View,
                node.children.iter().filter_map(|&cid| self.to_layout_node(cid, false)).collect(),
                node.style.clone(),
            ),
        };
        Some(LayoutNode {
            id: id.0,
            kind,
            style,
            text: node.text.as_deref().map(Arc::from),
            scroll_y: node.scroll_y,
            children,
        })
    }
}

fn attach_child(
    nodes: &mut BTreeMap<NodeId, UiNode>,
    parent: NodeId,
    child: NodeId,
    index: usize,
) -> Result<(), RuntimeError> {
    let parent_kind = nodes.get(&parent).ok_or(RuntimeError::UnknownNode(parent))?.kind;
    if parent_kind != NodeKind::View {
        return Err(RuntimeError::NotAContainer(parent));
    }
    if !nodes.contains_key(&child) {
        return Err(RuntimeError::UnknownNode(child));
    }
    let mut anc = Some(parent);
    while let Some(a) = anc {
        if a == child {
            return Err(RuntimeError::CycleDetected { parent, child });
        }
        anc = nodes.get(&a).and_then(|n| n.parent);
    }

    if let Some(old_parent) = nodes.get(&child).and_then(|n| n.parent) {
        if let Some(p) = nodes.get_mut(&old_parent) {
            p.children.retain(|&c| c != child);
        }
    }

    let p = nodes.get_mut(&parent).expect("parent exists");
    let pos = index.min(p.children.len());
    p.children.insert(pos, child);
    nodes.get_mut(&child).expect("child exists").parent = Some(parent);
    Ok(())
}

fn remove_subtree(nodes: &mut BTreeMap<NodeId, UiNode>, root: &mut Option<NodeId>, id: NodeId) {
    if *root == Some(id) {
        *root = None;
    }
    if let Some(parent) = nodes.get(&id).and_then(|n| n.parent) {
        if let Some(p) = nodes.get_mut(&parent) {
            p.children.retain(|&c| c != id);
        }
    }
    let mut stack = vec![id];
    while let Some(cur) = stack.pop() {
        if let Some(node) = nodes.remove(&cur) {
            stack.extend(node.children);
        }
    }
}

fn bubble<T>(
    nodes: &BTreeMap<NodeId, UiNode>,
    start: Option<NodeId>,
    mut visit: impl FnMut(NodeId, &UiNode) -> Option<T>,
) -> Option<T> {
    let mut cur = start;
    while let Some(id) = cur {
        let node = nodes.get(&id)?;
        if node.disabled {
            cur = node.parent;
            continue;
        }
        if let Some(found) = visit(id, node) {
            return Some(found);
        }
        cur = node.parent;
    }
    None
}

pub(crate) fn collect_event_path(
    nodes: &BTreeMap<NodeId, UiNode>,
    start: Option<NodeId>,
    event: EventKind,
) -> Option<EventPath> {
    let target = start?;
    let mut listeners = Vec::new();
    let mut cur = Some(target);
    while let Some(id) = cur {
        let Some(node) = nodes.get(&id) else {
            break;
        };
        if !node.disabled {
            if let Some(&handler) = node.events.get(&event) {
                listeners.push(EventTarget { node: id, handler });
            }
        }
        cur = node.parent;
    }
    (!listeners.is_empty()).then_some(EventPath { target, listeners })
}

fn resolve_anchor_position(anchor: Rect, w: f32, h: f32, vp_w: f32, vp_h: f32, cfg: PortalAnchor) -> (f32, f32) {
    let compute = |placement: AnchorPlacement| -> (f32, f32) {
        let align_x_center = anchor.x + (anchor.w - w) * 0.5;
        let align_y_center = anchor.y + (anchor.h - h) * 0.5;
        match placement {
            AnchorPlacement::Top => (align_x_center, anchor.y - cfg.offset - h),
            AnchorPlacement::TopStart => (anchor.x, anchor.y - cfg.offset - h),
            AnchorPlacement::TopEnd => (anchor.right() - w, anchor.y - cfg.offset - h),
            AnchorPlacement::Bottom => (align_x_center, anchor.bottom() + cfg.offset),
            AnchorPlacement::BottomStart => (anchor.x, anchor.bottom() + cfg.offset),
            AnchorPlacement::BottomEnd => (anchor.right() - w, anchor.bottom() + cfg.offset),
            AnchorPlacement::Left => (anchor.x - cfg.offset - w, align_y_center),
            AnchorPlacement::LeftStart => (anchor.x - cfg.offset - w, anchor.y),
            AnchorPlacement::LeftEnd => (anchor.x - cfg.offset - w, anchor.bottom() - h),
            AnchorPlacement::Right => (anchor.right() + cfg.offset, align_y_center),
            AnchorPlacement::RightStart => (anchor.right() + cfg.offset, anchor.y),
            AnchorPlacement::RightEnd => (anchor.right() + cfg.offset, anchor.bottom() - h),
        }
    };
    let flipped = |placement: AnchorPlacement| -> AnchorPlacement {
        match placement {
            AnchorPlacement::Top => AnchorPlacement::Bottom,
            AnchorPlacement::TopStart => AnchorPlacement::BottomStart,
            AnchorPlacement::TopEnd => AnchorPlacement::BottomEnd,
            AnchorPlacement::Bottom => AnchorPlacement::Top,
            AnchorPlacement::BottomStart => AnchorPlacement::TopStart,
            AnchorPlacement::BottomEnd => AnchorPlacement::TopEnd,
            AnchorPlacement::Left => AnchorPlacement::Right,
            AnchorPlacement::LeftStart => AnchorPlacement::RightStart,
            AnchorPlacement::LeftEnd => AnchorPlacement::RightEnd,
            AnchorPlacement::Right => AnchorPlacement::Left,
            AnchorPlacement::RightStart => AnchorPlacement::LeftStart,
            AnchorPlacement::RightEnd => AnchorPlacement::LeftEnd,
        }
    };
    let (mut x, mut y) = compute(cfg.placement);
    if cfg.flip {
        let overflows = match cfg.placement {
            AnchorPlacement::Top | AnchorPlacement::TopStart | AnchorPlacement::TopEnd => y < 0.0,
            AnchorPlacement::Bottom | AnchorPlacement::BottomStart | AnchorPlacement::BottomEnd => y + h > vp_h,
            AnchorPlacement::Left | AnchorPlacement::LeftStart | AnchorPlacement::LeftEnd => x < 0.0,
            AnchorPlacement::Right | AnchorPlacement::RightStart | AnchorPlacement::RightEnd => x + w > vp_w,
        };
        if overflows {
            let (fx, fy) = compute(flipped(cfg.placement));
            let flip_fits = match cfg.placement {
                AnchorPlacement::Top | AnchorPlacement::TopStart | AnchorPlacement::TopEnd => fy + h <= vp_h,
                AnchorPlacement::Bottom | AnchorPlacement::BottomStart | AnchorPlacement::BottomEnd => fy >= 0.0,
                AnchorPlacement::Left | AnchorPlacement::LeftStart | AnchorPlacement::LeftEnd => fx + w <= vp_w,
                AnchorPlacement::Right | AnchorPlacement::RightStart | AnchorPlacement::RightEnd => fx >= 0.0,
            };
            if flip_fits {
                x = fx;
                y = fy;
            }
        }
    }
    let max_x = (vp_w - w).max(0.0);
    let max_y = (vp_h - h).max(0.0);
    (x.clamp(0.0, max_x), y.clamp(0.0, max_y))
}

fn collect_hit_boxes(b: &LayoutBox, out: &mut Vec<HitBox>, max_scroll: &mut BTreeMap<NodeId, f32>) {
    let id = NodeId(b.id);
    out.push(HitBox { id, rect: b.rect, clip: b.clip });
    if b.style.overflow == Overflow::Scroll {
        max_scroll.insert(id, (b.content_height - b.rect.h).max(0.0));
    }
    for child in &b.children {
        collect_hit_boxes(child, out, max_scroll);
    }
}
