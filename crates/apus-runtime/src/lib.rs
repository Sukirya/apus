#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fmt;

use apus_gpu::{Color, DrawCmd, Rect as GpuRect, TextAlign as GpuTextAlign};
use apus_layout::{LayoutBox, LayoutKind, LayoutNode, LayoutResult, LayoutTree, Rect};
use apus_render::{build_display_list_from_views, LayoutView, NodeKindView};
use apus_style::{Color as StyleColor, Overflow, Style};

const MAX_NODES: usize = 65_536;
const MAX_BATCH_OPS: usize = 16_384;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HandlerId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    View,
    Text,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EventKind {
    Click,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TreeOp {
    Create {
        id: NodeId,
        kind: NodeKind,
    },
    SetRoot {
        id: NodeId,
    },
    AppendChild {
        parent: NodeId,
        child: NodeId,
    },
    InsertChild {
        parent: NodeId,
        child: NodeId,
        index: usize,
    },
    Remove {
        id: NodeId,
    },
    SetStyle {
        id: NodeId,
        key: String,
        value: String,
    },
    SetText {
        id: NodeId,
        text: String,
    },
    SetEvent {
        id: NodeId,
        event: EventKind,
        handler: Option<HandlerId>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuntimeError {
    DuplicateNode(NodeId),
    UnknownNode(NodeId),
    NotAContainer(NodeId),
    CycleDetected { parent: NodeId, child: NodeId },
    InvalidStyle { id: NodeId, key: String, value: String },
    QuotaExceeded { limit: usize },
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RuntimeError::DuplicateNode(id) => write!(f, "duplicate node id {}", id.0),
            RuntimeError::UnknownNode(id) => write!(f, "unknown node id {}", id.0),
            RuntimeError::NotAContainer(id) => write!(f, "node {} cannot have children", id.0),
            RuntimeError::CycleDetected { parent, child } => {
                write!(f, "inserting {} under {} would create a cycle", child.0, parent.0)
            }
            RuntimeError::InvalidStyle { id, key, value } => {
                write!(f, "invalid style `{key}: {value}` on node {}", id.0)
            }
            RuntimeError::QuotaExceeded { limit } => {
                write!(f, "tree operation exceeded quota limit {limit}")
            }
        }
    }
}

impl std::error::Error for RuntimeError {}

#[derive(Clone, Debug)]
struct UiNode {
    kind: NodeKind,
    parent: Option<NodeId>,
    children: Vec<NodeId>,
    style: Style,
    text: Option<String>,
    scroll_y: f32,
    events: BTreeMap<EventKind, HandlerId>,
}

#[derive(Clone, Copy, Debug)]
struct HitBox {
    id: NodeId,
    rect: Rect,
    clip: Option<Rect>,
}

#[derive(Default)]
pub struct UiTree {
    nodes: BTreeMap<NodeId, UiNode>,
    root: Option<NodeId>,
    dirty: bool,
    last_layout: Option<LayoutResult>,
    hit_boxes: Vec<HitBox>,
    max_scroll: BTreeMap<NodeId, f32>,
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

    pub fn node_text(&self, id: NodeId) -> Option<&str> {
        self.nodes.get(&id).and_then(|n| n.text.as_deref())
    }

    pub fn scroll_y(&self, id: NodeId) -> f32 {
        self.nodes.get(&id).map_or(0.0, |n| n.scroll_y)
    }

    pub fn apply_batch(&mut self, ops: &[TreeOp]) -> Result<bool, RuntimeError> {
        if ops.len() > MAX_BATCH_OPS {
            return Err(RuntimeError::QuotaExceeded {
                limit: MAX_BATCH_OPS,
            });
        }
        if ops.is_empty() {
            return Ok(false);
        }
        let all_leaf_updates = ops
            .iter()
            .all(|op| matches!(op, TreeOp::SetText { .. } | TreeOp::SetEvent { .. }));
        if all_leaf_updates {
            for op in ops {
                let id = match op {
                    TreeOp::SetText { id, .. } | TreeOp::SetEvent { id, .. } => *id,
                    _ => unreachable!(),
                };
                if !self.nodes.contains_key(&id) {
                    return Err(RuntimeError::UnknownNode(id));
                }
            }
            let mut changed = false;
            for op in ops {
                match op {
                    TreeOp::SetText { id, text } => {
                        let node = self.nodes.get_mut(id).expect("validated node");
                        if node.text.as_deref() != Some(text.as_str()) {
                            node.text = Some(text.clone());
                            changed = true;
                        }
                    }
                    TreeOp::SetEvent { id, event, handler } => {
                        let node = self.nodes.get_mut(id).expect("validated node");
                        match handler {
                            Some(h) => {
                                node.events.insert(*event, *h);
                            }
                            None => {
                                node.events.remove(event);
                            }
                        }
                    }
                    _ => unreachable!(),
                }
            }
            if changed {
                self.dirty = true;
            }
            return Ok(changed);
        }

        let mut next_nodes = self.nodes.clone();
        let mut next_root = self.root;
        let mut changed = false;

        for op in ops {
            match op {
                TreeOp::Create { id, kind } => {
                    if next_nodes.len() >= MAX_NODES {
                        return Err(RuntimeError::QuotaExceeded { limit: MAX_NODES });
                    }
                    if next_nodes.contains_key(id) {
                        return Err(RuntimeError::DuplicateNode(*id));
                    }
                    next_nodes.insert(
                        *id,
                        UiNode {
                            kind: *kind,
                            parent: None,
                            children: Vec::new(),
                            style: Style::default(),
                            text: None,
                            scroll_y: 0.0,
                            events: BTreeMap::new(),
                        },
                    );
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
                    let index = next_nodes
                        .get(parent)
                        .ok_or(RuntimeError::UnknownNode(*parent))?
                        .children
                        .len();
                    attach_child(&mut next_nodes, *parent, *child, index)?;
                    changed = true;
                }
                TreeOp::InsertChild {
                    parent,
                    child,
                    index,
                } => {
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
                    let node = next_nodes
                        .get_mut(id)
                        .ok_or(RuntimeError::UnknownNode(*id))?;
                    node.style
                        .set(key, value)
                        .map_err(|_| RuntimeError::InvalidStyle {
                            id: *id,
                            key: key.clone(),
                            value: value.clone(),
                        })?;
                    changed = true;
                }
                TreeOp::SetText { id, text } => {
                    let node = next_nodes
                        .get_mut(id)
                        .ok_or(RuntimeError::UnknownNode(*id))?;
                    if node.text.as_deref() != Some(text.as_str()) {
                        node.text = Some(text.clone());
                        changed = true;
                    }
                }
                TreeOp::SetEvent { id, event, handler } => {
                    let node = next_nodes
                        .get_mut(id)
                        .ok_or(RuntimeError::UnknownNode(*id))?;
                    match handler {
                        Some(h) => {
                            node.events.insert(*event, *h);
                        }
                        None => {
                            node.events.remove(event);
                        }
                    }
                }
            }
        }

        self.nodes = next_nodes;
        self.root = next_root;
        if changed {
            self.dirty = true;
        }
        Ok(changed)
    }

    pub fn layout(&mut self, width: f32, height: f32) -> Option<&LayoutResult> {
        let root_id = self.root?;
        let root_node = self.to_layout_node(root_id)?;
        let result = apus_layout::layout(&LayoutTree { root: root_node }, width, height);
        self.hit_boxes.clear();
        self.max_scroll.clear();
        collect_hit_boxes(&result.root, &mut self.hit_boxes, &mut self.max_scroll);
        for (&id, &max_y) in &self.max_scroll {
            if let Some(node) = self.nodes.get_mut(&id) {
                node.scroll_y = node.scroll_y.clamp(0.0, max_y);
            }
        }
        self.last_layout = Some(result);
        self.dirty = false;
        self.last_layout.as_ref()
    }

    pub fn build_display_list(&self, clear: Color) -> Vec<DrawCmd> {
        let Some(ref layout) = self.last_layout else {
            return vec![DrawCmd::Clear(clear)];
        };
        let views: Vec<LayoutView> = layout
            .flat
            .iter()
            .map(|n| LayoutView {
                kind: match n.kind {
                    LayoutKind::View => NodeKindView::View,
                    LayoutKind::Text => NodeKindView::Text,
                },
                x: n.rect.x,
                y: n.rect.y,
                w: n.rect.w,
                h: n.rect.h,
                background: n.style.background.map(StyleColor::to_array),
                border_radius: n.style.border_radius,
                color: n.style.color.map(StyleColor::to_array),
                font_size: n.style.font_size,
                text_align: match n.style.text_align {
                    apus_style::TextAlign::Start => GpuTextAlign::Start,
                    apus_style::TextAlign::Center => GpuTextAlign::Center,
                    apus_style::TextAlign::End => GpuTextAlign::End,
                },
                padding: [
                    n.style.padding.top,
                    n.style.padding.right,
                    n.style.padding.bottom,
                    n.style.padding.left,
                ],
                clip: n.clip.map(|c| GpuRect {
                    x: c.x,
                    y: c.y,
                    w: c.w,
                    h: c.h,
                }),
                text: n.text.clone(),
            })
            .collect();
        build_display_list_from_views(&views, clear)
    }

    pub fn hit_test(&self, x: f32, y: f32) -> Option<NodeId> {
        for hb in self.hit_boxes.iter().rev() {
            if let Some(c) = hb.clip {
                if x < c.x || x > c.right() || y < c.y || y > c.bottom() {
                    continue;
                }
            }
            if x >= hb.rect.x
                && x <= hb.rect.x + hb.rect.w
                && y >= hb.rect.y
                && y <= hb.rect.y + hb.rect.h
            {
                return Some(hb.id);
            }
        }
        None
    }

    pub fn dispatch_click(&self, x: f32, y: f32) -> Option<(NodeId, HandlerId)> {
        let mut cur = self.hit_test(x, y);
        while let Some(id) = cur {
            let node = self.nodes.get(&id)?;
            if let Some(&handler) = node.events.get(&EventKind::Click) {
                return Some((id, handler));
            }
            cur = node.parent;
        }
        None
    }

    pub fn dispatch_wheel(&mut self, x: f32, y: f32, delta_y: f32) -> bool {
        let mut cur = self.hit_test(x, y);
        while let Some(id) = cur {
            let Some(node) = self.nodes.get(&id) else {
                break;
            };
            if node.style.overflow == Overflow::Scroll {
                let max_y = self.max_scroll.get(&id).copied().unwrap_or(0.0);
                if max_y > 0.0 {
                    let prev = node.scroll_y;
                    let next = (prev + delta_y).clamp(0.0, max_y);
                    if (next - prev).abs() > 0.01 {
                        if let Some(n) = self.nodes.get_mut(&id) {
                            n.scroll_y = next;
                        }
                        self.dirty = true;
                        return true;
                    }
                    return false;
                }
            }
            cur = node.parent;
        }
        false
    }

    pub fn node_rect(&self, id: NodeId) -> Option<Rect> {
        self.hit_boxes
            .iter()
            .find(|hb| hb.id == id)
            .map(|hb| hb.rect)
    }

    fn to_layout_node(&self, id: NodeId) -> Option<LayoutNode> {
        let node = self.nodes.get(&id)?;
        let (kind, children) = match node.kind {
            NodeKind::Text => (LayoutKind::Text, Vec::new()),
            NodeKind::View => (
                LayoutKind::View,
                node.children
                    .iter()
                    .filter_map(|&cid| self.to_layout_node(cid))
                    .collect(),
            ),
        };
        Some(LayoutNode {
            id: id.0.to_string(),
            kind,
            style: node.style.clone(),
            text: node.text.clone(),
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
    let parent_kind = nodes
        .get(&parent)
        .ok_or(RuntimeError::UnknownNode(parent))?
        .kind;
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

fn remove_subtree(
    nodes: &mut BTreeMap<NodeId, UiNode>,
    root: &mut Option<NodeId>,
    id: NodeId,
) {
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

fn collect_hit_boxes(b: &LayoutBox, out: &mut Vec<HitBox>, max_scroll: &mut BTreeMap<NodeId, f32>) {
    if let Ok(raw) = b.id.parse::<u32>() {
        let id = NodeId(raw);
        out.push(HitBox {
            id,
            rect: b.rect,
            clip: b.clip,
        });
        if b.style.overflow == Overflow::Scroll {
            max_scroll.insert(id, (b.content_height - b.rect.h).max(0.0));
        }
    }
    for child in &b.children {
        collect_hit_boxes(child, out, max_scroll);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_tree_hit_tests_and_bubbles_click_to_ancestor_button() {
        let mut tree = UiTree::new();
        tree.apply_batch(&[
            TreeOp::Create {
                id: NodeId(1),
                kind: NodeKind::View,
            },
            TreeOp::SetStyle {
                id: NodeId(1),
                key: "padding".into(),
                value: "20px".into(),
            },
            TreeOp::Create {
                id: NodeId(2),
                kind: NodeKind::View,
            },
            TreeOp::SetStyle {
                id: NodeId(2),
                key: "width".into(),
                value: "120px".into(),
            },
            TreeOp::SetStyle {
                id: NodeId(2),
                key: "height".into(),
                value: "40px".into(),
            },
            TreeOp::SetEvent {
                id: NodeId(2),
                event: EventKind::Click,
                handler: Some(HandlerId(7)),
            },
            TreeOp::Create {
                id: NodeId(3),
                kind: NodeKind::Text,
            },
            TreeOp::SetText {
                id: NodeId(3),
                text: "+1".into(),
            },
            TreeOp::AppendChild {
                parent: NodeId(2),
                child: NodeId(3),
            },
            TreeOp::AppendChild {
                parent: NodeId(1),
                child: NodeId(2),
            },
            TreeOp::SetRoot { id: NodeId(1) },
        ])
        .unwrap();

        assert!(tree.is_dirty());
        tree.layout(400.0, 300.0).unwrap();
        assert!(!tree.is_dirty());

        assert_eq!(tree.dispatch_click(25.0, 25.0), Some((NodeId(2), HandlerId(7))));
        assert_eq!(tree.dispatch_click(200.0, 200.0), None);
    }

    #[test]
    fn invalid_batch_rolls_back_atomically() {
        let mut tree = UiTree::new();
        tree.apply_batch(&[
            TreeOp::Create {
                id: NodeId(1),
                kind: NodeKind::View,
            },
            TreeOp::SetRoot { id: NodeId(1) },
        ])
        .unwrap();

        let err = tree
            .apply_batch(&[
                TreeOp::Create {
                    id: NodeId(2),
                    kind: NodeKind::View,
                },
                TreeOp::AppendChild {
                    parent: NodeId(99),
                    child: NodeId(2),
                },
            ])
            .unwrap_err();
        assert_eq!(err, RuntimeError::UnknownNode(NodeId(99)));
        assert_eq!(tree.node_count(), 1);
    }

    #[test]
    fn removes_subtree_recursively() {
        let mut tree = UiTree::new();
        tree.apply_batch(&[
            TreeOp::Create {
                id: NodeId(1),
                kind: NodeKind::View,
            },
            TreeOp::Create {
                id: NodeId(2),
                kind: NodeKind::View,
            },
            TreeOp::Create {
                id: NodeId(3),
                kind: NodeKind::Text,
            },
            TreeOp::AppendChild {
                parent: NodeId(2),
                child: NodeId(3),
            },
            TreeOp::AppendChild {
                parent: NodeId(1),
                child: NodeId(2),
            },
            TreeOp::SetRoot { id: NodeId(1) },
        ])
        .unwrap();
        assert_eq!(tree.node_count(), 3);

        tree.apply_batch(&[TreeOp::Remove { id: NodeId(2) }]).unwrap();
        assert_eq!(tree.node_count(), 1);
    }

    #[test]
    fn wheel_scrolls_and_clamps_within_scrollable_container() {
        let mut tree = UiTree::new();
        tree.apply_batch(&[
            TreeOp::Create {
                id: NodeId(1),
                kind: NodeKind::View,
            },
            TreeOp::SetStyle {
                id: NodeId(1),
                key: "overflow".into(),
                value: "scroll".into(),
            },
            TreeOp::SetStyle {
                id: NodeId(1),
                key: "height".into(),
                value: "100px".into(),
            },
            TreeOp::Create {
                id: NodeId(2),
                kind: NodeKind::View,
            },
            TreeOp::SetStyle {
                id: NodeId(2),
                key: "height".into(),
                value: "250px".into(),
            },
            TreeOp::AppendChild {
                parent: NodeId(1),
                child: NodeId(2),
            },
            TreeOp::SetRoot { id: NodeId(1) },
        ])
        .unwrap();

        tree.layout(200.0, 100.0).unwrap();
        assert!(tree.dispatch_wheel(50.0, 50.0, 60.0));
        assert_eq!(tree.scroll_y(NodeId(1)), 60.0);

        assert!(tree.dispatch_wheel(50.0, 50.0, 500.0));
        assert_eq!(tree.scroll_y(NodeId(1)), 150.0);

        assert!(!tree.dispatch_wheel(50.0, 50.0, 30.0));
    }
}
