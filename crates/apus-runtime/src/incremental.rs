use std::collections::{BTreeMap, HashMap};

use apus_layout::LayoutBox;

use crate::{ancestor_chain, NodeId, NodeKind, UiTree};

#[derive(Clone, Copy)]
pub(super) struct BoxIndex {
    pub start: usize,
    end: usize,
    slot: usize,
}

impl UiTree {
    pub(super) fn update_flat_index(&mut self) {
        fn visit(b: &LayoutBox, slot: usize, start: usize, index: &mut HashMap<NodeId, BoxIndex>) -> usize {
            let mut end = start + 1;
            for (i, child) in b.children.iter().enumerate() {
                end = visit(child, i, end, index);
            }
            index.insert(NodeId(b.id), BoxIndex { start, end, slot });
            end
        }
        self.flat_index.clear();
        if let Some(layout) = &self.last_layout {
            self.flat_index.reserve(layout.flat.len());
            visit(&layout.root, 0, 0, &mut self.flat_index);
        }
    }

    fn fixed_parent(&self, text: NodeId) -> Option<NodeId> {
        for (id, node) in ancestor_chain(&self.nodes, self.nodes.get(&text)?.parent) {
            if Some(id) == self.root {
                break;
            }
            if node.is_kind(NodeKind::View) && apus_layout::has_fixed_size(&node.style.layout) {
                return Some(id);
            }
        }
        None
    }

    fn patch_text_subtrees(&mut self) -> Option<()> {
        let mut roots = BTreeMap::new();
        for &text in &self.pending_text {
            let id = self.fixed_parent(text)?;
            let index = self.flat_index.get(&id)?;
            roots.insert(index.start, (id, index.end));
        }
        let mut ranges = Vec::new();
        let mut covered = 0;
        for (start, (id, end)) in roots {
            if start < covered {
                continue;
            }
            let mut path = Vec::new();
            for (ancestor, _) in ancestor_chain(&self.nodes, Some(id)) {
                if Some(ancestor) == self.root {
                    break;
                }
                path.push(self.flat_index.get(&ancestor)?.slot);
            }
            path.reverse();
            let subtree = self.to_layout_node(id, false)?;
            if !self.last_layout.as_mut()?.relayout_fixed(&subtree, &path, start..end) {
                return None;
            }
            covered = end;
            ranges.push(start..end);
        }
        let layout = self.last_layout.take()?;
        for range in ranges {
            self.record_resize_events(&layout.flat[range]);
        }
        self.last_layout = Some(layout);
        Some(())
    }

    pub(super) fn try_relayout_text(&mut self, width: f32, height: f32) -> bool {
        if self.partial_viewport != Some((width, height)) || self.patch_text_subtrees().is_none() {
            return false;
        }
        if let Some(focused) = self.focused {
            self.sync_input_scroll(focused);
        }
        true
    }
}
