use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use apus_layout::Rect;
use apus_style::{Style, StyleCondition, VariantRule};

const MAX_UNDO_DEPTH: usize = 256;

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
    PointerDown,
    PointerDownOutside,
    KeyDown,
    Focus,
    Blur,
    Scroll,
    Resize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnchorPlacement {
    Top,
    TopStart,
    TopEnd,
    Bottom,
    BottomStart,
    BottomEnd,
    Left,
    LeftStart,
    LeftEnd,
    Right,
    RightStart,
    RightEnd,
}

impl AnchorPlacement {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "top" => Some(Self::Top),
            "top-start" => Some(Self::TopStart),
            "top-end" => Some(Self::TopEnd),
            "bottom" => Some(Self::Bottom),
            "bottom-start" => Some(Self::BottomStart),
            "bottom-end" => Some(Self::BottomEnd),
            "left" => Some(Self::Left),
            "left-start" => Some(Self::LeftStart),
            "left-end" => Some(Self::LeftEnd),
            "right" => Some(Self::Right),
            "right-start" => Some(Self::RightStart),
            "right-end" => Some(Self::RightEnd),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PortalAnchor {
    pub target: NodeId,
    pub placement: AnchorPlacement,
    pub offset: f32,
    pub flip: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventTarget {
    pub node: NodeId,
    pub handler: HandlerId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventPath {
    pub target: NodeId,
    pub listeners: Vec<EventTarget>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusEvent {
    Focus { node: NodeId, handler: HandlerId },
    Blur { node: NodeId, handler: HandlerId },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollEvent {
    pub node: NodeId,
    pub handler: HandlerId,
    pub scroll_y: f32,
    pub scroll_height: f32,
    pub viewport_height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResizeEvent {
    pub node: NodeId,
    pub handler: HandlerId,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NodeMeasure {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub scroll_y: f32,
    pub scroll_height: f32,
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
    Tab { backwards: bool },
    SelectAll,
    Undo,
    Redo,
}

impl KeyAction {
    pub fn label(&self) -> &'static str {
        match self {
            KeyAction::Backspace => "backspace",
            KeyAction::Delete => "delete",
            KeyAction::Enter => "enter",
            KeyAction::InsertNewline => "shift+enter",
            KeyAction::Left => "left",
            KeyAction::Right => "right",
            KeyAction::Up => "up",
            KeyAction::Down => "down",
            KeyAction::Home => "home",
            KeyAction::End => "end",
            KeyAction::Escape => "escape",
            KeyAction::Tab { backwards: false } => "tab",
            KeyAction::Tab { backwards: true } => "shift+tab",
            KeyAction::SelectAll => "select-all",
            KeyAction::Undo => "undo",
            KeyAction::Redo => "redo",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyDownDispatch {
    pub node: NodeId,
    pub handler: HandlerId,
    pub key: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputDispatch {
    None,
    RedrawOnly,
    Callback { node: NodeId, handler: HandlerId, value: String },
}

#[derive(Clone, Debug, PartialEq)]
pub enum TreeOp {
    Create { id: NodeId, kind: NodeKind },
    SetRoot { id: NodeId },
    AppendChild { parent: NodeId, child: NodeId },
    InsertChild { parent: NodeId, child: NodeId, index: usize },
    Remove { id: NodeId },
    SetStyle { id: NodeId, key: String, value: String },
    SetInlineStyle { id: NodeId, decls: Vec<(String, String)> },
    SetClassStyle { id: NodeId, base: Vec<(String, String)>, variants: Vec<VariantRule>, is_group: bool },
    SetTokens { id: NodeId, tokens: Vec<(String, String)> },
    SetData { id: NodeId, key: String, value: Option<String> },
    SetDisabled { id: NodeId, disabled: bool },
    SetFocusable { id: NodeId, focusable: bool },
    SetFocusTrap { id: NodeId, enabled: bool, restore_focus: bool },
    Focus { id: Option<NodeId> },
    SetPortal { id: NodeId, enabled: bool, anchor: Option<PortalAnchor> },
    SetRole { id: NodeId, role: Option<String> },
    SetAria { id: NodeId, key: String, value: Option<String> },
    SetText { id: NodeId, text: String },
    SetPlaceholder { id: NodeId, text: String },
    SetSrc { id: NodeId, src: String },
    SetMultiline { id: NodeId, multiline: bool },
    SetAutoScroll { id: NodeId, enabled: bool },
    SetEvent { id: NodeId, event: EventKind, handler: Option<HandlerId> },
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TextSnapshot {
    pub(crate) text: Option<String>,
    pub(crate) caret: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct UiNode {
    pub(crate) kind: NodeKind,
    pub(crate) parent: Option<NodeId>,
    pub(crate) children: Vec<NodeId>,
    pub(crate) class_base: Vec<(String, String)>,
    pub(crate) variant_rules: Vec<VariantRule>,
    pub(crate) inline_decls: Vec<(String, String)>,
    pub(crate) tokens: BTreeMap<String, String>,
    pub(crate) data: BTreeMap<String, String>,
    pub(crate) disabled: bool,
    pub(crate) focusable: bool,
    pub(crate) focus_trap: bool,
    pub(crate) restore_focus: bool,
    pub(crate) portal: bool,
    pub(crate) portal_anchor: Option<PortalAnchor>,
    pub(crate) role: Option<String>,
    pub(crate) aria: BTreeMap<String, String>,
    pub(crate) is_group: bool,
    pub(crate) style: Style,
    pub(crate) text: Option<String>,
    pub(crate) placeholder: Option<String>,
    pub(crate) src: Option<Arc<str>>,
    pub(crate) multiline: bool,
    pub(crate) auto_scroll: bool,
    pub(crate) stick_to_bottom: bool,
    pub(crate) caret: usize,
    pub(crate) selection_anchor: Option<usize>,
    pub(crate) composing: Option<String>,
    pub(crate) undo_stack: Vec<TextSnapshot>,
    pub(crate) redo_stack: Vec<TextSnapshot>,
    pub(crate) scroll_y: f32,
    pub(crate) events: BTreeMap<EventKind, HandlerId>,
}

impl UiNode {
    pub(crate) fn new(kind: NodeKind) -> Self {
        Self {
            kind,
            parent: None,
            children: Vec::new(),
            class_base: Vec::new(),
            variant_rules: Vec::new(),
            inline_decls: Vec::new(),
            tokens: BTreeMap::new(),
            data: BTreeMap::new(),
            disabled: false,
            focusable: false,
            focus_trap: false,
            restore_focus: false,
            portal: false,
            portal_anchor: None,
            role: None,
            aria: BTreeMap::new(),
            is_group: false,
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
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            scroll_y: 0.0,
            events: BTreeMap::new(),
        }
    }

    pub(crate) fn has_condition(&self, predicate: impl Fn(&StyleCondition) -> bool) -> bool {
        self.variant_rules.iter().any(|r| r.conditions.iter().any(&predicate))
    }

    pub(crate) fn has_hover_variant(&self) -> bool {
        self.has_condition(|c| matches!(c, StyleCondition::Hover))
    }

    pub(crate) fn has_active_variant(&self) -> bool {
        self.has_condition(|c| matches!(c, StyleCondition::Active))
    }

    pub(crate) fn set_inline_decl(&mut self, key: String, value: String) {
        if let Some(slot) = self.inline_decls.iter_mut().find(|(k, _)| *k == key) {
            slot.1 = value;
        } else {
            self.inline_decls.push((key, value));
        }
    }
    pub(crate) fn set_text(&mut self, text: &str) -> bool {
        if self.text.as_deref() == Some(text) {
            return false;
        }
        self.caret = clamp_caret(text, self.caret);
        self.selection_anchor = None;
        self.text = Some(text.to_string());
        true
    }

    pub(crate) fn set_placeholder(&mut self, text: &str) -> bool {
        if self.placeholder.as_deref() == Some(text) {
            return false;
        }
        self.placeholder = Some(text.to_string());
        true
    }

    pub(crate) fn set_src(&mut self, src: &str) -> bool {
        if self.src.as_deref() == Some(src) {
            return false;
        }
        self.src = Some(Arc::from(src));
        true
    }

    pub(crate) fn set_multiline(&mut self, multiline: bool) -> bool {
        if self.multiline == multiline {
            return false;
        }
        self.multiline = multiline;
        true
    }

    pub(crate) fn set_auto_scroll(&mut self, enabled: bool) -> bool {
        if self.auto_scroll == enabled {
            return false;
        }
        self.auto_scroll = enabled;
        self.stick_to_bottom = enabled;
        true
    }

    pub(crate) fn set_event(&mut self, event: EventKind, handler: Option<HandlerId>) {
        match handler {
            Some(h) => {
                self.events.insert(event, h);
            }
            None => {
                self.events.remove(&event);
            }
        }
    }

    pub(crate) fn sync_scroll_stick(&mut self) {
        if self.style.scroll_stick == apus_style::ScrollStick::Bottom && !self.auto_scroll {
            self.auto_scroll = true;
            self.stick_to_bottom = true;
        }
    }

    pub(crate) fn selection_range(&self) -> Option<(usize, usize)> {
        let len = self.text.as_deref().map_or(0, str::len);
        let a = self.selection_anchor?.min(len);
        let c = self.caret.min(len);
        let (lo, hi) = if a <= c { (a, c) } else { (c, a) };
        (lo < hi).then_some((lo, hi))
    }

    pub(crate) fn set_caret(&mut self, next: usize) -> bool {
        self.selection_anchor = None;
        if self.caret == next {
            return false;
        }
        self.caret = next;
        true
    }

    pub(crate) fn drain_selection(&mut self) -> Option<String> {
        let range = self.selection_range();
        self.selection_anchor = None;
        let (lo, hi) = range?;
        self.caret = lo;
        self.text.as_mut().map(|t| t.drain(lo..hi).collect())
    }

    pub(crate) fn snapshot(&self) -> TextSnapshot {
        TextSnapshot { text: self.text.clone(), caret: self.caret }
    }

    pub(crate) fn record_undo(&mut self) {
        let snapshot = self.snapshot();
        push_bounded(&mut self.undo_stack, snapshot);
        self.redo_stack.clear();
    }

    pub(crate) fn restore_snapshot(&mut self, snapshot: TextSnapshot) {
        let TextSnapshot { text, caret } = snapshot;
        self.caret = text.as_deref().map_or(0, |value| clamp_caret(value, caret));
        self.text = text;
        self.selection_anchor = None;
        self.composing = None;
    }

    pub(crate) fn undo(&mut self) -> bool {
        let Some(prev) = self.undo_stack.pop() else {
            return false;
        };
        let current = self.snapshot();
        push_bounded(&mut self.redo_stack, current);
        self.restore_snapshot(prev);
        true
    }

    pub(crate) fn redo(&mut self) -> bool {
        let Some(next) = self.redo_stack.pop() else {
            return false;
        };
        let current = self.snapshot();
        push_bounded(&mut self.undo_stack, current);
        self.restore_snapshot(next);
        true
    }

    pub(crate) fn to_node_snapshot(&self, id: NodeId) -> NodeSnapshot {
        NodeSnapshot {
            id,
            kind: self.kind,
            parent: self.parent,
            children: self.children.clone(),
            style: self.style.clone(),
            text: self.text.clone(),
            placeholder: self.placeholder.clone(),
            src: self.src.as_ref().map(|s| s.to_string()),
            multiline: self.multiline,
            scroll_y: self.scroll_y,
            events: self.events.iter().map(|(&event, &handler)| (event, handler)).collect(),
            disabled: self.disabled,
            data: self.data.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
            role: self.role.clone(),
            aria: self.aria.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct NodeSnapshot {
    pub id: NodeId,
    pub kind: NodeKind,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub style: Style,
    pub text: Option<String>,
    pub placeholder: Option<String>,
    pub src: Option<String>,
    pub multiline: bool,
    pub scroll_y: f32,
    pub events: Vec<(EventKind, HandlerId)>,
    pub disabled: bool,
    pub data: Vec<(String, String)>,
    pub role: Option<String>,
    pub aria: Vec<(String, String)>,
}

pub(crate) fn clamp_caret(text: &str, caret: usize) -> usize {
    let mut caret = caret.min(text.len());
    while !text.is_char_boundary(caret) {
        caret = caret.saturating_sub(1);
    }
    caret
}

fn push_bounded(stack: &mut Vec<TextSnapshot>, snapshot: TextSnapshot) {
    if stack.len() >= MAX_UNDO_DEPTH {
        stack.remove(0);
    }
    stack.push(snapshot);
}

pub(crate) fn prev_char_boundary(text: &str, caret: usize) -> usize {
    text[..caret].char_indices().next_back().map_or(0, |(idx, _)| idx)
}

pub(crate) fn next_char_boundary(text: &str, caret: usize) -> usize {
    text[caret..].chars().next().map_or(caret, |ch| caret + ch.len_utf8())
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct HitBox {
    pub(crate) id: NodeId,
    pub(crate) rect: Rect,
    pub(crate) clip: Option<Rect>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Scrollbar {
    pub(crate) container: NodeId,
    pub(crate) rect: Rect,
    pub(crate) clip: Option<Rect>,
    pub(crate) clip_radius: f32,
    pub(crate) thumb: Rect,
    pub(crate) track_top: f32,
    pub(crate) track_h: f32,
    pub(crate) thumb_h: f32,
    pub(crate) max_scroll: f32,
}

impl Scrollbar {
    pub(crate) fn travel(&self) -> f32 {
        (self.track_h - self.thumb_h).max(0.0)
    }

    pub(crate) fn scroll_for_thumb_top(&self, thumb_top: f32) -> f32 {
        let travel = self.travel();
        if travel <= 0.0 {
            return 0.0;
        }
        let frac = ((thumb_top - self.track_top) / travel).clamp(0.0, 1.0);
        frac * self.max_scroll
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Drag {
    Scrollbar { bar: Scrollbar, grab: f32 },
    TextSelect { node: NodeId },
    InputSelect { node: NodeId },
}
