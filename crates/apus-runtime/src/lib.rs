#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use apus_anim::{AnimProp, Animator, Easing as AnimEasing};
use apus_gpu::{
    Color, DrawCmd, FontFamily as GpuFontFamily, FontWeight as GpuFontWeight,
    ObjectFit as GpuObjectFit, Rect as GpuRect, TextAlign as GpuTextAlign, TextRun,
};
use apus_layout::{LayoutBox, LayoutKind, LayoutNode, LayoutResult, LayoutTree, Rect};
use apus_style::{
    Borders, Color as StyleColor, Cursor, FontFamily as StyleFontFamily,
    FontWeight as StyleFontWeight, ObjectFit as StyleObjectFit, Overflow, Style, TextAlign,
    TransitionEasing, UserSelect,
};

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
    Input,
    Image,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EventKind {
    Click,
    Input,
    Submit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorStyle {
    Default,
    Pointer,
    Text,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyAction {
    Backspace,
    Delete,
    Enter,
    InsertNewline,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    Escape,
    SelectAll,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputDispatch {
    None,
    RedrawOnly,
    Callback {
        node: NodeId,
        handler: HandlerId,
        value: String,
    },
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
    SetPlaceholder {
        id: NodeId,
        text: String,
    },
    SetSrc {
        id: NodeId,
        src: String,
    },
    SetMultiline {
        id: NodeId,
        multiline: bool,
    },
    SetAutoScroll {
        id: NodeId,
        enabled: bool,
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
    placeholder: Option<String>,
    src: Option<Arc<str>>,
    multiline: bool,
    auto_scroll: bool,
    stick_to_bottom: bool,
    caret: usize,
    selection_anchor: Option<usize>,
    composing: Option<String>,
    scroll_y: f32,
    events: BTreeMap<EventKind, HandlerId>,
}

impl UiNode {
    fn set_text(&mut self, text: &str) -> bool {
        if self.text.as_deref() == Some(text) {
            return false;
        }
        self.caret = self.caret.min(text.len());
        while !text.is_char_boundary(self.caret) {
            self.caret = self.caret.saturating_sub(1);
        }
        self.selection_anchor = None;
        self.text = Some(text.to_string());
        true
    }

    fn set_placeholder(&mut self, text: &str) -> bool {
        if self.placeholder.as_deref() == Some(text) {
            return false;
        }
        self.placeholder = Some(text.to_string());
        true
    }

    fn set_src(&mut self, src: &str) -> bool {
        if self.src.as_deref() == Some(src) {
            return false;
        }
        self.src = Some(Arc::from(src));
        true
    }

    fn set_multiline(&mut self, multiline: bool) -> bool {
        if self.multiline == multiline {
            return false;
        }
        self.multiline = multiline;
        true
    }

    fn set_auto_scroll(&mut self, enabled: bool) -> bool {
        if self.auto_scroll == enabled {
            return false;
        }
        self.auto_scroll = enabled;
        self.stick_to_bottom = enabled;
        true
    }

    fn set_event(&mut self, event: EventKind, handler: Option<HandlerId>) {
        match handler {
            Some(h) => {
                self.events.insert(event, h);
            }
            None => {
                self.events.remove(&event);
            }
        }
    }

    fn selection_range(&self) -> Option<(usize, usize)> {
        let len = self.text.as_deref().map_or(0, str::len);
        let a = self.selection_anchor?.min(len);
        let c = self.caret.min(len);
        let (lo, hi) = if a <= c { (a, c) } else { (c, a) };
        (lo < hi).then_some((lo, hi))
    }

    fn drain_selection(&mut self) -> Option<String> {
        let range = self.selection_range();
        self.selection_anchor = None;
        let (lo, hi) = range?;
        self.caret = lo;
        self.text.as_mut().map(|t| t.drain(lo..hi).collect())
    }
}

fn prev_char_boundary(text: &str, caret: usize) -> usize {
    text[..caret]
        .char_indices()
        .next_back()
        .map_or(0, |(idx, _)| idx)
}

fn next_char_boundary(text: &str, caret: usize) -> usize {
    text[caret..]
        .chars()
        .next()
        .map_or(caret, |ch| caret + ch.len_utf8())
}

#[derive(Clone, Copy, Debug)]
struct HitBox {
    id: NodeId,
    rect: Rect,
    clip: Option<Rect>,
}

#[derive(Clone, Copy, Debug)]
struct Scrollbar {
    container: NodeId,
    rect: Rect,
    clip: Option<Rect>,
    thumb: Rect,
    track_top: f32,
    track_h: f32,
    thumb_h: f32,
    max_scroll: f32,
}

impl Scrollbar {
    fn travel(&self) -> f32 {
        (self.track_h - self.thumb_h).max(0.0)
    }

    fn scroll_for_thumb_top(&self, thumb_top: f32) -> f32 {
        let travel = self.travel();
        if travel <= 0.0 {
            return 0.0;
        }
        let frac = ((thumb_top - self.track_top) / travel).clamp(0.0, 1.0);
        frac * self.max_scroll
    }
}

#[derive(Clone, Copy, Debug)]
enum Drag {
    Scrollbar { bar: Scrollbar, grab: f32 },
    TextSelect { node: NodeId },
    InputSelect { node: NodeId },
}

#[derive(Default)]
pub struct UiTree {
    nodes: BTreeMap<NodeId, UiNode>,
    root: Option<NodeId>,
    focused: Option<NodeId>,
    hovered: Option<NodeId>,
    active: Option<NodeId>,
    selected_text_node: Option<NodeId>,
    drag: Option<Drag>,
    scrollbars: Vec<Scrollbar>,
    dirty: bool,
    layout_dirty: bool,
    last_viewport: Option<(u32, u32)>,
    last_layout: Option<LayoutResult>,
    hit_boxes: Vec<HitBox>,
    max_scroll: BTreeMap<NodeId, f32>,
    animator: Animator,
}

fn to_anim_easing(e: TransitionEasing) -> AnimEasing {
    match e {
        TransitionEasing::Linear => AnimEasing::Linear,
        TransitionEasing::EaseIn => AnimEasing::EaseIn,
        TransitionEasing::EaseOut => AnimEasing::EaseOut,
        TransitionEasing::EaseInOut => AnimEasing::EaseInOut,
    }
}

fn style_affects_layout(a: &Style, b: &Style) -> bool {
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
}

fn scale_alpha(c: Color, opacity: f32) -> Color {
    let a = (c[3] as f32 * opacity.clamp(0.0, 1.0) + 0.5).clamp(0.0, 255.0) as u8;
    [c[0], c[1], c[2], a]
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

    fn trigger_style_transitions(&mut self, id: NodeId, old: &Style, new: &Style) {
        let Some(tr) = new.transition.filter(|t| t.duration_ms > 0) else {
            return;
        };
        let dur = tr.duration_ms as f32;
        let easing = to_anim_easing(tr.easing);
        if (old.opacity - new.opacity).abs() > 1e-4 {
            let from = self.animator.scalar(id.0, AnimProp::Opacity).unwrap_or(old.opacity);
            self.animator
                .animate_scalar(id.0, AnimProp::Opacity, from, new.opacity, dur, easing);
        }
        if old.background != new.background {
            if let (Some(o), Some(n)) = (old.background, new.background) {
                let from = self
                    .animator
                    .color(id.0, AnimProp::Background)
                    .unwrap_or(o.to_array());
                self.animator
                    .animate_color(id.0, AnimProp::Background, from, n.to_array(), dur, easing);
            }
        }
        if old.color != new.color {
            if let (Some(o), Some(n)) = (old.color, new.color) {
                let from = self
                    .animator
                    .color(id.0, AnimProp::Color)
                    .unwrap_or(o.to_array());
                self.animator
                    .animate_color(id.0, AnimProp::Color, from, n.to_array(), dur, easing);
            }
        }
    }

    pub fn node_text(&self, id: NodeId) -> Option<&str> {
        self.nodes.get(&id).and_then(|n| n.text.as_deref())
    }

    pub fn scroll_y(&self, id: NodeId) -> f32 {
        self.nodes.get(&id).map_or(0.0, |n| n.scroll_y)
    }

    pub fn focused(&self) -> Option<NodeId> {
        self.focused
    }

    pub fn set_focus(&mut self, id: Option<NodeId>) -> bool {
        let next = id.filter(|nid| {
            self.nodes
                .get(nid)
                .is_some_and(|n| n.kind == NodeKind::Input)
        });
        if self.focused == next {
            return false;
        }
        if let Some(prev) = self.focused {
            if let Some(node) = self.nodes.get_mut(&prev) {
                node.composing = None;
                node.selection_anchor = None;
            }
        }
        if let Some(nid) = next {
            if let Some(node) = self.nodes.get_mut(&nid) {
                node.caret = node.text.as_deref().map_or(0, str::len);
                node.selection_anchor = None;
            }
        }
        self.focused = next;
        self.dirty = true;
        true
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
        let all_leaf_updates = ops.iter().all(|op| {
            matches!(
                op,
                TreeOp::SetStyle { .. }
                    | TreeOp::SetText { .. }
                    | TreeOp::SetPlaceholder { .. }
                    | TreeOp::SetSrc { .. }
                    | TreeOp::SetMultiline { .. }
                    | TreeOp::SetAutoScroll { .. }
                    | TreeOp::SetEvent { .. }
            )
        });
        if all_leaf_updates {
            let mut staged_styles: BTreeMap<NodeId, Style> = BTreeMap::new();
            for op in ops {
                match op {
                    TreeOp::SetStyle { id, key, value } => {
                        let style = match staged_styles.entry(*id) {
                            std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                            std::collections::btree_map::Entry::Vacant(e) => {
                                let node = self
                                    .nodes
                                    .get(id)
                                    .ok_or(RuntimeError::UnknownNode(*id))?;
                                e.insert(node.style.clone())
                            }
                        };
                        style
                            .set(key, value)
                            .map_err(|_| RuntimeError::InvalidStyle {
                                id: *id,
                                key: key.clone(),
                                value: value.clone(),
                            })?;
                    }
                    TreeOp::SetText { id, .. }
                    | TreeOp::SetPlaceholder { id, .. }
                    | TreeOp::SetSrc { id, .. }
                    | TreeOp::SetMultiline { id, .. }
                    | TreeOp::SetAutoScroll { id, .. }
                    | TreeOp::SetEvent { id, .. } => {
                        if !self.nodes.contains_key(id) {
                            return Err(RuntimeError::UnknownNode(*id));
                        }
                    }
                    _ => unreachable!(),
                }
            }
            let mut changed = !staged_styles.is_empty();
            let mut layout_changed = false;
            for (id, style) in staged_styles {
                let old = self.nodes.get(&id).expect("validated node").style.clone();
                if style_affects_layout(&old, &style) {
                    layout_changed = true;
                }
                self.trigger_style_transitions(id, &old, &style);
                let node = self.nodes.get_mut(&id).expect("validated node");
                node.style = style;
                if node.style.scroll_stick == apus_style::ScrollStick::Bottom && !node.auto_scroll {
                    node.auto_scroll = true;
                    node.stick_to_bottom = true;
                }
            }
            for op in ops {
                match op {
                    TreeOp::SetStyle { .. } => {}
                    TreeOp::SetText { id, text } => {
                        let node = self.nodes.get_mut(id).expect("validated node");
                        let text_changed = node.set_text(text);
                        changed |= text_changed;
                        if text_changed && (node.kind == NodeKind::Text || node.multiline) {
                            layout_changed = true;
                        }
                    }
                    TreeOp::SetPlaceholder { id, text } => {
                        let node = self.nodes.get_mut(id).expect("validated node");
                        changed |= node.set_placeholder(text);
                    }
                    TreeOp::SetSrc { id, src } => {
                        let node = self.nodes.get_mut(id).expect("validated node");
                        changed |= node.set_src(src);
                    }
                    TreeOp::SetMultiline { id, multiline } => {
                        let node = self.nodes.get_mut(id).expect("validated node");
                        let mc = node.set_multiline(*multiline);
                        changed |= mc;
                        layout_changed |= mc;
                    }
                    TreeOp::SetAutoScroll { id, enabled } => {
                        let node = self.nodes.get_mut(id).expect("validated node");
                        let ac = node.set_auto_scroll(*enabled);
                        changed |= ac;
                        layout_changed |= ac;
                    }
                    TreeOp::SetEvent { id, event, handler } => {
                        let node = self.nodes.get_mut(id).expect("validated node");
                        node.set_event(*event, *handler);
                    }
                    _ => unreachable!(),
                }
            }
            if changed {
                self.dirty = true;
            }
            if layout_changed {
                self.layout_dirty = true;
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
                            placeholder: None,
                            src: None,
                            multiline: false,
                            auto_scroll: false,
                            stick_to_bottom: false,
                            caret: 0,
                            selection_anchor: None,
                            composing: None,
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
                    if node.style.scroll_stick == apus_style::ScrollStick::Bottom && !node.auto_scroll {
                        node.auto_scroll = true;
                        node.stick_to_bottom = true;
                    }
                    changed = true;
                }
                TreeOp::SetText { id, text } => {
                    let node = next_nodes
                        .get_mut(id)
                        .ok_or(RuntimeError::UnknownNode(*id))?;
                    changed |= node.set_text(text);
                }
                TreeOp::SetPlaceholder { id, text } => {
                    let node = next_nodes
                        .get_mut(id)
                        .ok_or(RuntimeError::UnknownNode(*id))?;
                    changed |= node.set_placeholder(text);
                }
                TreeOp::SetSrc { id, src } => {
                    let node = next_nodes
                        .get_mut(id)
                        .ok_or(RuntimeError::UnknownNode(*id))?;
                    changed |= node.set_src(src);
                }
                TreeOp::SetMultiline { id, multiline } => {
                    let node = next_nodes
                        .get_mut(id)
                        .ok_or(RuntimeError::UnknownNode(*id))?;
                    changed |= node.set_multiline(*multiline);
                }
                TreeOp::SetAutoScroll { id, enabled } => {
                    let node = next_nodes
                        .get_mut(id)
                        .ok_or(RuntimeError::UnknownNode(*id))?;
                    changed |= node.set_auto_scroll(*enabled);
                }
                TreeOp::SetEvent { id, event, handler } => {
                    let node = next_nodes
                        .get_mut(id)
                        .ok_or(RuntimeError::UnknownNode(*id))?;
                    node.set_event(*event, *handler);
                }
            }
        }

        self.nodes = next_nodes;
        self.root = next_root;
        if let Some(f) = self.focused {
            if !self.nodes.contains_key(&f) {
                self.focused = None;
            }
        }
        if changed {
            self.dirty = true;
            self.layout_dirty = true;
        }
        Ok(changed)
    }

    pub fn layout(&mut self, width: f32, height: f32) -> Option<&LayoutResult> {
        let root_id = self.root?;
        let vp_key = ((width * 4.0).round() as u32, (height * 4.0).round() as u32);
        if !self.layout_dirty && self.last_viewport == Some(vp_key) && self.last_layout.is_some() {
            self.dirty = false;
            return self.last_layout.as_ref();
        }
        let mut result = apus_layout::layout(&LayoutTree { root: self.to_layout_node(root_id)? }, width, height);
        self.hit_boxes.clear();
        self.max_scroll.clear();
        collect_hit_boxes(&result.root, &mut self.hit_boxes, &mut self.max_scroll);
        let mut scroll_adjusted = false;
        for (&id, &max_y) in &self.max_scroll {
            if let Some(node) = self.nodes.get_mut(&id) {
                let target = if node.auto_scroll && node.stick_to_bottom {
                    max_y
                } else {
                    node.scroll_y.clamp(0.0, max_y)
                };
                if (target - node.scroll_y).abs() > 0.01 {
                    node.scroll_y = target;
                    scroll_adjusted = true;
                }
            }
        }
        if scroll_adjusted {
            result = apus_layout::layout(&LayoutTree { root: self.to_layout_node(root_id)? }, width, height);
            self.hit_boxes.clear();
            self.max_scroll.clear();
            collect_hit_boxes(&result.root, &mut self.hit_boxes, &mut self.max_scroll);
        }
        self.rebuild_scrollbars(&result);
        if let Some(focused) = self.focused {
            self.sync_input_scroll(focused);
        }
        self.last_layout = Some(result);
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
            let scroll_y = self
                .nodes
                .get(&NodeId(n.id))
                .map_or(0.0, |u| u.scroll_y)
                .clamp(0.0, max_scroll);
            let pad_y = 6.0f32;
            let track_h = (n.rect.h - pad_y * 2.0).max(8.0);
            let thumb_h = (track_h * (n.rect.h / n.content_height)).clamp(20.0, track_h);
            let frac = (scroll_y / max_scroll).clamp(0.0, 1.0);
            let thumb_y = n.rect.y + pad_y + (track_h - thumb_h) * frac;
            self.scrollbars.push(Scrollbar {
                container: NodeId(n.id),
                rect: n.rect,
                clip: n.clip,
                thumb: Rect {
                    x: n.rect.right() - 8.0,
                    y: thumb_y,
                    w: 4.5,
                    h: thumb_h,
                },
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
            let font_size = node.style.font_size.unwrap_or(14.0);
            let pad = input_padding(&node.style);
            let inner_w = (rect.w - pad.horizontal()).max(0.0);
            let visible_h = (rect.h - pad.vertical()).max(0.0);
            let layout = apus_text::text_layout_styled(
                value,
                font_size,
                Some(inner_w),
                apus_text::TextAlign::Start,
                text_font_style(&node.style),
            );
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

    pub fn build_display_list(&self, clear: Color) -> Vec<DrawCmd> {
        let Some(ref layout) = self.last_layout else {
            return vec![DrawCmd::Clear(clear)];
        };
        let mut cmds = vec![DrawCmd::Clear(clear)];
        let mut active_clip: Option<GpuRect> = None;

        for n in &layout.flat {
            let clip = n.clip.map(|c| GpuRect {
                x: c.x,
                y: c.y,
                w: c.w,
                h: c.h,
            });
            if clip != active_clip {
                if active_clip.is_some() {
                    cmds.push(DrawCmd::PopClip);
                }
                if let Some(c) = clip {
                    cmds.push(DrawCmd::PushClip(c));
                }
                active_clip = clip;
            }

            let node_id = Some(NodeId(n.id));
            let ui_node = node_id.and_then(|id| self.nodes.get(&id));
            let eff_style = ui_node.map(|u| &u.style).unwrap_or(&n.style);
            let opacity = node_id
                .and_then(|id| self.animator.scalar(id.0, AnimProp::Opacity))
                .unwrap_or(eff_style.opacity);
            if opacity <= 0.0 {
                continue;
            }
            let rect = GpuRect {
                x: n.rect.x,
                y: n.rect.y,
                w: n.rect.w,
                h: n.rect.h,
            };

            if let Some(sh) = eff_style.box_shadow {
                cmds.push(DrawCmd::BoxShadow {
                    rect,
                    offset_x: sh.offset_x,
                    offset_y: sh.offset_y,
                    blur: sh.blur,
                    color: scale_alpha(sh.color.to_array(), opacity),
                    radius: eff_style.border_radius,
                });
            }

            if let Some(u) = ui_node.filter(|u| u.kind == NodeKind::Input) {
                let focused = node_id.is_some() && self.focused == node_id;
                emit_input_cmds(&mut cmds, eff_style, u, rect, opacity, focused);
                continue;
            }
            if let Some(u) = ui_node.filter(|u| u.kind == NodeKind::Image) {
                emit_image_cmds(&mut cmds, eff_style, u, rect, opacity);
                continue;
            }

            let is_hovered = node_id.is_some() && self.hovered == node_id;
            let is_active = node_id.is_some() && self.active == node_id;
            let anim_bg = node_id.and_then(|id| self.animator.color(id.0, AnimProp::Background));
            let anim_color = node_id.and_then(|id| self.animator.color(id.0, AnimProp::Color));

            match n.kind {
                LayoutKind::View => {
                    emit_view_cmds(&mut cmds, eff_style, rect, opacity, is_hovered, is_active, anim_bg);
                }
                LayoutKind::Text => {
                    let selection = ui_node.and_then(UiNode::selection_range);
                    emit_text_cmds(
                        &mut cmds,
                        n,
                        eff_style,
                        opacity,
                        selection,
                        anim_color,
                    );
                }
            }
        }

        if active_clip.is_some() {
            cmds.push(DrawCmd::PopClip);
            active_clip = None;
        }
        for bar in &self.scrollbars {
            let opacity = self.nodes.get(&bar.container).map_or(1.0, |u| {
                self.animator
                    .scalar(bar.container.0, AnimProp::Opacity)
                    .unwrap_or(u.style.opacity)
            });
            let parent_clip = bar.clip.map(|c| GpuRect {
                x: c.x,
                y: c.y,
                w: c.w,
                h: c.h,
            });
            if parent_clip != active_clip {
                if active_clip.is_some() {
                    cmds.push(DrawCmd::PopClip);
                }
                if let Some(c) = parent_clip {
                    cmds.push(DrawCmd::PushClip(c));
                }
                active_clip = parent_clip;
            }
            let dragging = matches!(
                self.drag,
                Some(Drag::Scrollbar { bar: active, .. }) if active.container == bar.container
            );
            let color = if dragging {
                [148, 163, 184, 220]
            } else {
                [148, 163, 184, 128]
            };
            cmds.push(DrawCmd::FillRect {
                rect: GpuRect {
                    x: bar.thumb.x,
                    y: bar.thumb.y,
                    w: bar.thumb.w,
                    h: bar.thumb.h,
                },
                color: scale_alpha(color, opacity),
                radius: 2.25,
            });
        }
        if active_clip.is_some() {
            cmds.push(DrawCmd::PopClip);
        }
        cmds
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

    pub fn dispatch_pointer_move(&mut self, x: f32, y: f32) -> (bool, CursorStyle) {
        match self.drag {
            Some(Drag::Scrollbar { bar, grab }) => {
                let target = bar.scroll_for_thumb_top(y - grab);
                if let Some(node) = self.nodes.get_mut(&bar.container) {
                    if (node.scroll_y - target).abs() > 0.01 {
                        node.scroll_y = target;
                        node.stick_to_bottom = false;
                        self.dirty = true;
                        self.layout_dirty = true;
                        return (true, CursorStyle::Default);
                    }
                }
                return (false, CursorStyle::Default);
            }
            Some(Drag::TextSelect { node }) => {
                if let Some(offset) = self.text_offset_at(node, x, y) {
                    if let Some(n) = self.nodes.get_mut(&node) {
                        if n.caret != offset {
                            n.caret = offset;
                            self.dirty = true;
                        }
                    }
                }
                return (true, CursorStyle::Text);
            }
            Some(Drag::InputSelect { node }) => {
                if let Some(offset) = self.input_offset_at(node, x, y) {
                    if let Some(n) = self.nodes.get_mut(&node) {
                        if n.caret != offset {
                            n.caret = offset;
                            self.dirty = true;
                        }
                    }
                    self.sync_input_scroll(node);
                }
                return (true, CursorStyle::Text);
            }
            None => {}
        }
        if self.scrollbar_at(x, y).is_some() {
            let changed = self.hovered.take().is_some();
            if changed {
                self.dirty = true;
            }
            return (changed, CursorStyle::Default);
        }
        let hit = self.hit_test(x, y);
        let mut cursor = CursorStyle::Default;
        let mut hover_target = None;
        let mut cur = hit;
        while let Some(id) = cur {
            let Some(node) = self.nodes.get(&id) else {
                break;
            };
            if hover_target.is_none()
                && (node.style.hover_background.is_some()
                    || node.events.contains_key(&EventKind::Click))
            {
                hover_target = Some(id);
            }
            if cursor == CursorStyle::Default {
                cursor = match node.style.cursor {
                    Cursor::Default => CursorStyle::Default,
                    Cursor::Pointer => CursorStyle::Pointer,
                    Cursor::Text => CursorStyle::Text,
                    Cursor::Auto => {
                        if node.kind == NodeKind::Input
                            || node.style.user_select == UserSelect::Text
                        {
                            CursorStyle::Text
                        } else if node.events.contains_key(&EventKind::Click) {
                            CursorStyle::Pointer
                        } else {
                            CursorStyle::Default
                        }
                    }
                };
            }
            cur = node.parent;
        }
        let changed = self.hovered != hover_target;
        if changed {
            let prev = self.hovered;
            self.hovered = hover_target;
            for (nid, entering) in [(prev, false), (hover_target, true)] {
                if let Some(id) = nid {
                    if let Some(node) = self.nodes.get(&id) {
                        if let (Some(tr), Some(bg), Some(hbg)) = (
                            node.style.transition.filter(|t| t.duration_ms > 0),
                            node.style.background,
                            node.style.hover_background,
                        ) {
                            let target = if entering { hbg.to_array() } else { bg.to_array() };
                            let from = self
                                .animator
                                .color(id.0, AnimProp::Background)
                                .unwrap_or(if entering { bg.to_array() } else { hbg.to_array() });
                            self.animator.animate_color(
                                id.0,
                                AnimProp::Background,
                                from,
                                target,
                                tr.duration_ms as f32,
                                to_anim_easing(tr.easing),
                            );
                        }
                    }
                }
            }
            self.dirty = true;
        }
        (changed, cursor)
    }

    pub fn dispatch_pointer_up(&mut self) -> bool {
        let had_active = self.active.take().is_some();
        let had_drag = self.drag.take().is_some();
        if had_active || had_drag {
            self.dirty = true;
            true
        } else {
            false
        }
    }

    pub fn selected_text(&self) -> Option<String> {
        if let Some(id) = self.focused {
            let node = self.nodes.get(&id)?;
            if let Some((lo, hi)) = node.selection_range() {
                return Some(node.text.as_deref()?[lo..hi].to_string());
            }
        }
        let id = self.selected_text_node?;
        let node = self.nodes.get(&id)?;
        let (lo, hi) = node.selection_range()?;
        Some(node.text.as_deref()?[lo..hi].to_string())
    }

    pub fn cut_selection(&mut self) -> (Option<String>, InputDispatch) {
        let Some(id) = self.focused else {
            return (None, InputDispatch::None);
        };
        let cut = self.nodes.get_mut(&id).and_then(UiNode::drain_selection);
        let Some(selected) = cut else {
            return (None, InputDispatch::None);
        };
        let dispatch = self.finish_input_edit(id);
        self.sync_input_scroll(id);
        (Some(selected), dispatch)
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
            Some(handler) => InputDispatch::Callback {
                node: id,
                handler,
                value: node.text.clone().unwrap_or_default(),
            },
            None => InputDispatch::RedrawOnly,
        }
    }

    pub fn dispatch_click(&mut self, x: f32, y: f32) -> Option<(NodeId, HandlerId)> {
        if let Some(bar) = self.scrollbar_at(x, y) {
            let on_thumb = y >= bar.thumb.y && y <= bar.thumb.y + bar.thumb.h;
            let grab = if on_thumb {
                y - bar.thumb.y
            } else {
                bar.thumb_h * 0.5
            };
            let target = bar.scroll_for_thumb_top(y - grab);
            if let Some(node) = self.nodes.get_mut(&bar.container) {
                if (node.scroll_y - target).abs() > 0.01 {
                    node.scroll_y = target;
                    node.stick_to_bottom = false;
                    self.layout_dirty = true;
                }
            }
            self.drag = Some(Drag::Scrollbar { bar, grab });
            self.dirty = true;
            return None;
        }

        let hit = self.hit_test(x, y);
        let mut focus_target = None;
        let mut selectable_target = None;
        let mut cur = hit;
        while let Some(id) = cur {
            let Some(node) = self.nodes.get(&id) else {
                break;
            };
            if node.kind == NodeKind::Input {
                focus_target = Some(id);
                break;
            }
            if selectable_target.is_none()
                && node.kind == NodeKind::Text
                && node.style.user_select == UserSelect::Text
            {
                selectable_target = Some(id);
            }
            cur = node.parent;
        }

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

        if let Some(id) = focus_target {
            self.drag = Some(Drag::InputSelect { node: id });
            if let Some(offset) = self.input_offset_at(id, x, y) {
                if let Some(node) = self.nodes.get_mut(&id) {
                    node.selection_anchor = Some(offset);
                    node.caret = offset;
                }
                self.sync_input_scroll(id);
                self.dirty = true;
            }
        } else if let Some(id) = selectable_target {
            self.drag = Some(Drag::TextSelect { node: id });
            if let Some(offset) = self.text_offset_at(id, x, y) {
                if let Some(node) = self.nodes.get_mut(&id) {
                    node.selection_anchor = Some(offset);
                    node.caret = offset;
                }
                self.dirty = true;
            }
        }

        let mut cur = hit;
        while let Some(id) = cur {
            let node = self.nodes.get(&id)?;
            if let Some(&handler) = node.events.get(&EventKind::Click) {
                self.active = Some(id);
                self.dirty = true;
                return Some((id, handler));
            }
            cur = node.parent;
        }
        None
    }

    fn scrollbar_at(&self, x: f32, y: f32) -> Option<Scrollbar> {
        self.scrollbars.iter().rev().copied().find(|bar| {
            x >= bar.rect.right() - 12.0
                && x <= bar.rect.right()
                && y >= bar.rect.y
                && y <= bar.rect.bottom()
                && bar.clip.is_none_or(|c| {
                    x >= c.x && x <= c.right() && y >= c.y && y <= c.bottom()
                })
        })
    }

    fn text_offset_at(&self, id: NodeId, x: f32, y: f32) -> Option<usize> {
        let node = self.nodes.get(&id)?;
        let rect = self.node_rect(id)?;
        let text = node.text.as_deref().unwrap_or("");
        if text.is_empty() {
            return Some(0);
        }
        let font_size = node.style.font_size.unwrap_or(14.0);
        let inner_w = (rect.w - node.style.padding.horizontal()).max(0.0);
        let layout = apus_text::text_layout_styled(
            text,
            font_size,
            Some(inner_w),
            to_text_align(node.style.text_align),
            text_font_style(&node.style),
        );
        Some(layout.hit(
            x - (rect.x + node.style.padding.left),
            y - (rect.y + node.style.padding.top),
        ))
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
        let font_size = node.style.font_size.unwrap_or(14.0);
        let pad = input_padding(&node.style);
        let inner_w = (rect.w - pad.horizontal()).max(0.0);
        let layout = apus_text::text_layout_styled(
            text,
            font_size,
            Some(inner_w),
            apus_text::TextAlign::Start,
            text_font_style(&node.style),
        );
        Some(layout.hit(
            x - (rect.x + pad.left),
            y - (rect.y + pad.top) + node.scroll_y,
        ))
    }

    pub fn dispatch_text(&mut self, incoming: &str) -> InputDispatch {
        let Some(id) = self.focused else {
            return InputDispatch::None;
        };
        if incoming.is_empty() {
            return InputDispatch::None;
        }
        let Some(node) = self.nodes.get_mut(&id) else {
            return InputDispatch::None;
        };
        node.drain_selection();
        let text = node.text.get_or_insert_with(String::new);
        let caret = node.caret.min(text.len());
        text.insert_str(caret, incoming);
        node.caret = caret + incoming.len();
        node.composing = None;
        let dispatch = self.finish_input_edit(id);
        self.sync_input_scroll(id);
        dispatch
    }

    pub fn dispatch_ime(&mut self, text: &str, committed: bool) -> InputDispatch {
        if committed {
            return self.dispatch_text(text);
        }
        let Some(id) = self.focused else {
            return InputDispatch::None;
        };
        let Some(node) = self.nodes.get_mut(&id) else {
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
        let Some(id) = self.focused else {
            return InputDispatch::None;
        };
        if key == KeyAction::Escape {
            self.set_focus(None);
            return InputDispatch::RedrawOnly;
        }
        let input_inner_w = self.node_rect(id).map_or(0.0, |r| {
            let pad = self
                .nodes
                .get(&id)
                .map_or(0.0, |n| input_padding(&n.style).horizontal());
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
                    Some(h) => InputDispatch::Callback {
                        node: id,
                        handler: h,
                        value,
                    },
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
            KeyAction::Backspace => {
                if node.drain_selection().is_some() {
                    let dispatch = self.finish_input_edit(id);
                    self.sync_input_scroll(id);
                    return dispatch;
                }
                let text = node.text.get_or_insert_with(String::new);
                let caret = node.caret.min(text.len());
                if caret == 0 {
                    return InputDispatch::None;
                }
                let prev = prev_char_boundary(text, caret);
                text.drain(prev..caret);
                node.caret = prev;
                let dispatch = self.finish_input_edit(id);
                self.sync_input_scroll(id);
                dispatch
            }
            KeyAction::Delete => {
                if node.drain_selection().is_some() {
                    let dispatch = self.finish_input_edit(id);
                    self.sync_input_scroll(id);
                    return dispatch;
                }
                let text = node.text.get_or_insert_with(String::new);
                let caret = node.caret.min(text.len());
                if caret >= text.len() {
                    return InputDispatch::None;
                }
                let next = next_char_boundary(text, caret);
                text.drain(caret..next);
                let dispatch = self.finish_input_edit(id);
                self.sync_input_scroll(id);
                dispatch
            }
            KeyAction::Left => {
                node.selection_anchor = None;
                let text = node.text.as_deref().unwrap_or("");
                let caret = node.caret.min(text.len());
                if caret == 0 {
                    return InputDispatch::None;
                }
                node.caret = prev_char_boundary(text, caret);
                self.dirty = true;
                self.sync_input_scroll(id);
                InputDispatch::RedrawOnly
            }
            KeyAction::Right => {
                node.selection_anchor = None;
                let text = node.text.as_deref().unwrap_or("");
                let caret = node.caret.min(text.len());
                if caret >= text.len() {
                    return InputDispatch::None;
                }
                node.caret = next_char_boundary(text, caret);
                self.dirty = true;
                self.sync_input_scroll(id);
                InputDispatch::RedrawOnly
            }
            KeyAction::Up | KeyAction::Down => {
                if !node.multiline {
                    return InputDispatch::None;
                }
                let text = node.text.as_deref().unwrap_or("");
                let font_size = node.style.font_size.unwrap_or(14.0);
                let layout = apus_text::text_layout_styled(
                    text,
                    font_size,
                    Some(input_inner_w),
                    apus_text::TextAlign::Start,
                    text_font_style(&node.style),
                );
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
                node.selection_anchor = None;
                if node.caret == next {
                    return InputDispatch::None;
                }
                node.caret = next;
                self.dirty = true;
                self.sync_input_scroll(id);
                InputDispatch::RedrawOnly
            }
            KeyAction::Home | KeyAction::End => {
                let text = node.text.as_deref().unwrap_or("");
                let font_size = node.style.font_size.unwrap_or(14.0);
                let layout = apus_text::text_layout_styled(
                    text,
                    font_size,
                    Some(input_inner_w),
                    apus_text::TextAlign::Start,
                    text_font_style(&node.style),
                );
                let caret = node.caret.min(text.len());
                let line = layout.line_of(caret);
                let next = if key == KeyAction::Home {
                    layout.lines[line].start
                } else {
                    layout.lines[line].end
                };
                node.selection_anchor = None;
                if node.caret == next {
                    return InputDispatch::None;
                }
                node.caret = next;
                self.dirty = true;
                self.sync_input_scroll(id);
                InputDispatch::RedrawOnly
            }
            KeyAction::Escape => unreachable!(),
        }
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
                        let font_size = node.style.font_size.unwrap_or(14.0);
                        let pad = input_padding(&node.style);
                        let inner_w = (rect.w - pad.horizontal()).max(0.0);
                        let visible_h = (rect.h - pad.vertical()).max(0.0);
                        let layout = apus_text::text_layout_styled(
                            text,
                            font_size,
                            Some(inner_w),
                            apus_text::TextAlign::Start,
                            text_font_style(&node.style),
                        );
                        let max_scroll = (layout.height - visible_h).max(0.0);
                        if max_scroll > 0.0 {
                            let prev = node.scroll_y;
                            let next = (prev + delta_y).clamp(0.0, max_scroll);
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
                }
            }
            if node.style.overflow == Overflow::Scroll {
                let max_y = self.max_scroll.get(&id).copied().unwrap_or(0.0);
                if max_y > 0.0 {
                    let prev = node.scroll_y;
                    let next = (prev + delta_y).clamp(0.0, max_y);
                    if (next - prev).abs() > 0.01 {
                        if let Some(n) = self.nodes.get_mut(&id) {
                            n.scroll_y = next;
                            if n.auto_scroll {
                                n.stick_to_bottom = (max_y - next) <= 4.0;
                            }
                        }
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

    pub fn node_rect(&self, id: NodeId) -> Option<Rect> {
        self.hit_boxes
            .iter()
            .find(|hb| hb.id == id)
            .map(|hb| hb.rect)
    }

    fn to_layout_node(&self, id: NodeId) -> Option<LayoutNode> {
        let node = self.nodes.get(&id)?;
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
                        node.text
                            .as_deref()
                            .map(|t| t.split('\n').count().clamp(2, 6))
                            .unwrap_or(2)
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
                node.children
                    .iter()
                    .filter_map(|&cid| self.to_layout_node(cid))
                    .collect(),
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

fn input_padding(style: &Style) -> apus_style::Edges {
    if style.padding.horizontal() == 0.0 && style.padding.vertical() == 0.0 {
        apus_style::Edges::xy(10.0, 8.0)
    } else {
        style.padding
    }
}

fn to_gpu_font_family(f: StyleFontFamily) -> GpuFontFamily {
    match f {
        StyleFontFamily::SansSerif => GpuFontFamily::SansSerif,
        StyleFontFamily::Monospace => GpuFontFamily::Monospace,
    }
}

fn text_font_style(s: &Style) -> apus_text::FontStyle {
    apus_text::FontStyle {
        family: match s.font_family {
            StyleFontFamily::SansSerif => apus_text::FontFamily::SansSerif,
            StyleFontFamily::Monospace => apus_text::FontFamily::Monospace,
        },
        weight: match s.font_weight {
            StyleFontWeight::Normal => apus_text::FontWeight::Normal,
            StyleFontWeight::Bold => apus_text::FontWeight::Bold,
        },
    }
}

fn to_text_align(align: TextAlign) -> apus_text::TextAlign {
    match align {
        TextAlign::Start => apus_text::TextAlign::Start,
        TextAlign::Center => apus_text::TextAlign::Center,
        TextAlign::End => apus_text::TextAlign::End,
    }
}

fn to_gpu_font_weight(w: StyleFontWeight) -> GpuFontWeight {
    match w {
        StyleFontWeight::Normal => GpuFontWeight::Normal,
        StyleFontWeight::Bold => GpuFontWeight::Bold,
    }
}

fn to_gpu_object_fit(f: StyleObjectFit) -> GpuObjectFit {
    match f {
        StyleObjectFit::Cover => GpuObjectFit::Cover,
        StyleObjectFit::Contain => GpuObjectFit::Contain,
        StyleObjectFit::Fill => GpuObjectFit::Fill,
    }
}

fn emit_image_cmds(
    cmds: &mut Vec<DrawCmd>,
    s: &Style,
    u: &UiNode,
    rect: GpuRect,
    opacity: f32,
) {
    if let Some(bg) = s.background {
        cmds.push(DrawCmd::FillRect {
            rect,
            color: scale_alpha(bg.to_array(), opacity),
            radius: s.border_radius,
        });
    }
    if let Some(ref src) = u.src {
        cmds.push(DrawCmd::Image {
            rect,
            src: Arc::clone(src),
            radius: s.border_radius,
            object_fit: to_gpu_object_fit(s.object_fit),
            opacity,
        });
    }
    emit_borders(cmds, rect, &s.borders, s.border_radius, opacity);
}

fn push_border(cmds: &mut Vec<DrawCmd>, rect: GpuRect, color: Option<Color>, width: f32, radius: f32, opacity: f32) {
    if let Some(bc) = color {
        if width > 0.0 {
            cmds.push(DrawCmd::StrokeRect {
                rect,
                color: scale_alpha(bc, opacity),
                width,
                radius,
            });
        }
    }
}

fn emit_borders(cmds: &mut Vec<DrawCmd>, rect: GpuRect, borders: &Borders, radius: f32, opacity: f32) {
    if let Some(edge) = borders.uniform_edge() {
        push_border(
            cmds,
            rect,
            edge.color.map(StyleColor::to_array),
            edge.width,
            radius,
            opacity,
        );
        return;
    }
    let mut emit = |r: GpuRect, edge: apus_style::BorderEdge| {
        if edge.width > 0.0 {
            if let Some(c) = edge.color {
                cmds.push(DrawCmd::FillRect {
                    rect: r,
                    color: scale_alpha(c.to_array(), opacity),
                    radius: 0.0,
                });
            }
        }
    };
    let top = borders.top;
    let bottom = borders.bottom;
    let left = borders.left;
    let right = borders.right;
    emit(
        GpuRect {
            x: rect.x,
            y: rect.y,
            w: rect.w,
            h: top.width,
        },
        top,
    );
    emit(
        GpuRect {
            x: rect.x,
            y: rect.bottom() - bottom.width,
            w: rect.w,
            h: bottom.width,
        },
        bottom,
    );
    let top_off = if top.width > 0.0 && top.color.is_some() { top.width } else { 0.0 };
    let bottom_off = if bottom.width > 0.0 && bottom.color.is_some() { bottom.width } else { 0.0 };
    let inner_h = (rect.h - top_off - bottom_off).max(0.0);
    emit(
        GpuRect {
            x: rect.x,
            y: rect.y + top_off,
            w: left.width,
            h: inner_h,
        },
        left,
    );
    emit(
        GpuRect {
            x: rect.right() - right.width,
            y: rect.y + top_off,
            w: right.width,
            h: inner_h,
        },
        right,
    );
}

fn emit_input_cmds(
    cmds: &mut Vec<DrawCmd>,
    s: &Style,
    u: &UiNode,
    rect: GpuRect,
    opacity: f32,
    focused: bool,
) {
    let bg = s.background.map(StyleColor::to_array).unwrap_or(if focused {
        [30, 41, 59, 255]
    } else {
        [15, 23, 42, 255]
    });
    cmds.push(DrawCmd::FillRect {
        rect,
        color: scale_alpha(bg, opacity),
        radius: s.border_radius,
    });
    if focused {
        let width = [
            s.borders.top.width,
            s.borders.right.width,
            s.borders.bottom.width,
            s.borders.left.width,
        ]
        .into_iter()
        .fold(1.5f32, f32::max);
        push_border(
            cmds,
            rect,
            Some([56, 189, 248, 255]),
            width,
            s.border_radius,
            opacity,
        );
    } else {
        emit_borders(cmds, rect, &s.borders, s.border_radius, opacity);
    }

    let font_size = s.font_size.unwrap_or(14.0);
    let pad = input_padding(s);
    let inner_w = (rect.w - pad.horizontal()).max(0.0);
    let visible_h = (rect.h - pad.vertical()).max(0.0);
    let text_x = rect.x + pad.left;
    let value = u.text.as_deref().unwrap_or("");
    let comp = u.composing.as_deref().unwrap_or("");
    let caret = u.caret.min(value.len());
    let showing_placeholder = value.is_empty() && comp.is_empty();
    let display = if showing_placeholder {
        u.placeholder.clone().unwrap_or_default()
    } else if comp.is_empty() {
        value.to_string()
    } else {
        let mut buf = String::with_capacity(value.len() + comp.len());
        buf.push_str(&value[..caret]);
        buf.push_str(comp);
        buf.push_str(&value[caret..]);
        buf
    };
    let color = if showing_placeholder {
        [100, 116, 139, 255]
    } else {
        s.color
            .map(StyleColor::to_array)
            .unwrap_or([248, 250, 252, 255])
    };
    let layout = apus_text::text_layout_styled(
        &display,
        font_size,
        Some(inner_w),
        apus_text::TextAlign::Start,
        text_font_style(s),
    );
    let max_scroll = (layout.height - visible_h).max(0.0);
    let scroll = u.scroll_y.clamp(0.0, max_scroll);
    let text_y = rect.y + pad.top - scroll;

    if inner_w <= 0.0 || visible_h <= 0.0 {
        return;
    }
    cmds.push(DrawCmd::PushClip(GpuRect {
        x: text_x,
        y: rect.y + pad.top,
        w: inner_w,
        h: visible_h,
    }));
    if !showing_placeholder && comp.is_empty() {
        if let Some((lo, hi)) = u.selection_range() {
            for (top, x0, x1) in layout.selection_spans(lo, hi) {
                cmds.push(DrawCmd::FillRect {
                    rect: GpuRect {
                        x: text_x + x0,
                        y: text_y + top,
                        w: (x1 - x0).max(2.0),
                        h: layout.line_height,
                    },
                    color: scale_alpha([59, 130, 246, 120], opacity),
                    radius: 2.0,
                });
            }
        }
    }
    if !display.is_empty() {
        cmds.push(DrawCmd::Text(TextRun {
            x: text_x,
            y: text_y,
            text: Arc::from(display.clone()),
            font_size,
            font_family: to_gpu_font_family(s.font_family),
            font_weight: to_gpu_font_weight(s.font_weight),
            color: scale_alpha(color, opacity),
            max_width: Some(inner_w),
            align: GpuTextAlign::Start,
        }));
    }
    if focused {
        let caret_off = if comp.is_empty() {
            caret
        } else {
            caret + comp.len()
        };
        let (top, x) = layout.caret_position(caret_off.min(display.len()));
        cmds.push(DrawCmd::FillRect {
            rect: GpuRect {
                x: text_x + x,
                y: text_y + top + 1.0,
                w: 2.0,
                h: (layout.line_height - 2.0).max(8.0),
            },
            color: scale_alpha([56, 189, 248, 255], opacity),
            radius: 1.0,
        });
    }
    cmds.push(DrawCmd::PopClip);
}

fn emit_view_cmds(
    cmds: &mut Vec<DrawCmd>,
    s: &Style,
    rect: GpuRect,
    opacity: f32,
    is_hovered: bool,
    is_active: bool,
    anim_bg: Option<Color>,
) {
    if let Some(bg) = anim_bg {
        let eff_op = if is_active { opacity * 0.85 } else { opacity };
        cmds.push(DrawCmd::FillRect {
            rect,
            color: scale_alpha(bg, eff_op),
            radius: s.border_radius,
        });
    } else if let Some(bg) = s.hover_background.filter(|_| is_hovered) {
        cmds.push(DrawCmd::FillRect {
            rect,
            color: scale_alpha(bg.to_array(), opacity),
            radius: s.border_radius,
        });
    } else if let Some(grad) = s.background_gradient {
        let eff_op = if is_active { opacity * 0.85 } else { opacity };
        cmds.push(DrawCmd::FillGradientRect {
            rect,
            start_color: scale_alpha(grad.start.to_array(), eff_op),
            end_color: scale_alpha(grad.end.to_array(), eff_op),
            angle_deg: grad.angle_deg,
            radius: s.border_radius,
        });
    } else if let Some(bg) = s.background {
        let eff_op = if is_active { opacity * 0.85 } else { opacity };
        cmds.push(DrawCmd::FillRect {
            rect,
            color: scale_alpha(bg.to_array(), eff_op),
            radius: s.border_radius,
        });
    }
    emit_borders(cmds, rect, &s.borders, s.border_radius, opacity);
}

fn emit_text_cmds(
    cmds: &mut Vec<DrawCmd>,
    n: &apus_layout::FlatNode,
    s: &Style,
    opacity: f32,
    selection: Option<(usize, usize)>,
    anim_color: Option<Color>,
) {
    let text = n.text.as_deref().unwrap_or("");
    let max_width = Some((n.rect.w - n.style.padding.horizontal()).max(0.0));
    if let Some((lo, hi)) = selection {
        let layout = apus_text::text_layout_styled(
            text,
            s.font_size.unwrap_or(14.0),
            max_width,
            to_text_align(s.text_align),
            text_font_style(s),
        );
        for (top, x0, x1) in layout.selection_spans(lo, hi) {
            cmds.push(DrawCmd::FillRect {
                rect: GpuRect {
                    x: n.rect.x + n.style.padding.left + x0,
                    y: n.rect.y + n.style.padding.top + top,
                    w: (x1 - x0).max(2.0),
                    h: layout.line_height,
                },
                color: scale_alpha([59, 130, 246, 100], opacity),
                radius: 2.0,
            });
        }
    }
    let color = anim_color
        .or_else(|| s.color.map(StyleColor::to_array))
        .unwrap_or([17, 24, 39, 255]);
    cmds.push(DrawCmd::Text(TextRun {
        x: n.rect.x + n.style.padding.left,
        y: n.rect.y + n.style.padding.top,
        text: n.text.clone().unwrap_or_else(|| Arc::from("")),
        font_size: s.font_size.unwrap_or(14.0),
        font_family: to_gpu_font_family(s.font_family),
        font_weight: to_gpu_font_weight(s.font_weight),
        color: scale_alpha(color, opacity),
        max_width,
        align: match s.text_align {
            apus_style::TextAlign::Start => GpuTextAlign::Start,
            apus_style::TextAlign::Center => GpuTextAlign::Center,
            apus_style::TextAlign::End => GpuTextAlign::End,
        },
    }));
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
    let id = NodeId(b.id);
    out.push(HitBox {
        id,
        rect: b.rect,
        clip: b.clip,
    });
    if b.style.overflow == Overflow::Scroll {
        max_scroll.insert(id, (b.content_height - b.rect.h).max(0.0));
    }
    for child in &b.children {
        collect_hit_boxes(child, out, max_scroll);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create(id: u32, kind: NodeKind) -> TreeOp { TreeOp::Create { id: NodeId(id), kind } }
    fn style(id: u32, k: &str, v: &str) -> TreeOp { TreeOp::SetStyle { id: NodeId(id), key: k.into(), value: v.into() } }
    fn append(p: u32, c: u32) -> TreeOp { TreeOp::AppendChild { parent: NodeId(p), child: NodeId(c) } }
    fn event(id: u32, ev: EventKind, h: u32) -> TreeOp { TreeOp::SetEvent { id: NodeId(id), event: ev, handler: Some(HandlerId(h)) } }
    fn set_text(id: u32, t: &str) -> TreeOp { TreeOp::SetText { id: NodeId(id), text: t.into() } }

    #[test]
    fn builds_tree_hit_tests_and_bubbles_click_to_ancestor_button() {
        let mut tree = UiTree::new();
        tree.apply_batch(&[
            create(1, NodeKind::View), style(1, "padding", "20px"),
            create(2, NodeKind::View), style(2, "width", "120px"), style(2, "height", "40px"),
            event(2, EventKind::Click, 7),
            create(3, NodeKind::Text), set_text(3, "+1"),
            append(2, 3), append(1, 2), TreeOp::SetRoot { id: NodeId(1) },
        ]).unwrap();

        assert!(tree.is_dirty());
        tree.layout(400.0, 300.0).unwrap();
        assert!(!tree.is_dirty());
        assert_eq!(tree.dispatch_click(25.0, 25.0), Some((NodeId(2), HandlerId(7))));
        assert_eq!(tree.dispatch_click(200.0, 200.0), None);
    }

    #[test]
    fn invalid_batch_rolls_back_atomically() {
        let mut tree = UiTree::new();
        tree.apply_batch(&[create(1, NodeKind::View), TreeOp::SetRoot { id: NodeId(1) }]).unwrap();
        let err = tree.apply_batch(&[create(2, NodeKind::View), append(99, 2)]).unwrap_err();
        assert_eq!(err, RuntimeError::UnknownNode(NodeId(99)));
        assert_eq!(tree.node_count(), 1);
    }

    #[test]
    fn removes_subtree_recursively() {
        let mut tree = UiTree::new();
        tree.apply_batch(&[
            create(1, NodeKind::View), create(2, NodeKind::View), create(3, NodeKind::Text),
            append(2, 3), append(1, 2), TreeOp::SetRoot { id: NodeId(1) },
        ]).unwrap();
        assert_eq!(tree.node_count(), 3);
        tree.apply_batch(&[TreeOp::Remove { id: NodeId(2) }]).unwrap();
        assert_eq!(tree.node_count(), 1);
    }

    #[test]
    fn wheel_scrolls_and_clamps_within_scrollable_container() {
        let mut tree = UiTree::new();
        tree.apply_batch(&[
            create(1, NodeKind::View), style(1, "overflow", "scroll"), style(1, "height", "100px"),
            create(2, NodeKind::View), style(2, "height", "250px"),
            append(1, 2), TreeOp::SetRoot { id: NodeId(1) },
        ]).unwrap();

        tree.layout(200.0, 100.0).unwrap();
        assert!(tree.dispatch_wheel(50.0, 50.0, 60.0));
        assert_eq!(tree.scroll_y(NodeId(1)), 60.0);
        assert!(tree.dispatch_wheel(50.0, 50.0, 500.0));
        assert_eq!(tree.scroll_y(NodeId(1)), 150.0);
        assert!(!tree.dispatch_wheel(50.0, 50.0, 30.0));
    }

    #[test]
    fn input_focus_utf8_editing_ime_and_submit() {
        let mut tree = UiTree::new();
        tree.apply_batch(&[
            create(1, NodeKind::View),
            create(2, NodeKind::Input), style(2, "width", "240px"), style(2, "height", "36px"),
            TreeOp::SetPlaceholder { id: NodeId(2), text: "输入消息...".into() },
            event(2, EventKind::Input, 10), event(2, EventKind::Submit, 11),
            append(1, 2), TreeOp::SetRoot { id: NodeId(1) },
        ]).unwrap();

        tree.layout(400.0, 200.0).unwrap();
        assert_eq!(tree.focused(), None);
        tree.dispatch_click(50.0, 18.0);
        assert_eq!(tree.focused(), Some(NodeId(2)));

        let cb = |h: u32, v: &str| InputDispatch::Callback { node: NodeId(2), handler: HandlerId(h), value: v.into() };
        assert_eq!(tree.dispatch_ime("nihao", false), InputDispatch::RedrawOnly);
        assert_eq!(tree.dispatch_ime("你好", true), cb(10, "你好"));
        assert_eq!(tree.dispatch_text("!"), cb(10, "你好!"));
        assert_eq!(tree.dispatch_key(KeyAction::Backspace), cb(10, "你好"));
        assert_eq!(tree.dispatch_key(KeyAction::Enter), cb(11, "你好"));
        assert_eq!(tree.dispatch_key(KeyAction::SelectAll), InputDispatch::RedrawOnly);
        assert_eq!(tree.selected_text().as_deref(), Some("你好"));
        let (cut, dispatch) = tree.cut_selection();
        assert_eq!(cut.as_deref(), Some("你好"));
        assert_eq!(dispatch, cb(10, ""));
    }

    #[test]
    fn user_select_is_opt_in_and_drag_selects_a_substring() {
        let mut tree = UiTree::new();
        tree.apply_batch(&[
            create(1, NodeKind::View),
            create(2, NodeKind::Text), set_text(2, "Non-selectable title"),
            create(3, NodeKind::Text), style(3, "user-select", "text"), set_text(3, "Copyable message"),
            append(1, 2), append(1, 3), TreeOp::SetRoot { id: NodeId(1) },
        ]).unwrap();

        tree.layout(300.0, 200.0).unwrap();
        let (r2, r3) = (tree.node_rect(NodeId(2)).unwrap(), tree.node_rect(NodeId(3)).unwrap());
        tree.dispatch_click(r2.x + 5.0, r2.y + 5.0);
        assert_eq!(tree.selected_text(), None);
        assert_eq!(tree.dispatch_pointer_move(r2.x + 5.0, r2.y + 5.0).1, CursorStyle::Default);

        tree.dispatch_click(r3.x + 1.0, r3.y + 5.0);
        assert_eq!(tree.selected_text(), None);
        let layout = apus_text::text_layout("Copyable message", 14.0, None);
        let end_x = layout.caret_position(8).1;
        tree.dispatch_pointer_move(r3.x + end_x, r3.y + 5.0);
        tree.dispatch_pointer_up();
        assert_eq!(tree.selected_text().as_deref(), Some("Copyable"));
        assert_eq!(tree.dispatch_pointer_move(r3.x + 5.0, r3.y + 5.0).1, CursorStyle::Text);
    }

    #[test]
    fn clicking_input_places_caret_at_pointer_and_typing_inserts_there() {
        let mut tree = UiTree::new();
        tree.apply_batch(&[
            create(1, NodeKind::View),
            create(2, NodeKind::Input), style(2, "width", "240px"), style(2, "height", "36px"),
            set_text(2, "hello world"),
            event(2, EventKind::Input, 10),
            append(1, 2), TreeOp::SetRoot { id: NodeId(1) },
        ]).unwrap();
        tree.layout(400.0, 200.0).unwrap();
        let r = tree.node_rect(NodeId(2)).unwrap();
        let layout = apus_text::text_layout("hello world", 14.0, Some(220.0));
        let x = r.x + 10.0 + layout.caret_position(5).1;
        tree.dispatch_click(x, r.y + 18.0);
        let cb = |v: &str| InputDispatch::Callback { node: NodeId(2), handler: HandlerId(10), value: v.into() };
        assert_eq!(tree.dispatch_text("!"), cb("hello! world"));
        tree.dispatch_pointer_up();
    }

    #[test]
    fn multiline_input_up_down_navigates_lines_and_scrolls_internally() {
        let mut tree = UiTree::new();
        let text = "line one\nline two\nline three\nline four\nline five\nline six";
        tree.apply_batch(&[
            create(1, NodeKind::View),
            create(2, NodeKind::Input), style(2, "width", "240px"), style(2, "height", "60px"),
            TreeOp::SetMultiline { id: NodeId(2), multiline: true },
            set_text(2, text),
            event(2, EventKind::Input, 10),
            append(1, 2), TreeOp::SetRoot { id: NodeId(1) },
        ]).unwrap();
        tree.layout(400.0, 200.0).unwrap();
        let r = tree.node_rect(NodeId(2)).unwrap();
        tree.dispatch_click(r.x + 10.0, r.y + 10.0);
        tree.dispatch_pointer_up();
        assert_eq!(tree.dispatch_key(KeyAction::End), InputDispatch::RedrawOnly);
        assert_eq!(tree.dispatch_key(KeyAction::Down), InputDispatch::RedrawOnly);
        let cb = |v: &str| InputDispatch::Callback { node: NodeId(2), handler: HandlerId(10), value: v.into() };
        assert_eq!(
            tree.dispatch_text("X"),
            cb("line one\nline twoX\nline three\nline four\nline five\nline six")
        );
        for _ in 0..6 {
            tree.dispatch_key(KeyAction::Down);
        }
        assert!(tree.scroll_y(NodeId(2)) > 0.0);
        for _ in 0..6 {
            tree.dispatch_key(KeyAction::Up);
        }
        assert_eq!(tree.scroll_y(NodeId(2)), 0.0);
    }

    #[test]
    fn scrollbar_thumb_can_be_dragged_and_track_clicked() {
        let mut tree = UiTree::new();
        tree.apply_batch(&[
            create(1, NodeKind::View), style(1, "overflow", "scroll"), style(1, "height", "100px"),
            create(2, NodeKind::View), style(2, "height", "300px"),
            append(1, 2), TreeOp::SetRoot { id: NodeId(1) },
        ]).unwrap();
        tree.layout(200.0, 100.0).unwrap();
        assert!(tree.dispatch_click(196.0, 12.0).is_none());
        assert!(tree.dispatch_pointer_move(196.0, 60.0).0);
        tree.dispatch_pointer_up();
        let dragged = tree.scroll_y(NodeId(1));
        assert!(dragged > 100.0 && dragged <= 200.0, "dragged to {dragged}");

        tree.dispatch_click(196.0, 95.0);
        tree.dispatch_pointer_up();
        assert!(tree.scroll_y(NodeId(1)) > dragged);
    }

    #[test]
    fn single_side_border_renders_as_edge_strip() {
        let mut tree = UiTree::new();
        tree.apply_batch(&[
            create(1, NodeKind::View),
            style(1, "height", "40px"),
            style(1, "border-bottom", "1px solid #ff0000"),
            TreeOp::SetRoot { id: NodeId(1) },
        ]).unwrap();
        tree.layout(200.0, 100.0).unwrap();
        let cmds = tree.build_display_list([0, 0, 0, 255]);
        let strip = cmds.iter().find_map(|c| match c {
            DrawCmd::FillRect { rect, color, .. } if *color == [255, 0, 0, 255] => Some(*rect),
            _ => None,
        });
        let strip = strip.expect("expected bottom border FillRect");
        assert_eq!((strip.x, strip.y, strip.w, strip.h), (0.0, 39.0, 200.0, 1.0));
        assert!(!cmds.iter().any(|c| matches!(c, DrawCmd::StrokeRect { .. })));
    }

    #[test]
    fn overflowing_scroll_container_emits_scrollbar_thumb() {
        let mut tree = UiTree::new();
        tree.apply_batch(&[
            create(1, NodeKind::View), style(1, "overflow", "scroll"), style(1, "height", "100px"),
            create(2, NodeKind::View), style(2, "height", "300px"),
            append(1, 2), TreeOp::SetRoot { id: NodeId(1) },
        ]).unwrap();

        tree.layout(200.0, 100.0).unwrap();
        let cmds = tree.build_display_list([0, 0, 0, 255]);
        let thumb = cmds.iter().find_map(|c| match c {
            DrawCmd::FillRect { rect, radius, .. } if rect.w > 2.0 && rect.w <= 6.0 && *radius >= 2.0 => Some(*rect),
            _ => None,
        });
        let thumb = thumb.expect("expected scrollbar thumb FillRect");
        assert!(thumb.x > 190.0 && thumb.h >= 20.0 && thumb.h < 100.0);
    }

    #[test]
    fn paint_only_style_change_skips_relayout_and_updates_display_list() {
        let mut tree = UiTree::new();
        tree.apply_batch(&[
            create(1, NodeKind::View),
            style(1, "background", "#112233"),
            TreeOp::SetRoot { id: NodeId(1) },
        ])
        .unwrap();

        tree.layout(200.0, 100.0).unwrap();
        assert!(!tree.layout_dirty);

        tree.apply_batch(&[style(1, "background", "#445566")]).unwrap();
        assert!(tree.is_dirty());
        assert!(!tree.layout_dirty);

        tree.layout(200.0, 100.0).unwrap();
        let cmds = tree.build_display_list([0, 0, 0, 255]);
        assert!(cmds.iter().any(|c| matches!(
            c,
            DrawCmd::FillRect { color: [0x44, 0x55, 0x66, 255], .. }
        )));

        tree.apply_batch(&[style(1, "padding", "12px")]).unwrap();
        assert!(tree.layout_dirty);
    }
}
