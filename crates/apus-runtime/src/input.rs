use std::sync::Arc;

use apus_style::{Cursor, Overflow, UserSelect};

use crate::paint::{input_layout, input_padding, layout_text, to_text_align};
use crate::types::{
    CursorStyle, Drag, EventKind, EventPath, EventTarget, HandlerId, InputDispatch, KeyAction, KeyDownDispatch, NodeId,
    NodeKind, Scrollbar, UiNode,
};
use crate::{bubble, collect_event_path, UiTree};

impl UiTree {
    pub fn hit_test(&self, x: f32, y: f32) -> Option<NodeId> {
        let layout = self.last_layout.as_ref()?;
        for n in layout.flat.iter().rev() {
            let id = NodeId(n.id);
            if let Some(c) = n.clip {
                if x < c.x || x > c.right() || y < c.y || y > c.bottom() {
                    continue;
                }
            }
            if x >= n.rect.x
                && x <= n.rect.x + n.rect.w
                && y >= n.rect.y
                && y <= n.rect.y + n.rect.h
                && self.node_enabled(id)
            {
                return Some(id);
            }
        }
        None
    }

    /// Shared ancestors stay entered across sibling moves.
    pub fn pointer_boundaries(&mut self, position: Option<(f32, f32)>) -> Vec<(&'static str, EventPath)> {
        let hit =
            position.and_then(|(x, y)| if self.scrollbar_at(x, y).is_none() { self.hit_test(x, y) } else { None });
        let mut next = Vec::new();
        bubble(&self.nodes, hit, |id, _| {
            next.push(id);
            None::<()>
        });
        next.reverse();
        let common = self.pointer_path.iter().zip(&next).take_while(|(a, b)| a == b).count();
        let mut events = Vec::new();
        for (id, kind, name) in self.pointer_path[common..]
            .iter()
            .rev()
            .map(|id| (*id, EventKind::PointerLeave, "pointerleave"))
            .chain(next[common..].iter().map(|id| (*id, EventKind::PointerEnter, "pointerenter")))
        {
            if let Some(&handler) = self.nodes.get(&id).filter(|n| !n.disabled).and_then(|n| n.events.get(&kind)) {
                events.push((name, EventPath { target: id, listeners: vec![EventTarget { node: id, handler }] }));
            }
        }
        self.pointer_path = next;
        if position.is_none() {
            self.clear_hover();
        }
        events
    }

    pub fn dispatch_pointer_move(&mut self, x: f32, y: f32) -> (bool, CursorStyle) {
        match self.drag {
            Some(Drag::Scrollbar { bar, grab }) => {
                let target = bar.scroll_for_thumb_top(y - grab);
                if self.scroll_container_to(bar.container, target) {
                    self.dirty = true;
                    self.layout_dirty = true;
                    return (true, CursorStyle::Default);
                }
                return (false, CursorStyle::Default);
            }
            Some(Drag::TextSelect { node }) => {
                self.extend_text_selection(node, x, y);
                return (true, CursorStyle::Text);
            }
            Some(Drag::InputSelect { node }) => {
                self.update_drag_caret(node, self.input_offset_at(node, x, y), true);
                return (true, CursorStyle::Text);
            }
            None => {}
        }
        if self.scrollbar_at(x, y).is_some() {
            return (self.clear_hover(), CursorStyle::Default);
        }
        let hit = self.hit_test(x, y);
        let mut cursor = CursorStyle::Default;
        let mut hover_target = None;
        bubble(&self.nodes, hit, |id, node| {
            if hover_target.is_none() && node.accepts_hover() {
                hover_target = Some(id);
            }
            if cursor == CursorStyle::Default {
                cursor = match node.style.cursor {
                    Cursor::Default => CursorStyle::Default,
                    Cursor::Pointer => CursorStyle::Pointer,
                    Cursor::Text => CursorStyle::Text,
                    Cursor::Auto => {
                        if node.is_kind(NodeKind::Input) || node.style.user_select == UserSelect::Text {
                            CursorStyle::Text
                        } else if node.events.contains_key(&EventKind::Click) {
                            CursorStyle::Pointer
                        } else {
                            CursorStyle::Default
                        }
                    }
                };
            }
            None::<()>
        });
        (self.hover_changed(hover_target), cursor)
    }

    fn update_drag_caret(&mut self, node: NodeId, offset: Option<usize>, scroll: bool) {
        let Some(offset) = offset else {
            return;
        };
        let Some(state) = self.nodes.get_mut(&node).and_then(UiNode::input_mut) else {
            return;
        };
        if state.edit.caret != offset {
            state.edit.caret = offset;
            self.dirty = true;
        }
        if scroll {
            self.sync_input_scroll(node);
        }
    }

    pub fn dispatch_pointer_up(&mut self) -> bool {
        let prev_active = self.active.take();
        let had_drag = self.drag.take().is_some();
        if prev_active.is_some() {
            self.refresh_interaction_targets(&[prev_active]);
        }
        if prev_active.is_some() || had_drag {
            self.dirty = true;
            true
        } else {
            false
        }
    }

    pub fn selected_text(&self) -> Option<String> {
        if let Some(id) = self.focused {
            let node = self.nodes.get(&id)?;
            if node.is_kind(NodeKind::Input) {
                if let Some((lo, hi)) = node.selection_range() {
                    return Some(node.text()?[lo..hi].to_string());
                }
            }
        }
        let parts: Vec<_> = self
            .selected_text_nodes
            .iter()
            .filter_map(|id| {
                let node = self.nodes.get(id)?;
                let (lo, hi) = node.selection_range()?;
                node.text()?.get(lo..hi)
            })
            .collect();
        (!parts.is_empty()).then(|| parts.join("\n"))
    }

    fn clear_text_selection(&mut self) {
        for id in self.selected_text_nodes.drain(..) {
            if let Some(node) = self.nodes.get_mut(&id) {
                if node.clear_selection() {
                    self.dirty = true;
                }
            }
        }
    }

    fn extend_text_selection(&mut self, origin: NodeId, x: f32, y: f32) {
        let Some(anchor) = self.nodes.get(&origin).and_then(UiNode::text_body).and_then(|t| t.selection_anchor) else {
            return;
        };
        let selectable = |id: &NodeId| {
            self.nodes.get(id).is_some_and(|n| {
                n.is_kind(NodeKind::Text) && n.style.user_select == UserSelect::Text && self.node_enabled(*id)
            })
        };
        let Some(end) = self.hit_test(x, y).filter(selectable) else {
            if self.selected_text_nodes.len() == 1 {
                self.update_drag_caret(origin, self.text_offset_at(origin, x, y), false);
            }
            return;
        };
        let Some(offset) = self.text_offset_at(end, x, y) else { return };
        let ids: Vec<_> =
            if origin == end { vec![origin] } else { self.document_order().into_iter().filter(selectable).collect() };
        let Some(start) = ids.iter().position(|id| *id == origin) else { return };
        let Some(stop) = ids.iter().position(|id| *id == end) else { return };
        self.clear_text_selection();
        for &id in &ids[start.min(stop)..=start.max(stop)] {
            let Some(body) = self.nodes.get_mut(&id).and_then(UiNode::text_body_mut) else { continue };
            let len = body.text.as_deref().map_or(0, str::len);
            let anchor = if id == origin {
                anchor
            } else if start > stop {
                len
            } else {
                0
            };
            let caret = if id == end {
                offset
            } else if start > stop {
                0
            } else {
                len
            };
            body.selection_anchor = Some(anchor);
            body.caret = caret;
            self.selected_text_nodes.push(id);
        }
    }

    pub fn cut_selection(&mut self) -> (Option<String>, InputDispatch) {
        let Some((id, node)) = self.focused_node_mut() else {
            return (None, InputDispatch::None);
        };
        if node.selection_range().is_none() {
            return (None, InputDispatch::None);
        }
        node.record_undo();
        let cut = node.drain_selection();
        let Some(selected) = cut else {
            return (None, InputDispatch::None);
        };
        let dispatch = self.finish_and_scroll(id);
        (Some(selected), dispatch)
    }

    fn focused_node_mut(&mut self) -> Option<(NodeId, &mut UiNode)> {
        let id = self.focused.filter(|&id| self.node_enabled(id))?;
        let node = self.nodes.get_mut(&id)?;
        node.is_kind(NodeKind::Input).then_some((id, node))
    }

    fn finish_and_scroll(&mut self, id: NodeId) -> InputDispatch {
        let dispatch = self.finish_input_edit(id);
        self.sync_input_scroll(id);
        dispatch
    }

    fn redraw_input(&mut self, id: NodeId) -> InputDispatch {
        self.dirty = true;
        self.sync_input_scroll(id);
        InputDispatch::RedrawOnly
    }

    fn finish_input_edit(&mut self, id: NodeId) -> InputDispatch {
        self.dirty = true;
        self.partial_viewport = None;
        let Some(node) = self.nodes.get(&id) else {
            return InputDispatch::RedrawOnly;
        };
        if node.is_multiline() {
            self.layout_dirty = true;
        }
        match node.events.get(&EventKind::Input).copied() {
            Some(handler) => {
                InputDispatch::Callback { node: id, handler, value: node.text().unwrap_or("").to_string() }
            }
            None => InputDispatch::RedrawOnly,
        }
    }

    pub fn dispatch_click(&mut self, x: f32, y: f32) -> Option<(NodeId, HandlerId)> {
        self.dispatch_click_path(x, y).and_then(|path| path.listeners.first().map(|t| (t.node, t.handler)))
    }

    pub fn dispatch_click_path(&mut self, x: f32, y: f32) -> Option<EventPath> {
        if let Some(bar) = self.scrollbar_at(x, y) {
            let on_thumb = y >= bar.thumb.y && y <= bar.thumb.y + bar.thumb.h;
            let grab = if on_thumb { y - bar.thumb.y } else { bar.thumb_h * 0.5 };
            let target = bar.scroll_for_thumb_top(y - grab);
            if self.scroll_container_to(bar.container, target) {
                self.layout_dirty = true;
            }
            self.drag = Some(Drag::Scrollbar { bar, grab });
            self.dirty = true;
            return None;
        }

        let hit = self.hit_test(x, y);
        let mut focus_target = None;
        let mut selectable_target = None;
        bubble(&self.nodes, hit, |id, node| {
            if node.is_kind(NodeKind::Input) || node.focusable {
                focus_target = Some(id);
                return Some(());
            }
            if selectable_target.is_none() && node.is_kind(NodeKind::Text) && node.style.user_select == UserSelect::Text
            {
                selectable_target = Some(id);
            }
            None
        });

        self.clear_text_selection();
        self.set_focus(focus_target);

        if let Some(id) = focus_target.filter(|id| self.nodes.get(id).is_some_and(|n| n.is_kind(NodeKind::Input))) {
            self.drag = Some(Drag::InputSelect { node: id });
            if self.place_caret(id, self.input_offset_at(id, x, y)) {
                self.sync_input_scroll(id);
            }
        } else if let Some(id) = selectable_target {
            self.selected_text_nodes.push(id);
            self.drag = Some(Drag::TextSelect { node: id });
            self.place_caret(id, self.text_offset_at(id, x, y));
        }

        let path = collect_event_path(&self.nodes, hit, EventKind::Click)?;
        let first_id = path.listeners[0].node;
        let prev_active = self.active;
        self.active = Some(first_id);
        self.refresh_interaction_targets(&[prev_active, Some(first_id)]);
        self.dirty = true;
        Some(path)
    }

    fn place_caret(&mut self, id: NodeId, offset: Option<usize>) -> bool {
        let Some(offset) = offset else {
            return false;
        };
        if let Some(node) = self.nodes.get_mut(&id) {
            node.place_caret(offset);
        }
        self.dirty = true;
        true
    }

    fn set_scroll(&mut self, id: NodeId, next: f32) -> bool {
        let Some(node) = self.nodes.get_mut(&id) else {
            return false;
        };
        node.set_scroll_y(next)
    }

    fn scroll_container_by(&mut self, id: NodeId, next: f32, max_y: f32) -> bool {
        if !self.set_scroll(id, next) {
            return false;
        }
        if let Some(node) = self.nodes.get_mut(&id) {
            if node.auto_scroll() {
                node.set_stick_to_bottom((max_y - next) <= 4.0);
            }
        }
        self.emit_scroll_event(id);
        true
    }

    fn scroll_container_to(&mut self, id: NodeId, target: f32) -> bool {
        let Some(node) = self.nodes.get_mut(&id) else {
            return false;
        };
        if node.set_scroll_y(target) {
            node.set_stick_to_bottom(false);
            self.emit_scroll_event(id);
            true
        } else {
            false
        }
    }

    fn hover_changed(&mut self, next: Option<NodeId>) -> bool {
        let changed = self.hovered != next;
        if changed {
            let prev = self.hovered;
            self.hovered = next;
            self.refresh_interaction_targets(&[prev, next]);
            self.dirty = true;
        }
        changed
    }

    fn clear_hover(&mut self) -> bool {
        if let Some(id) = self.hovered.take() {
            self.refresh_interaction_targets(&[Some(id)]);
            self.dirty = true;
            true
        } else {
            false
        }
    }

    fn scrollbar_at(&self, x: f32, y: f32) -> Option<Scrollbar> {
        self.scrollbars.iter().rev().copied().find(|bar| {
            self.node_enabled(bar.container)
                && x >= bar.rect.right() - 12.0
                && x <= bar.rect.right()
                && y >= bar.rect.y
                && y <= bar.rect.bottom()
                && bar.clip.is_none_or(|c| x >= c.x && x <= c.right() && y >= c.y && y <= c.bottom())
        })
    }

    fn text_offset_at(&self, id: NodeId, x: f32, y: f32) -> Option<usize> {
        let node = self.nodes.get(&id)?;
        let rect = self.node_rect(id)?;
        let text = node.text().unwrap_or("");
        if text.is_empty() {
            return Some(0);
        }
        let padding = node.style.layout.padding;
        let inner_w = (rect.w - padding.horizontal()).max(0.0);
        let layout = layout_text(
            text,
            &node.style,
            Some(inner_w),
            to_text_align(node.style.text_align),
            node.style.layout.truncate,
        );
        Some(layout.hit(x - (rect.x + padding.left), y - (rect.y + padding.top)))
    }

    fn input_offset_at(&self, id: NodeId, x: f32, y: f32) -> Option<usize> {
        let node = self.nodes.get(&id)?;
        if !node.is_kind(NodeKind::Input) {
            return None;
        }
        let rect = self.node_rect(id)?;
        let text = node.text().unwrap_or("");
        if text.is_empty() {
            return Some(0);
        }
        let pad = input_padding(&node.style);
        let inner_w = (rect.w - pad.horizontal()).max(0.0);
        let layout = input_layout(node, inner_w);
        Some(layout.hit(x - (rect.x + pad.left), y - (rect.y + pad.top) + node.scroll_y()))
    }

    pub fn dispatch_text(&mut self, incoming: &str) -> InputDispatch {
        if incoming.is_empty() {
            return InputDispatch::None;
        }
        let Some((id, node)) = self.focused_node_mut() else {
            return InputDispatch::None;
        };
        node.record_undo();
        node.drain_selection();
        let Some(state) = node.input_mut() else {
            return InputDispatch::None;
        };
        let caret = state.edit.caret.min(state.edit.text.as_deref().map_or(0, str::len));
        let text = insert_at(state.edit.text.as_deref().unwrap_or(""), caret, incoming);
        state.edit.caret = apus_text::next_grapheme(&text, caret + incoming.len() - 1);
        state.edit.text = Some(text);
        state.composing = None;
        self.finish_and_scroll(id)
    }

    pub fn dispatch_ime(&mut self, text: &str, committed: bool) -> InputDispatch {
        if committed && !text.is_empty() {
            return self.dispatch_text(text);
        }
        let Some((_, node)) = self.focused_node_mut() else {
            return InputDispatch::None;
        };
        let Some(state) = node.input_mut() else {
            return InputDispatch::None;
        };
        let next = (!text.is_empty()).then(|| text.to_string());
        if state.composing == next {
            return InputDispatch::None;
        }
        state.composing = next;
        self.dirty = true;
        InputDispatch::RedrawOnly
    }

    pub fn dispatch_key(&mut self, key: KeyAction) -> InputDispatch {
        if let KeyAction::Tab { backwards } = key {
            return if self.focus_step(backwards) { InputDispatch::RedrawOnly } else { InputDispatch::None };
        }
        let Some(id) = self.focused else {
            return InputDispatch::None;
        };
        if !self.node_enabled(id) {
            return InputDispatch::None;
        }
        if key == KeyAction::Escape {
            self.set_focus(None);
            return InputDispatch::RedrawOnly;
        }
        if self.nodes.get(&id).is_none_or(|n| !n.is_kind(NodeKind::Input)) {
            return InputDispatch::None;
        }
        let input_inner_w = self.node_rect(id).map_or(0.0, |r| {
            let pad = self.nodes.get(&id).map_or(0.0, |n| input_padding(&n.style).horizontal());
            (r.w - pad).max(0.0)
        });
        let Some(node) = self.nodes.get_mut(&id) else {
            return InputDispatch::None;
        };
        if node.input().is_some_and(|state| state.composing.is_some()) {
            return InputDispatch::None;
        }
        match key {
            KeyAction::Enter => {
                let value = node.text().unwrap_or("").to_string();
                match node.events.get(&EventKind::Submit).copied() {
                    Some(h) => InputDispatch::Callback { node: id, handler: h, value },
                    None if node.is_multiline() => self.dispatch_text("\n"),
                    None => InputDispatch::None,
                }
            }
            KeyAction::InsertNewline => {
                if node.is_multiline() {
                    self.dispatch_text("\n")
                } else {
                    InputDispatch::None
                }
            }
            KeyAction::SelectAll => {
                let Some(state) = node.input_mut() else {
                    return InputDispatch::None;
                };
                let len = state.edit.text.as_deref().map_or(0, str::len);
                if len == 0 {
                    return InputDispatch::None;
                }
                state.edit.selection_anchor = Some(0);
                state.edit.caret = len;
                self.dirty = true;
                InputDispatch::RedrawOnly
            }
            KeyAction::Backspace | KeyAction::Delete => {
                if node.selection_range().is_some() {
                    node.record_undo();
                    node.drain_selection();
                    return self.finish_and_scroll(id);
                }
                let Some(state) = node.input_mut() else {
                    return InputDispatch::None;
                };
                let text = state.edit.text.as_deref().unwrap_or("");
                let caret = state.edit.caret.min(text.len());
                let range = if key == KeyAction::Backspace {
                    if caret == 0 {
                        return InputDispatch::None;
                    }
                    (apus_text::prev_grapheme(text, caret), caret)
                } else {
                    if caret >= text.len() {
                        return InputDispatch::None;
                    }
                    (caret, apus_text::next_grapheme(text, caret))
                };
                node.record_undo();
                let Some(state) = node.input_mut() else {
                    return InputDispatch::None;
                };
                let stored = state.edit.text.get_or_insert_with(|| Arc::from(""));
                let mut buf = String::from(stored.as_ref());
                buf.replace_range(range.0..range.1, "");
                *stored = Arc::from(buf);
                state.edit.caret = apus_text::clamp_caret(stored, range.0);
                self.finish_and_scroll(id)
            }
            KeyAction::Undo | KeyAction::Redo => {
                let moved = if key == KeyAction::Undo { node.undo() } else { node.redo() };
                if !moved {
                    return InputDispatch::None;
                }
                self.finish_and_scroll(id)
            }
            KeyAction::Left | KeyAction::Right => {
                let Some(state) = node.input_mut() else {
                    return InputDispatch::None;
                };
                state.edit.selection_anchor = None;
                let text = state.edit.text.as_deref().unwrap_or("");
                let caret = state.edit.caret.min(text.len());
                let next = if key == KeyAction::Left {
                    if caret == 0 {
                        return InputDispatch::None;
                    }
                    apus_text::prev_grapheme(text, caret)
                } else {
                    if caret >= text.len() {
                        return InputDispatch::None;
                    }
                    apus_text::next_grapheme(text, caret)
                };
                state.edit.caret = next;
                self.redraw_input(id)
            }
            KeyAction::Up | KeyAction::Down => {
                if !node.is_multiline() {
                    return InputDispatch::None;
                }
                let text = node.text().unwrap_or("");
                let layout = input_layout(node, input_inner_w);
                let caret = node.input().map_or(0, |s| s.edit.caret.min(text.len()));
                let line = layout.line_of(caret);
                let (_, x) = layout.caret_position(caret);
                let target_line = if key == KeyAction::Up {
                    line.saturating_sub(1)
                } else {
                    (line + 1).min(layout.lines.len().saturating_sub(1))
                };
                let next = if target_line == line {
                    if key == KeyAction::Up {
                        layout.lines[line].start
                    } else {
                        layout.lines[line].end
                    }
                } else {
                    let target = &layout.lines[target_line];
                    layout.hit(x, target.top + layout.line_height * 0.5)
                };
                if !node.set_caret(next) {
                    return InputDispatch::None;
                }
                self.redraw_input(id)
            }
            KeyAction::Home | KeyAction::End => {
                let text = node.text().unwrap_or("");
                let layout = input_layout(node, input_inner_w);
                let caret = node.input().map_or(0, |s| s.edit.caret.min(text.len()));
                let line = layout.line_of(caret);
                let next = if key == KeyAction::Home { layout.lines[line].start } else { layout.lines[line].end };
                if !node.set_caret(next) {
                    return InputDispatch::None;
                }
                self.redraw_input(id)
            }
            KeyAction::Escape => unreachable!(),
            KeyAction::Tab { .. } => unreachable!(),
        }
    }

    fn input_ids_in_tree_order(&self) -> Vec<NodeId> {
        let candidates = match self.active_focus_trap() {
            Some(trap_id) => self.subtree_order(trap_id),
            None => self.document_order(),
        };
        candidates.into_iter().filter(|&id| self.is_focusable(id)).collect()
    }

    fn focus_step(&mut self, backwards: bool) -> bool {
        let inputs = self.input_ids_in_tree_order();
        let Some(&first) = inputs.first() else {
            return false;
        };
        let current = self.focused.and_then(|id| inputs.iter().position(|&input| input == id));
        let next = match current {
            Some(index) if backwards => inputs[(index + inputs.len() - 1) % inputs.len()],
            Some(index) => inputs[(index + 1) % inputs.len()],
            None if backwards => *inputs.last().unwrap_or(&first),
            None => first,
        };
        self.set_focus_inner(Some(next), true)
    }

    pub fn dispatch_pointer_down(&mut self, x: f32, y: f32) -> Option<(NodeId, HandlerId)> {
        let (path, _) = self.dispatch_pointer_down_path(x, y);
        path.and_then(|p| p.listeners.first().map(|t| (t.node, t.handler)))
    }

    pub fn dispatch_pointer_down_path(&mut self, x: f32, y: f32) -> (Option<EventPath>, Vec<EventTarget>) {
        let hit = self.hit_test(x, y);
        let path = collect_event_path(&self.nodes, hit, EventKind::PointerDown);
        let outside: Vec<EventTarget> = self
            .document_order()
            .into_iter()
            .filter_map(|id| {
                let node = self.nodes.get(&id)?;
                let handler = *node.events.get(&EventKind::PointerDownOutside)?;
                if !self.node_enabled(id) {
                    return None;
                }
                let inside = hit.is_some_and(|h| self.subtree_contains(id, h));
                (!inside).then_some(EventTarget { node: id, handler })
            })
            .collect();
        let active_target = path
            .as_ref()
            .and_then(|p| p.listeners.first().map(|t| t.node))
            .or_else(|| bubble(&self.nodes, hit, |id, node| node.accepts_active().then_some(id)));
        if self.active != active_target {
            let prev = self.active;
            self.active = active_target;
            self.refresh_interaction_targets(&[prev, active_target]);
            self.dirty = true;
        }
        (path, outside)
    }

    pub fn dispatch_key_down(&self, key: &str) -> Option<KeyDownDispatch> {
        let (path, k) = self.dispatch_key_down_path(key)?;
        let first = path.listeners.first()?;
        Some(KeyDownDispatch { node: first.node, handler: first.handler, key: k })
    }

    pub fn dispatch_key_down_path(&self, key: &str) -> Option<(EventPath, String)> {
        let start = self.focused.or(self.root).filter(|&id| self.node_enabled(id));
        let path = collect_event_path(&self.nodes, start, EventKind::KeyDown)?;
        Some((path, key.to_string()))
    }

    pub fn dispatch_wheel(&mut self, x: f32, y: f32, delta_y: f32) -> bool {
        if !delta_y.is_finite() {
            return false;
        }
        let mut delta_y = delta_y;
        let mut changed = false;
        let mut cur = self.scrollbar_at(x, y).map(|bar| bar.container).or_else(|| self.hit_test(x, y));
        while let Some(id) = cur {
            let Some(node) = self.nodes.get(&id) else {
                break;
            };
            cur = node.parent;
            if node.disabled {
                continue;
            }
            let previous = node.scroll_y();
            if node.is_kind(NodeKind::Input) {
                let text = node.text().unwrap_or("");
                if !text.is_empty() {
                    if let Some(rect) = self.node_rect(id) {
                        let pad = input_padding(&node.style);
                        let inner_w = (rect.w - pad.horizontal()).max(0.0);
                        let visible_h = (rect.h - pad.vertical()).max(0.0);
                        let layout = input_layout(node, inner_w);
                        let max_scroll = (layout.height - visible_h).max(0.0);
                        if max_scroll > 0.0 {
                            let next = (node.scroll_y() + delta_y).clamp(0.0, max_scroll);
                            if self.set_scroll(id, next) {
                                self.dirty = true;
                                changed = true;
                                delta_y -= next - previous;
                            }
                            if delta_y.abs() < 0.001 {
                                break;
                            }
                            continue;
                        }
                    }
                }
            }
            if node.style.layout.overflow == Overflow::Scroll {
                let max_y = self.flat_node(id).map_or(0.0, |n| (n.content_height - n.rect.h).max(0.0));
                if max_y > 0.0 {
                    let next = (node.scroll_y() + delta_y).clamp(0.0, max_y);
                    if self.scroll_container_by(id, next, max_y) {
                        self.dirty = true;
                        self.layout_dirty = true;
                        changed = true;
                        delta_y -= next - previous;
                    }
                    if delta_y.abs() < 0.001 {
                        break;
                    }
                }
            }
        }
        changed
    }
}

fn insert_at(text: &str, caret: usize, incoming: &str) -> Arc<str> {
    let mut next = String::with_capacity(text.len() + incoming.len());
    next.push_str(&text[..caret]);
    next.push_str(incoming);
    next.push_str(&text[caret..]);
    Arc::from(next)
}
