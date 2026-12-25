use apus_style::{Cursor, Overflow, UserSelect};

use crate::paint::{input_layout, input_padding, layout_text, to_text_align};
use crate::types::{
    next_char_boundary, prev_char_boundary, CursorStyle, Drag, EventKind, EventPath, EventTarget, HandlerId,
    InputDispatch, KeyAction, KeyDownDispatch, NodeId, NodeKind, Scrollbar, UiNode,
};
use crate::{bubble, collect_event_path, UiTree};

impl UiTree {
    pub fn hit_test(&self, x: f32, y: f32) -> Option<NodeId> {
        for hb in self.hit_boxes.iter().rev() {
            if self.nodes.get(&hb.id).is_none_or(|n| n.disabled) {
                continue;
            }
            if let Some(c) = hb.clip {
                if x < c.x || x > c.right() || y < c.y || y > c.bottom() {
                    continue;
                }
            }
            if x >= hb.rect.x && x <= hb.rect.x + hb.rect.w && y >= hb.rect.y && y <= hb.rect.y + hb.rect.h {
                return Some(hb.id);
            }
        }
        None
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
                self.update_drag_caret(node, self.text_offset_at(node, x, y), false);
                return (true, CursorStyle::Text);
            }
            Some(Drag::InputSelect { node }) => {
                self.update_drag_caret(node, self.input_offset_at(node, x, y), true);
                return (true, CursorStyle::Text);
            }
            None => {}
        }
        if self.scrollbar_at(x, y).is_some() {
            let prev = self.hovered.take();
            if prev.is_some() {
                self.refresh_interaction_targets(&[prev]);
                self.dirty = true;
            }
            return (prev.is_some(), CursorStyle::Default);
        }
        let hit = self.hit_test(x, y);
        let mut cursor = CursorStyle::Default;
        let mut hover_target = None;
        bubble(&self.nodes, hit, |id, node| {
            if hover_target.is_none()
                && (node.has_hover_variant() || node.is_group || node.events.contains_key(&EventKind::Click))
            {
                hover_target = Some(id);
            }
            if cursor == CursorStyle::Default {
                cursor = match node.style.cursor {
                    Cursor::Default => CursorStyle::Default,
                    Cursor::Pointer => CursorStyle::Pointer,
                    Cursor::Text => CursorStyle::Text,
                    Cursor::Auto => {
                        if node.kind == NodeKind::Input || node.style.user_select == UserSelect::Text {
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
        let changed = self.hovered != hover_target;
        if changed {
            let prev = self.hovered;
            self.hovered = hover_target;
            self.refresh_interaction_targets(&[prev, hover_target]);
            self.dirty = true;
        }
        (changed, cursor)
    }

    fn update_drag_caret(&mut self, node: NodeId, offset: Option<usize>, scroll: bool) {
        let Some(offset) = offset else {
            return;
        };
        if let Some(n) = self.nodes.get_mut(&node) {
            if n.caret != offset {
                n.caret = offset;
                self.dirty = true;
            }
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
            if node.kind == NodeKind::Input {
                if let Some((lo, hi)) = node.selection_range() {
                    return Some(node.text.as_deref()?[lo..hi].to_string());
                }
            }
        }
        let id = self.selected_text_node?;
        let node = self.nodes.get(&id)?;
        let (lo, hi) = node.selection_range()?;
        Some(node.text.as_deref()?[lo..hi].to_string())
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
        let id = self.focused?;
        let node = self.nodes.get_mut(&id)?;
        (node.kind == NodeKind::Input && !node.disabled).then_some((id, node))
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
        let Some(node) = self.nodes.get(&id) else {
            return InputDispatch::RedrawOnly;
        };
        if node.multiline {
            self.layout_dirty = true;
        }
        match node.events.get(&EventKind::Input).copied() {
            Some(handler) => {
                InputDispatch::Callback { node: id, handler, value: node.text.clone().unwrap_or_default() }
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
            if node.kind == NodeKind::Input || node.focusable {
                focus_target = Some(id);
                return Some(());
            }
            if selectable_target.is_none() && node.kind == NodeKind::Text && node.style.user_select == UserSelect::Text
            {
                selectable_target = Some(id);
            }
            None
        });

        if self.selected_text_node != selectable_target {
            if let Some(prev) = self.selected_text_node {
                if let Some(node) = self.nodes.get_mut(&prev) {
                    node.selection_anchor = None;
                }
            }
            self.selected_text_node = selectable_target;
            self.dirty = true;
        }
        self.set_focus(focus_target);

        if let Some(id) = focus_target.filter(|id| self.nodes.get(id).is_some_and(|n| n.kind == NodeKind::Input)) {
            self.drag = Some(Drag::InputSelect { node: id });
            if self.place_caret(id, self.input_offset_at(id, x, y)) {
                self.sync_input_scroll(id);
            }
        } else if let Some(id) = selectable_target {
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
            node.selection_anchor = Some(offset);
            node.caret = offset;
        }
        self.dirty = true;
        true
    }

    fn set_scroll(&mut self, id: NodeId, next: f32) -> bool {
        let Some(node) = self.nodes.get_mut(&id) else {
            return false;
        };
        if (node.scroll_y - next).abs() <= 0.01 {
            return false;
        }
        node.scroll_y = next;
        true
    }

    fn scroll_container_by(&mut self, id: NodeId, next: f32, max_y: f32) -> bool {
        if !self.set_scroll(id, next) {
            return false;
        }
        if let Some(node) = self.nodes.get_mut(&id) {
            if node.auto_scroll {
                node.stick_to_bottom = (max_y - next) <= 4.0;
            }
        }
        self.emit_scroll_event(id);
        true
    }

    fn scroll_container_to(&mut self, id: NodeId, target: f32) -> bool {
        let Some(node) = self.nodes.get_mut(&id) else {
            return false;
        };
        if (node.scroll_y - target).abs() <= 0.01 {
            return false;
        }
        node.scroll_y = target;
        node.stick_to_bottom = false;
        self.emit_scroll_event(id);
        true
    }

    fn scrollbar_at(&self, x: f32, y: f32) -> Option<Scrollbar> {
        self.scrollbars.iter().rev().copied().find(|bar| {
            self.nodes.get(&bar.container).is_some_and(|n| !n.disabled)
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
        let text = node.text.as_deref().unwrap_or("");
        if text.is_empty() {
            return Some(0);
        }
        let inner_w = (rect.w - node.style.padding.horizontal()).max(0.0);
        let layout = layout_text(text, &node.style, Some(inner_w), to_text_align(node.style.text_align));
        Some(layout.hit(x - (rect.x + node.style.padding.left), y - (rect.y + node.style.padding.top)))
    }

    fn input_offset_at(&self, id: NodeId, x: f32, y: f32) -> Option<usize> {
        let node = self.nodes.get(&id)?;
        if node.kind != NodeKind::Input {
            return None;
        }
        let rect = self.node_rect(id)?;
        let text = node.text.as_deref().unwrap_or("");
        if text.is_empty() {
            return Some(0);
        }
        let pad = input_padding(&node.style);
        let inner_w = (rect.w - pad.horizontal()).max(0.0);
        let layout = input_layout(node, inner_w);
        Some(layout.hit(x - (rect.x + pad.left), y - (rect.y + pad.top) + node.scroll_y))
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
        let text = node.text.get_or_insert_with(String::new);
        let caret = node.caret.min(text.len());
        text.insert_str(caret, incoming);
        node.caret = caret + incoming.len();
        node.composing = None;
        self.finish_and_scroll(id)
    }

    pub fn dispatch_ime(&mut self, text: &str, committed: bool) -> InputDispatch {
        if committed {
            return self.dispatch_text(text);
        }
        let Some((_, node)) = self.focused_node_mut() else {
            return InputDispatch::None;
        };
        let next = (!text.is_empty()).then(|| text.to_string());
        if node.composing == next {
            return InputDispatch::None;
        }
        node.composing = next;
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
        if self.nodes.get(&id).is_none_or(|n| n.kind != NodeKind::Input) {
            return InputDispatch::None;
        }
        let input_inner_w = self.node_rect(id).map_or(0.0, |r| {
            let pad = self.nodes.get(&id).map_or(0.0, |n| input_padding(&n.style).horizontal());
            (r.w - pad).max(0.0)
        });
        let Some(node) = self.nodes.get_mut(&id) else {
            return InputDispatch::None;
        };
        if node.composing.is_some() {
            return InputDispatch::None;
        }
        match key {
            KeyAction::Enter => {
                let value = node.text.clone().unwrap_or_default();
                match node.events.get(&EventKind::Submit).copied() {
                    Some(h) => InputDispatch::Callback { node: id, handler: h, value },
                    None if node.multiline => self.dispatch_text("\n"),
                    None => InputDispatch::None,
                }
            }
            KeyAction::InsertNewline => {
                if node.multiline {
                    self.dispatch_text("\n")
                } else {
                    InputDispatch::None
                }
            }
            KeyAction::SelectAll => {
                let len = node.text.as_deref().map_or(0, str::len);
                if len == 0 {
                    return InputDispatch::None;
                }
                node.selection_anchor = Some(0);
                node.caret = len;
                self.dirty = true;
                InputDispatch::RedrawOnly
            }
            KeyAction::Backspace | KeyAction::Delete => {
                if node.selection_range().is_some() {
                    node.record_undo();
                    node.drain_selection();
                    return self.finish_and_scroll(id);
                }
                let text = node.text.get_or_insert_with(String::new);
                let caret = node.caret.min(text.len());
                let range = if key == KeyAction::Backspace {
                    if caret == 0 {
                        return InputDispatch::None;
                    }
                    let prev = prev_char_boundary(text, caret);
                    (prev, caret)
                } else {
                    if caret >= text.len() {
                        return InputDispatch::None;
                    }
                    (caret, next_char_boundary(text, caret))
                };
                node.record_undo();
                let text = node.text.get_or_insert_with(String::new);
                text.drain(range.0..range.1);
                node.caret = range.0;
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
                node.selection_anchor = None;
                let text = node.text.as_deref().unwrap_or("");
                let caret = node.caret.min(text.len());
                let next = if key == KeyAction::Left {
                    if caret == 0 {
                        return InputDispatch::None;
                    }
                    prev_char_boundary(text, caret)
                } else {
                    if caret >= text.len() {
                        return InputDispatch::None;
                    }
                    next_char_boundary(text, caret)
                };
                node.caret = next;
                self.redraw_input(id)
            }
            KeyAction::Up | KeyAction::Down => {
                if !node.multiline {
                    return InputDispatch::None;
                }
                let text = node.text.as_deref().unwrap_or("");
                let layout = input_layout(node, input_inner_w);
                let caret = node.caret.min(text.len());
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
                let text = node.text.as_deref().unwrap_or("");
                let layout = input_layout(node, input_inner_w);
                let caret = node.caret.min(text.len());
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
                if node.disabled || node.style.display == apus_style::Display::None {
                    return None;
                }
                let handler = *node.events.get(&EventKind::PointerDownOutside)?;
                let inside = hit.is_some_and(|h| self.subtree_contains(id, h));
                (!inside).then_some(EventTarget { node: id, handler })
            })
            .collect();
        let active_target = path.as_ref().and_then(|p| p.listeners.first().map(|t| t.node)).or_else(|| {
            bubble(&self.nodes, hit, |id, node| {
                (node.has_active_variant() || node.is_group || node.events.contains_key(&EventKind::Click))
                    .then_some(id)
            })
        });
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
        let start = self.focused.or(self.root);
        let path = collect_event_path(&self.nodes, start, EventKind::KeyDown)?;
        Some((path, key.to_string()))
    }

    pub fn dispatch_wheel(&mut self, x: f32, y: f32, delta_y: f32) -> bool {
        let mut cur = self.hit_test(x, y);
        while let Some(id) = cur {
            let Some(node) = self.nodes.get(&id) else {
                break;
            };
            if node.kind == NodeKind::Input {
                let text = node.text.as_deref().unwrap_or("");
                if !text.is_empty() {
                    if let Some(rect) = self.node_rect(id) {
                        let pad = input_padding(&node.style);
                        let inner_w = (rect.w - pad.horizontal()).max(0.0);
                        let visible_h = (rect.h - pad.vertical()).max(0.0);
                        let layout = input_layout(node, inner_w);
                        let max_scroll = (layout.height - visible_h).max(0.0);
                        if max_scroll > 0.0 {
                            let next = (node.scroll_y + delta_y).clamp(0.0, max_scroll);
                            if self.set_scroll(id, next) {
                                self.dirty = true;
                                return true;
                            }
                            return false;
                        }
                    }
                }
            }
            if node.style.overflow == Overflow::Scroll {
                let max_y = self.max_scroll.get(&id).copied().unwrap_or(0.0);
                if max_y > 0.0 {
                    let next = (node.scroll_y + delta_y).clamp(0.0, max_y);
                    if self.scroll_container_by(id, next, max_y) {
                        self.dirty = true;
                        self.layout_dirty = true;
                        return true;
                    }
                    return false;
                }
            }
            cur = node.parent;
        }
        false
    }
}
