#![forbid(unsafe_code)]

mod incremental;
mod input;
mod paint;
pub mod scope;
mod style_resolve;
mod types;

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use apus_anim::{AnimProp, Animator, Easing as AnimEasing};
use apus_layout::{FlatNode, LayoutKind, LayoutNode, LayoutResult, LayoutTree, Rect};
use apus_style::{Color as StyleColor, Overflow, Style};
pub use apus_style::{StyleCondition, VariantRule};

use crate::paint::{input_layout, input_padding};
use crate::style_resolve::{
    apply_leaf_update, collect_subtree_ids, compile_decls, compile_variants, leaf_op_id, resolve_node_style,
    style_affects_layout, to_anim_easing, InteractionState, LeafEffect, StyleDecl,
};
use crate::types::{ancestor_chain, Drag, NodeBody, Scrollbar, UiNode};
pub use crate::types::{
    AnchorPlacement, CursorStyle, EventKind, EventPath, EventTarget, FocusEvent, HandlerId, InputDispatch, KeyAction,
    KeyDownDispatch, NodeId, NodeKind, NodeMeasure, NodeSnapshot, PortalAnchor, ResizeEvent, RuntimeError, ScrollEvent,
    TreeOp,
};

const MAX_NODES: usize = 65_536;
const MAX_BATCH_OPS: usize = 16_384;

#[derive(Default)]
pub struct UiTree {
    next_scope: u32,
    pub(crate) nodes: BTreeMap<NodeId, UiNode>,
    pub(crate) root: Option<NodeId>,
    pub(crate) focused: Option<NodeId>,
    pub(crate) focus_visible: bool,
    focus_traps: Vec<NodeId>,
    pub(crate) focus_restore_stack: Vec<(NodeId, Option<NodeId>)>,
    pub(crate) pending_focus_events: Vec<FocusEvent>,
    pub(crate) pending_scroll_events: Vec<ScrollEvent>,
    pub(crate) pending_resize_events: Vec<ResizeEvent>,
    pub(crate) last_sizes: BTreeMap<NodeId, (f32, f32)>,
    pub(crate) portal_offsets: BTreeMap<NodeId, (f32, f32)>,
    portal_nodes: HashSet<NodeId>,
    visible_portals: Option<Vec<NodeId>>,
    pub(crate) hovered: Option<NodeId>,
    pub(crate) active: Option<NodeId>,
    selected_text_nodes: Vec<NodeId>,
    pointer_path: Vec<NodeId>,
    pub(crate) drag: Option<Drag>,
    pub(crate) scrollbars: Vec<Scrollbar>,
    pub(crate) dirty: bool,
    pub(crate) layout_dirty: bool,
    layout_generation: u64,
    viewport_width: u16,
    pub(crate) last_viewport: Option<(u32, u32)>,
    pub(crate) last_layout: Option<LayoutResult>,
    flat_index: HashMap<NodeId, incremental::BoxIndex>,
    pending_text: BTreeSet<NodeId>,
    partial_viewport: Option<(f32, f32)>,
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
        self.nodes.get(&id).and_then(UiNode::text)
    }

    pub fn scroll_y(&self, id: NodeId) -> f32 {
        self.nodes.get(&id).map_or(0.0, UiNode::scroll_y)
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
        self.root.map_or_else(Vec::new, |root| self.dfs_order(root, false))
    }

    fn subtree_order(&self, root: NodeId) -> Vec<NodeId> {
        self.dfs_order(root, true)
    }

    fn dfs_order(&self, root: NodeId, skip_hidden: bool) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            let Some(node) = self.nodes.get(&id) else {
                continue;
            };
            if skip_hidden && node.style.layout.display == apus_style::Display::None {
                continue;
            }
            out.push(id);
            for &child in node.children.iter().rev() {
                stack.push(child);
            }
        }
        out
    }

    fn interaction_state(&self) -> InteractionState {
        InteractionState {
            viewport_width: self.viewport_width,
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
                if old_style.layout.display != next_style.layout.display {
                    self.visible_portals = None;
                }
                self.partial_viewport = None;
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
        self.nodes.get(&id).is_some_and(|n| n.is_kind(NodeKind::Input) || n.focusable) && self.node_enabled(id)
    }

    fn node_enabled(&self, id: NodeId) -> bool {
        for (ancestor, node) in ancestor_chain(&self.nodes, Some(id)) {
            if node.disabled || node.style.layout.display == apus_style::Display::None {
                return false;
            }
            if Some(ancestor) == self.root {
                return true;
            }
        }
        false
    }

    pub fn has_pending_observers(&self) -> bool {
        !self.pending_focus_events.is_empty()
            || !self.pending_scroll_events.is_empty()
            || !self.pending_resize_events.is_empty()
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

    pub fn layout_generation(&self) -> u64 {
        self.layout_generation
    }

    pub(crate) fn flat_node(&self, id: NodeId) -> Option<&FlatNode> {
        if !self.nodes.contains_key(&id) {
            return None;
        }
        let index = self.flat_index.get(&id)?;
        self.last_layout.as_ref()?.flat.get(index.start)
    }

    pub fn measure_node(&self, id: NodeId) -> Option<NodeMeasure> {
        let flat = self.flat_node(id)?;
        Some(self.measure_of(flat))
    }

    pub fn all_measures(&self) -> Vec<(NodeId, NodeMeasure)> {
        let Some(layout) = self.last_layout.as_ref() else {
            return Vec::new();
        };
        layout.flat.iter().map(|flat| (NodeId(flat.id), self.measure_of(flat))).collect()
    }

    fn measure_of(&self, flat: &FlatNode) -> NodeMeasure {
        let scroll_y = self.nodes.get(&NodeId(flat.id)).map_or(0.0, UiNode::scroll_y);
        NodeMeasure {
            x: flat.rect.x,
            y: flat.rect.y,
            width: flat.rect.w,
            height: flat.rect.h,
            scroll_y,
            scroll_height: flat.content_height,
        }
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
            if let Some(state) = self.nodes.get_mut(&prev_id).and_then(UiNode::input_mut) {
                state.composing = None;
                state.edit.selection_anchor = None;
            }
        }
        if let Some(nid) = next {
            if let Some(state) = self.nodes.get_mut(&nid).and_then(UiNode::input_mut) {
                state.edit.caret = state.edit.text.as_deref().map_or(0, str::len);
                state.edit.selection_anchor = None;
            }
        }
        self.focused = next;
        self.focus_visible = next_visible;
        if prev != next {
            self.push_focus_event(prev, EventKind::Blur);
            self.push_focus_event(next, EventKind::Focus);
        }
        self.refresh_interaction_targets(&[prev, next]);
        self.dirty = true;
        true
    }

    fn push_focus_event(&mut self, id: Option<NodeId>, event: EventKind) {
        let Some(id) = id else {
            return;
        };
        let Some(&handler) = self.nodes.get(&id).and_then(|n| n.events.get(&event)) else {
            return;
        };
        let event = match event {
            EventKind::Blur => FocusEvent::Blur { node: id, handler },
            EventKind::Focus => FocusEvent::Focus { node: id, handler },
            _ => unreachable!("focus event"),
        };
        self.pending_focus_events.push(event);
    }

    fn subtree_contains(&self, ancestor: NodeId, candidate: NodeId) -> bool {
        ancestor_chain(&self.nodes, Some(candidate)).any(|(id, _)| id == ancestor)
    }

    fn reconcile_focus_traps(&mut self) {
        self.focus_traps.retain(|id| self.nodes.get(id).is_some_and(|n| n.focus_trap));
        for index in (0..self.focus_restore_stack.len()).rev() {
            let (trap, previous) = self.focus_restore_stack[index];
            if self.focus_traps.contains(&trap) && self.node_enabled(trap) {
                continue;
            }
            self.focus_restore_stack.remove(index);
            if let Some(target) = previous.filter(|&id| self.is_focusable(id)) {
                self.set_focus_inner(Some(target), false);
            }
        }
        for index in 0..self.focus_traps.len() {
            let trap = self.focus_traps[index];
            if !self.node_enabled(trap) || self.focus_restore_stack.iter().any(|&(id, _)| id == trap) {
                continue;
            }
            let previous = self.focused.filter(|_| self.nodes[&trap].restore_focus);
            self.focus_restore_stack.push((trap, previous));
            if !self.focused.is_some_and(|id| self.subtree_contains(trap, id)) {
                let first = self.subtree_order(trap).into_iter().find(|&id| self.is_focusable(id));
                self.set_focus_inner(first, false);
            }
        }
    }

    pub fn active_focus_trap(&self) -> Option<NodeId> {
        self.focus_restore_stack.last().map(|&(id, _)| id)
    }

    fn reconcile_interaction(&mut self) {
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

    fn prune_removed_interaction(&mut self, removed: &HashSet<NodeId>) {
        for id in removed {
            self.animator.remove_node(id.0);
        }
        self.selected_text_nodes.retain(|id| !removed.contains(id));
        self.pointer_path.retain(|id| !removed.contains(id));
        if self.hovered.is_some_and(|id| removed.contains(&id)) {
            self.hovered = None;
        }
        if self.active.is_some_and(|id| removed.contains(&id)) {
            self.active = None;
        }
        if self.focused.is_some_and(|id| removed.contains(&id)) {
            let prev = self.focused.take();
            self.focus_visible = false;
            self.push_focus_event(prev, EventKind::Blur);
            self.dirty = true;
        }
        if let Some(Drag::TextSelect { node } | Drag::InputSelect { node }) = self.drag {
            if removed.contains(&node) {
                self.drag = None;
            }
        }
    }

    fn finish_batch(&mut self, mut acc: BatchAccum) -> bool {
        let structural = acc.structural;
        acc.restyle.expand(&self.nodes);
        if !acc.restyle.single.is_empty() && self.refresh_node_styles(&acc.restyle.single, !structural) {
            acc.changed = true;
        }
        if structural {
            self.visible_portals = None;
            self.portal_nodes.retain(|id| self.nodes.get(id).is_some_and(|n| n.portal));
            self.portal_offsets.retain(|id, _| self.nodes.get(id).is_some_and(|n| n.portal));
            self.last_sizes.retain(|id, _| self.nodes.contains_key(id));
        }
        self.reconcile_focus_traps();
        for target in acc.pending_focus {
            self.set_focus_inner(target, false);
        }
        self.reconcile_interaction();
        if acc.changed {
            self.dirty = true;
        }
        if acc.layout_changed || (structural && acc.changed) {
            self.layout_dirty = true;
        }
        acc.changed
    }

    fn apply_leaf_op(&mut self, id: NodeId, op: &TreeOp, compiled: CompiledOp, acc: &mut BatchAccum) {
        let structural = acc.structural;
        let node = self.nodes.get_mut(&id).expect("validated node");
        match op {
            TreeOp::SetFocusTrap { enabled, restore_focus, .. } => {
                node.restore_focus = *restore_focus;
                if std::mem::replace(&mut node.focus_trap, *enabled) != *enabled {
                    acc.changed = true;
                    if *enabled && !self.focus_traps.contains(&id) {
                        self.focus_traps.push(id);
                    }
                }
            }
            TreeOp::SetPortal { enabled, anchor, .. } => {
                if node.portal != *enabled || node.portal_anchor != *anchor {
                    node.portal = *enabled;
                    node.portal_anchor = *anchor;
                    self.visible_portals = None;
                    if *enabled {
                        self.portal_nodes.insert(id);
                    } else {
                        self.portal_nodes.remove(&id);
                        self.portal_offsets.remove(&id);
                    }
                    acc.changed = true;
                    acc.layout_changed = true;
                }
            }
            TreeOp::SetStyle { .. } => {
                let CompiledOp::Style(decl) = compiled else { unreachable!() };
                node.set_inline_decl(decl);
                acc.restyle.single.insert(id);
            }
            TreeOp::SetInlineStyle { .. } => {
                let CompiledOp::Inline(next) = compiled else { unreachable!() };
                if node.inline_decls != next || structural {
                    node.inline_decls = next;
                    acc.restyle.single.insert(id);
                }
            }
            TreeOp::SetClassStyle { is_group, .. } => {
                let CompiledOp::Class(base, variants) = compiled else { unreachable!() };
                let group_changed = node.is_group != *is_group;
                let differs = group_changed || node.class_base != base || node.variant_rules != variants;
                if differs || structural {
                    node.class_base = base;
                    node.variant_rules = variants;
                    node.is_group = *is_group;
                    acc.restyle.node_or_subtree(id, *is_group);
                }
            }
            TreeOp::SetTokens { tokens, .. } => {
                let next = normalize_tokens(tokens);
                if node.tokens != next {
                    node.tokens = next;
                    acc.restyle.subtrees.insert(id);
                }
            }
            TreeOp::SetData { key, value, .. } => {
                if set_map_value(&mut node.data, key, value.as_deref()) {
                    acc.restyle.node_or_subtree(id, node.is_group || key == "theme");
                }
            }
            TreeOp::SetDisabled { disabled, .. } => {
                if node.disabled != *disabled {
                    node.disabled = *disabled;
                    acc.changed = true;
                    acc.restyle.node_or_subtree(id, node.is_group);
                }
            }
            TreeOp::SetFocusable { focusable, .. } => {
                acc.changed |= node.focusable != *focusable;
                node.focusable = *focusable;
            }
            TreeOp::SetRole { role, .. } => {
                acc.changed |= node.role != *role;
                node.role.clone_from(role);
            }
            TreeOp::SetAria { key, value, .. } => acc.changed |= set_map_value(&mut node.aria, key, value.as_deref()),
            _ => {
                let effect = apply_leaf_update(node, op);
                acc.changed |= effect != LeafEffect::None;
                if effect == LeafEffect::Paint || matches!(op, TreeOp::SetEvent { event: EventKind::Resize, .. }) {
                    self.partial_viewport = None;
                }
                if effect == LeafEffect::Layout && !structural && !acc.layout_changed && !self.layout_dirty {
                    if self.last_layout.is_none() {
                        acc.layout_changed = true;
                    } else if self.flat_index.contains_key(&id) {
                        if matches!(op, TreeOp::SetText { .. }) && node.is_kind(NodeKind::Text) {
                            self.pending_text.insert(id);
                        } else {
                            acc.layout_changed = true;
                        }
                    }
                }
                return;
            }
        }
        acc.changed |= structural;
    }

    pub fn apply_batch(&mut self, ops: &[TreeOp]) -> Result<bool, RuntimeError> {
        if ops.len() > MAX_BATCH_OPS {
            return Err(RuntimeError::QuotaExceeded { limit: MAX_BATCH_OPS });
        }
        if ops.is_empty() {
            return Ok(false);
        }
        let mut overlay = BatchOverlay::new(&self.nodes);
        let mut acc = BatchAccum::default();
        let mut root = self.root;
        let mut updates = Vec::with_capacity(ops.len());
        for op in ops {
            if let Some(id) = leaf_op_id(op) {
                overlay.require(id)?;
                updates.push((id, op, compile_leaf_op(id, op)?));
                continue;
            }
            acc.structural = true;
            match *op {
                TreeOp::Create { id, kind } => {
                    overlay.create(id, kind)?;
                    acc.restyle.single.insert(id);
                    updates.push((id, op, CompiledOp::None));
                }
                TreeOp::SetRoot { id } => {
                    overlay.require(id)?;
                    acc.changed |= root != Some(id);
                    root = Some(id);
                    continue;
                }
                TreeOp::AppendChild { parent, child } | TreeOp::InsertChild { parent, child, .. } => {
                    let index = match *op {
                        TreeOp::InsertChild { index, .. } => index,
                        _ => usize::MAX,
                    };
                    overlay.attach(parent, child, index)?;
                    acc.restyle.subtrees.insert(child);
                }
                TreeOp::Remove { id } => {
                    overlay.remove(id)?;
                    if root == Some(id) {
                        root = None;
                    }
                }
                TreeOp::Focus { id } => {
                    if let Some(target) = id {
                        overlay.require(target)?;
                    }
                    acc.pending_focus.push(id);
                }
                _ => unreachable!("leaf op"),
            }
            acc.changed = true;
        }

        let BatchOverlay { shadow, removed, .. } = overlay;
        self.root = root;
        for (id, op, compiled) in updates {
            if let TreeOp::Create { kind, .. } = op {
                self.nodes.insert(id, UiNode::new(*kind));
            } else {
                self.apply_leaf_op(id, op, compiled, &mut acc);
            }
        }
        for id in &removed {
            if !shadow.contains_key(id) {
                self.nodes.remove(id);
            }
        }
        for (id, links) in shadow {
            let node = self.nodes.get_mut(&id).expect("validated node");
            node.parent = links.parent;
            node.children = links.children;
        }
        if !removed.is_empty() {
            self.prune_removed_interaction(&removed);
        }
        Ok(self.finish_batch(acc))
    }

    fn collect_portals(&self, root_id: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        if self.portal_nodes.is_empty() {
            return out;
        }
        let mut stack = vec![root_id];
        while let Some(id) = stack.pop() {
            let Some(node) = self.nodes.get(&id) else {
                continue;
            };
            if node.style.layout.display == apus_style::Display::None {
                continue;
            }
            if id != root_id && node.portal {
                out.push(id);
                if out.len() == self.portal_nodes.len() {
                    break;
                }
            }
            for &child in node.children.iter().rev() {
                stack.push(child);
            }
        }
        out
    }

    fn layout_and_collect(&self, root_id: NodeId, width: f32, height: f32) -> Option<LayoutResult> {
        let mut root_layout = self.to_layout_node(root_id, false)?;
        for &portal_id in self.visible_portals.as_deref()? {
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
        Some(apus_layout::layout(&tree, width, height))
    }

    fn update_anchored_portals(&mut self, vp_w: f32, vp_h: f32) -> bool {
        let mut moved = false;
        for &portal_id in self.visible_portals.as_deref().unwrap_or_default() {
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

    fn record_resize_events(&mut self, nodes: &[FlatNode]) {
        for flat in nodes {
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
            self.nodes.get(&id).and_then(|n| n.events.get(&EventKind::Scroll).copied().map(|h| (h, n.scroll_y())))
        else {
            return;
        };
        let (scroll_height, viewport_height) = self.flat_node(id).map_or((0.0, 0.0), |n| (n.content_height, n.rect.h));
        self.pending_scroll_events.push(ScrollEvent { node: id, handler, scroll_y, scroll_height, viewport_height });
    }

    pub fn layout(&mut self, width: f32, height: f32) -> Option<&LayoutResult> {
        let root_id = self.root?;
        let next_width = width as u16;
        if next_width != self.viewport_width {
            let previous = self.viewport_width;
            self.viewport_width = next_width;
            let crossed = |cond: &StyleCondition| matches!(cond, StyleCondition::MinWidth(min) if (previous >= *min) != (next_width >= *min));
            let targets = self
                .nodes
                .iter()
                .filter_map(|(&id, node)| {
                    let mut conditions = node.variant_rules.iter().flat_map(|rule| &rule.conditions);
                    conditions.any(crossed).then_some(id)
                })
                .collect();
            if self.refresh_node_styles(&targets, false) {
                self.reconcile_interaction();
                self.layout_dirty = true;
            }
        }
        let vp_key = ((width * 4.0).round() as u32, (height * 4.0).round() as u32);
        if !self.layout_dirty && self.last_viewport == Some(vp_key) && self.last_layout.is_some() {
            if self.pending_text.is_empty() {
                self.dirty = false;
                return self.last_layout.as_ref();
            }
            if self.try_relayout_text(width, height) {
                self.pending_text.clear();
                self.layout_generation = self.layout_generation.wrapping_add(1);
                self.dirty = false;
                return self.last_layout.as_ref();
            }
        }
        if self.visible_portals.is_none() {
            self.visible_portals = Some(self.collect_portals(root_id));
        }
        let result = self.layout_and_collect(root_id, width, height)?;
        self.last_layout = Some(result);
        self.update_flat_index();
        let mut needs_relayout = false;
        let mut scrolled_ids = Vec::new();
        let scrollable: Vec<NodeId> = self
            .last_layout
            .as_ref()
            .expect("layout")
            .flat
            .iter()
            .filter(|n| n.style.overflow == Overflow::Scroll)
            .map(|n| NodeId(n.id))
            .collect();
        self.partial_viewport = (scrollable.is_empty() && self.visible_portals.as_ref().is_some_and(Vec::is_empty))
            .then_some((width, height));
        for id in scrollable {
            let Some(flat) = self.flat_node(id) else {
                continue;
            };
            let max_y = (flat.content_height - flat.rect.h).max(0.0);
            let Some(node) = self.nodes.get_mut(&id) else {
                continue;
            };
            let current = node.scroll_y();
            let target = if node.auto_scroll() && node.stick_to_bottom() { max_y } else { current.clamp(0.0, max_y) };
            if (target - current).abs() > 0.01 {
                node.set_scroll_y(target);
                needs_relayout = true;
                scrolled_ids.push(id);
            }
        }
        if self.update_anchored_portals(width, height) {
            needs_relayout = true;
        }
        if needs_relayout {
            let result = self.layout_and_collect(root_id, width, height)?;
            self.last_layout = Some(result);
            self.update_flat_index();
        }
        if let Some(focused) = self.focused {
            self.sync_input_scroll(focused);
        }
        let result = self.last_layout.take().expect("layout");
        self.rebuild_scrollbars(&result);
        self.record_resize_events(&result.flat);
        self.pending_text.clear();
        self.last_layout = Some(result);
        self.layout_generation = self.layout_generation.wrapping_add(1);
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
            let scroll_y = self.nodes.get(&NodeId(n.id)).map_or(0.0, UiNode::scroll_y).clamp(0.0, max_scroll);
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
        if !node.is_kind(NodeKind::Input) {
            return;
        }
        let Some(state) = node.input() else {
            return;
        };
        let value = state.edit.text.as_deref().unwrap_or("");
        let scroll = if value.is_empty() {
            0.0
        } else {
            let pad = input_padding(&node.style);
            let inner_w = (rect.w - pad.horizontal()).max(0.0);
            let visible_h = (rect.h - pad.vertical()).max(0.0);
            let layout = input_layout(node, inner_w);
            let caret = state.edit.caret.min(value.len());
            let (top, _) = layout.caret_position(caret);
            let bottom = top + layout.line_height;
            let max_scroll = (layout.height - visible_h).max(0.0);
            let mut scroll = state.scroll.scroll_y;
            if top - scroll < 0.0 {
                scroll = top;
            }
            if bottom - scroll > visible_h {
                scroll = bottom - visible_h;
            }
            scroll.clamp(0.0, max_scroll)
        };
        if (scroll - state.scroll.scroll_y).abs() > 0.01 {
            if let Some(n) = self.nodes.get_mut(&id) {
                n.set_scroll_y(scroll);
            }
            self.dirty = true;
        }
    }

    pub fn invalidate_layout(&mut self) {
        self.layout_dirty = true;
    }

    pub fn node_rect(&self, id: NodeId) -> Option<Rect> {
        self.flat_node(id).map(|n| n.rect)
    }

    fn to_layout_node(&self, id: NodeId, as_portal_root: bool) -> Option<LayoutNode> {
        let node = self.nodes.get(&id)?;
        if (node.portal && !as_portal_root)
            || (Some(id) != self.root && node.style.layout.display == apus_style::Display::None)
        {
            return None;
        }
        let mut style = node.style.layout.clone();
        let (kind, children) = match &node.body {
            NodeBody::Text(_) => (LayoutKind::Text, Vec::new()),
            NodeBody::Image(_) => {
                if style.width.is_none() {
                    style.width = Some(apus_style::Dimension::Px(48.0));
                }
                if style.height.is_none() {
                    style.height = Some(apus_style::Dimension::Px(48.0));
                }
                (LayoutKind::View, Vec::new())
            }
            NodeBody::Input(state) => {
                style.padding = input_padding(&node.style);
                if style.height.is_none() {
                    let fs = style.font_size.unwrap_or(14.0);
                    let lh = style.line_height.unwrap_or_else(|| apus_text::line_height(fs));
                    let lines = if state.multiline {
                        state.edit.text.as_deref().map(|t| t.split('\n').count().clamp(2, 6)).unwrap_or(2)
                    } else {
                        1
                    };
                    let h = lh * (lines as f32) + style.padding.vertical();
                    style.height = Some(apus_style::Dimension::Px(h));
                }
                (LayoutKind::View, Vec::new())
            }
            NodeBody::View(_) => {
                (LayoutKind::View, node.children.iter().filter_map(|&cid| self.to_layout_node(cid, false)).collect())
            }
        };
        Some(LayoutNode {
            id: id.0,
            kind,
            style,
            paint: node.style.paint.clone(),
            text: node.text_arc(),
            scroll_y: node.scroll_y(),
            children,
        })
    }
}

#[derive(Default)]
struct RestyleSet {
    single: BTreeSet<NodeId>,
    subtrees: BTreeSet<NodeId>,
}

impl RestyleSet {
    fn node_or_subtree(&mut self, id: NodeId, as_root: bool) {
        if as_root {
            self.subtrees.insert(id);
        } else {
            self.single.insert(id);
        }
    }

    fn expand(&mut self, nodes: &BTreeMap<NodeId, UiNode>) {
        for root in std::mem::take(&mut self.subtrees) {
            collect_subtree_ids(nodes, root, &mut self.single);
        }
    }
}

#[derive(Default)]
struct BatchAccum {
    structural: bool,
    pending_focus: Vec<Option<NodeId>>,
    changed: bool,
    layout_changed: bool,
    restyle: RestyleSet,
}

fn normalize_tokens(tokens: &[(String, String)]) -> BTreeMap<String, String> {
    tokens.iter().map(|(k, v)| (k.strip_prefix("--").unwrap_or(k).to_string(), v.clone())).collect()
}

fn set_map_value(map: &mut BTreeMap<String, String>, key: &str, value: Option<&str>) -> bool {
    match value {
        Some(v) => map.insert(key.to_string(), v.to_string()).as_deref() != Some(v),
        None => map.remove(key).is_some(),
    }
}

fn compile_leaf_op(id: NodeId, op: &TreeOp) -> Result<CompiledOp, RuntimeError> {
    Ok(match op {
        TreeOp::SetStyle { key, value, .. } => CompiledOp::Style(StyleDecl::compile_checked(id, key, value)?),
        TreeOp::SetInlineStyle { decls, .. } => CompiledOp::Inline(compile_decls(id, decls)?),
        TreeOp::SetClassStyle { base, variants, .. } => {
            CompiledOp::Class(compile_decls(id, base)?, compile_variants(id, variants)?)
        }
        _ => CompiledOp::None,
    })
}

enum CompiledOp {
    None,
    Style(StyleDecl),
    Inline(Vec<StyleDecl>),
    Class(Vec<StyleDecl>, Vec<crate::style_resolve::CompiledVariantRule>),
}

struct ShadowNode {
    kind: NodeKind,
    parent: Option<NodeId>,
    children: Vec<NodeId>,
}

struct BatchOverlay<'a> {
    nodes: &'a BTreeMap<NodeId, UiNode>,
    shadow: HashMap<NodeId, ShadowNode>,
    removed: HashSet<NodeId>,
    live_count: usize,
}

impl<'a> BatchOverlay<'a> {
    fn new(nodes: &'a BTreeMap<NodeId, UiNode>) -> Self {
        Self { nodes, shadow: HashMap::new(), removed: HashSet::new(), live_count: nodes.len() }
    }

    fn alive(&self, id: NodeId) -> bool {
        if self.shadow.contains_key(&id) {
            return true;
        }
        self.nodes.contains_key(&id) && !self.removed.contains(&id)
    }

    fn require(&self, id: NodeId) -> Result<(), RuntimeError> {
        if self.alive(id) {
            Ok(())
        } else {
            Err(RuntimeError::UnknownNode(id))
        }
    }

    fn parent(&self, id: NodeId) -> Option<NodeId> {
        if let Some(node) = self.shadow.get(&id) {
            return node.parent;
        }
        self.nodes.get(&id).and_then(|n| n.parent)
    }

    fn links(&mut self, id: NodeId) -> &mut ShadowNode {
        self.shadow.entry(id).or_insert_with(|| {
            let node = &self.nodes[&id];
            ShadowNode { kind: node.kind(), parent: node.parent, children: node.children.clone() }
        })
    }

    fn detach(&mut self, child: NodeId) {
        if let Some(parent) = self.parent(child) {
            self.links(parent).children.retain(|&id| id != child);
        }
    }

    fn create(&mut self, id: NodeId, kind: NodeKind) -> Result<(), RuntimeError> {
        if self.live_count >= MAX_NODES {
            return Err(RuntimeError::QuotaExceeded { limit: MAX_NODES });
        }
        if self.alive(id) {
            return Err(RuntimeError::DuplicateNode(id));
        }
        self.shadow.insert(id, ShadowNode { kind, parent: None, children: Vec::new() });
        self.live_count += 1;
        Ok(())
    }

    fn attach(&mut self, parent: NodeId, child: NodeId, index: usize) -> Result<(), RuntimeError> {
        self.require(parent)?;
        if self.links(parent).kind != NodeKind::View {
            return Err(RuntimeError::NotAContainer(parent));
        }
        self.require(child)?;
        let mut cur = Some(parent);
        while let Some(anc) = cur {
            if anc == child {
                return Err(RuntimeError::CycleDetected { parent, child });
            }
            cur = self.parent(anc);
        }
        self.detach(child);
        let children = &mut self.links(parent).children;
        children.insert(index.min(children.len()), child);
        self.links(child).parent = Some(parent);
        Ok(())
    }

    fn remove(&mut self, id: NodeId) -> Result<(), RuntimeError> {
        self.require(id)?;
        self.detach(id);
        let mut stack = vec![id];
        while let Some(cur) = stack.pop() {
            if let Some(node) = self.shadow.remove(&cur) {
                stack.extend(node.children);
            } else {
                stack.extend(&self.nodes[&cur].children);
            }
            self.removed.insert(cur);
            self.live_count -= 1;
        }
        Ok(())
    }
}

fn bubble<T>(
    nodes: &BTreeMap<NodeId, UiNode>,
    start: Option<NodeId>,
    mut visit: impl FnMut(NodeId, &UiNode) -> Option<T>,
) -> Option<T> {
    for (id, node) in ancestor_chain(nodes, start) {
        if node.disabled {
            continue;
        }
        if let Some(found) = visit(id, node) {
            return Some(found);
        }
    }
    None
}

pub(crate) fn collect_event_path(
    nodes: &BTreeMap<NodeId, UiNode>,
    start: Option<NodeId>,
    event: EventKind,
) -> Option<EventPath> {
    let target = start?;
    let listeners: Vec<EventTarget> = ancestor_chain(nodes, start)
        .filter(|(_, node)| !node.disabled)
        .filter_map(|(node, node_ref)| node_ref.events.get(&event).map(|&handler| EventTarget { node, handler }))
        .collect();
    (!listeners.is_empty()).then_some(EventPath { target, listeners })
}

fn resolve_anchor_position(anchor: Rect, w: f32, h: f32, vp_w: f32, vp_h: f32, cfg: PortalAnchor) -> (f32, f32) {
    let center_x = anchor.x + (anchor.w - w) * 0.5;
    let center_y = anchor.y + (anchor.h - h) * 0.5;
    let compute = |placement: AnchorPlacement| -> (f32, f32) {
        let top = anchor.y - cfg.offset - h;
        let bottom = anchor.bottom() + cfg.offset;
        let left = anchor.x - cfg.offset - w;
        let right = anchor.right() + cfg.offset;
        match placement {
            AnchorPlacement::Top => (center_x, top),
            AnchorPlacement::TopStart => (anchor.x, top),
            AnchorPlacement::TopEnd => (anchor.right() - w, top),
            AnchorPlacement::Bottom => (center_x, bottom),
            AnchorPlacement::BottomStart => (anchor.x, bottom),
            AnchorPlacement::BottomEnd => (anchor.right() - w, bottom),
            AnchorPlacement::Left => (left, center_y),
            AnchorPlacement::LeftStart => (left, anchor.y),
            AnchorPlacement::LeftEnd => (left, anchor.bottom() - h),
            AnchorPlacement::Right => (right, center_y),
            AnchorPlacement::RightStart => (right, anchor.y),
            AnchorPlacement::RightEnd => (right, anchor.bottom() - h),
        }
    };
    let vertical = |p: AnchorPlacement| {
        matches!(
            p,
            AnchorPlacement::Top
                | AnchorPlacement::TopStart
                | AnchorPlacement::TopEnd
                | AnchorPlacement::Bottom
                | AnchorPlacement::BottomStart
                | AnchorPlacement::BottomEnd
        )
    };
    let is_top =
        |p: AnchorPlacement| matches!(p, AnchorPlacement::Top | AnchorPlacement::TopStart | AnchorPlacement::TopEnd);
    let is_left =
        |p: AnchorPlacement| matches!(p, AnchorPlacement::Left | AnchorPlacement::LeftStart | AnchorPlacement::LeftEnd);
    let flipped = |p: AnchorPlacement| -> AnchorPlacement {
        match p {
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
        let overflows = if vertical(cfg.placement) {
            if is_top(cfg.placement) {
                y < 0.0
            } else {
                y + h > vp_h
            }
        } else if is_left(cfg.placement) {
            x < 0.0
        } else {
            x + w > vp_w
        };
        if overflows {
            let (fx, fy) = compute(flipped(cfg.placement));
            let flip_fits = if vertical(cfg.placement) {
                if is_top(cfg.placement) {
                    fy + h <= vp_h
                } else {
                    fy >= 0.0
                }
            } else if is_left(cfg.placement) {
                fx + w <= vp_w
            } else {
                fx >= 0.0
            };
            if flip_fits {
                x = fx;
                y = fy;
            }
        }
    }
    ((x).clamp(0.0, (vp_w - w).max(0.0)), (y).clamp(0.0, (vp_h - h).max(0.0)))
}
