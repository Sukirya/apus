use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::sync::Arc;

use apus_layout::Rect;
use apus_style::{ScrollStick, Style, StyleCondition, VariantRule};
use apus_text::clamp_caret;

use crate::style_resolve::{CompiledVariantRule, StyleDecl};

const MAX_UNDO_DEPTH: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HandlerId(pub u32);

macro_rules! wire_enum {
    ($name:ident { $($variant:ident => $label:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum $name { $($variant),+ }

        impl $name {
            pub fn parse(s: &str) -> Option<Self> {
                match s { $($label => Some(Self::$variant),)+ _ => None }
            }

            pub fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $label),+ }
            }
        }
    };
}

wire_enum! { NodeKind {
    View => "view",
    Text => "text",
    Input => "input",
    Image => "image",
} }

wire_enum! { EventKind {
    Click => "click",
    Input => "input",
    Submit => "submit",
    PointerEnter => "pointerenter",
    PointerLeave => "pointerleave",
    PointerDown => "pointerdown",
    PointerDownOutside => "pointerdownoutside",
    KeyDown => "keydown",
    Focus => "focus",
    Blur => "blur",
    Scroll => "scroll",
    Resize => "resize",
} }

wire_enum! { AnchorPlacement {
    Top => "top",
    TopStart => "top-start",
    TopEnd => "top-end",
    Bottom => "bottom",
    BottomStart => "bottom-start",
    BottomEnd => "bottom-end",
    Left => "left",
    LeftStart => "left-start",
    LeftEnd => "left-end",
    Right => "right",
    RightStart => "right-start",
    RightEnd => "right-end",
} }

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
    SetScrollY { id: NodeId, y: f32 },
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
    pub(crate) text: Option<Arc<str>>,
    pub(crate) caret: usize,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct TextBody {
    pub(crate) text: Option<Arc<str>>,
    pub(crate) selection_anchor: Option<usize>,
    pub(crate) caret: usize,
}

impl TextBody {
    fn selection_range(&self) -> Option<(usize, usize)> {
        let len = self.text.as_deref().map_or(0, str::len);
        let a = self.selection_anchor?.min(len);
        let c = self.caret.min(len);
        let (lo, hi) = if a <= c { (a, c) } else { (c, a) };
        (lo < hi).then_some((lo, hi))
    }

    fn set_caret(&mut self, next: usize) -> bool {
        self.selection_anchor = None;
        if self.caret == next {
            return false;
        }
        self.caret = next;
        true
    }

    fn place_caret(&mut self, offset: usize) {
        self.selection_anchor = Some(offset);
        self.caret = offset;
    }

    fn clear_selection(&mut self) -> bool {
        self.selection_anchor.take().is_some()
    }

    fn drain_selection(&mut self) -> Option<String> {
        let range = self.selection_range();
        self.selection_anchor = None;
        let (lo, hi) = range?;
        let stored = self.text.get_or_insert_with(|| Arc::from(""));
        let mut buf = String::from(stored.as_ref());
        let out = buf[lo..hi].to_string();
        buf.replace_range(lo..hi, "");
        *stored = Arc::from(buf);
        self.caret = clamp_caret(stored, lo);
        Some(out)
    }

    fn set_text(&mut self, text: &str) -> bool {
        if self.text.as_deref() == Some(text) {
            return false;
        }
        self.caret = clamp_caret(text, self.caret);
        self.selection_anchor = None;
        self.text = Some(Arc::from(text));
        true
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ScrollState {
    pub(crate) auto_scroll: bool,
    pub(crate) stick_to_bottom: bool,
    pub(crate) scroll_y: f32,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct InputState {
    pub(crate) edit: TextBody,
    pub(crate) placeholder: Option<String>,
    pub(crate) multiline: bool,
    pub(crate) scroll: ScrollState,
    pub(crate) composing: Option<String>,
    pub(crate) undo_stack: VecDeque<TextSnapshot>,
    pub(crate) redo_stack: VecDeque<TextSnapshot>,
}

#[derive(Clone, Debug)]
pub(crate) enum NodeBody {
    View(ScrollState),
    Text(TextBody),
    Input(Box<InputState>),
    Image(Option<Arc<str>>),
}

impl NodeBody {
    fn new(kind: NodeKind) -> Self {
        match kind {
            NodeKind::View => NodeBody::View(ScrollState::default()),
            NodeKind::Text => NodeBody::Text(TextBody::default()),
            NodeKind::Input => NodeBody::Input(Box::default()),
            NodeKind::Image => NodeBody::Image(None),
        }
    }

    pub(crate) fn kind(&self) -> NodeKind {
        match self {
            NodeBody::View(_) => NodeKind::View,
            NodeBody::Text(_) => NodeKind::Text,
            NodeBody::Input(_) => NodeKind::Input,
            NodeBody::Image(_) => NodeKind::Image,
        }
    }

    fn text_body(&self) -> Option<&TextBody> {
        match self {
            NodeBody::Text(t) => Some(t),
            NodeBody::Input(s) => Some(&s.edit),
            NodeBody::View(_) | NodeBody::Image(_) => None,
        }
    }

    fn text_body_mut(&mut self) -> Option<&mut TextBody> {
        match self {
            NodeBody::Text(t) => Some(t),
            NodeBody::Input(s) => Some(&mut s.edit),
            NodeBody::View(_) | NodeBody::Image(_) => None,
        }
    }

    fn scroll_state(&self) -> Option<&ScrollState> {
        match self {
            NodeBody::View(s) => Some(s),
            NodeBody::Input(s) => Some(&s.scroll),
            NodeBody::Text(_) | NodeBody::Image(_) => None,
        }
    }

    fn scroll_state_mut(&mut self) -> Option<&mut ScrollState> {
        match self {
            NodeBody::View(s) => Some(s),
            NodeBody::Input(s) => Some(&mut s.scroll),
            NodeBody::Text(_) | NodeBody::Image(_) => None,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct UiNode {
    pub(crate) style_boundary: Option<Arc<()>>,
    pub(crate) parent: Option<NodeId>,
    pub(crate) children: Vec<NodeId>,
    pub(crate) body: NodeBody,
    pub(crate) class_base: Vec<StyleDecl>,
    pub(crate) variant_rules: Vec<CompiledVariantRule>,
    pub(crate) inline_decls: Vec<StyleDecl>,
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
    pub(crate) events: BTreeMap<EventKind, HandlerId>,
}

impl UiNode {
    pub(crate) fn new(kind: NodeKind) -> Self {
        Self {
            style_boundary: None,
            parent: None,
            children: Vec::new(),
            body: NodeBody::new(kind),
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
            events: BTreeMap::new(),
        }
    }

    pub(crate) fn kind(&self) -> NodeKind {
        self.body.kind()
    }

    pub(crate) fn is_kind(&self, kind: NodeKind) -> bool {
        self.body.kind() == kind
    }

    pub(crate) fn has_hover_variant(&self) -> bool {
        self.has_condition(|c| matches!(c, StyleCondition::Hover))
    }

    pub(crate) fn has_active_variant(&self) -> bool {
        self.has_condition(|c| matches!(c, StyleCondition::Active))
    }

    fn has_condition(&self, predicate: impl Fn(&StyleCondition) -> bool) -> bool {
        self.variant_rules.iter().any(|r| r.conditions.iter().any(&predicate))
    }

    pub(crate) fn accepts_hover(&self) -> bool {
        self.has_hover_variant() || self.is_group || self.events.contains_key(&EventKind::Click)
    }

    pub(crate) fn accepts_active(&self) -> bool {
        self.has_active_variant() || self.is_group || self.events.contains_key(&EventKind::Click)
    }

    pub(crate) fn set_inline_decl(&mut self, decl: StyleDecl) {
        if let Some(slot) = self.inline_decls.iter_mut().find(|d| d.key == decl.key) {
            *slot = decl;
        } else {
            self.inline_decls.push(decl);
        }
    }

    pub(crate) fn text(&self) -> Option<&str> {
        self.body.text_body().and_then(|t| t.text.as_deref())
    }

    pub(crate) fn text_arc(&self) -> Option<Arc<str>> {
        self.body.text_body().and_then(|t| t.text.clone())
    }

    pub(crate) fn input(&self) -> Option<&InputState> {
        match &self.body {
            NodeBody::Input(s) => Some(s),
            _ => None,
        }
    }

    pub(crate) fn input_mut(&mut self) -> Option<&mut InputState> {
        match &mut self.body {
            NodeBody::Input(s) => Some(s),
            _ => None,
        }
    }

    pub(crate) fn text_body(&self) -> Option<&TextBody> {
        self.body.text_body()
    }

    pub(crate) fn text_body_mut(&mut self) -> Option<&mut TextBody> {
        self.body.text_body_mut()
    }

    pub(crate) fn scroll_y(&self) -> f32 {
        self.body.scroll_state().map_or(0.0, |s| s.scroll_y)
    }

    pub(crate) fn set_scroll_y(&mut self, value: f32) -> bool {
        let Some(state) = self.body.scroll_state_mut() else {
            return false;
        };
        if (state.scroll_y - value).abs() <= 0.01 {
            return false;
        }
        state.scroll_y = value;
        true
    }

    pub(crate) fn is_multiline(&self) -> bool {
        matches!(&self.body, NodeBody::Input(s) if s.multiline)
    }

    pub(crate) fn set_text(&mut self, text: &str) -> bool {
        let Some(body) = self.body.text_body_mut() else {
            return false;
        };
        if !body.set_text(text) {
            return false;
        }
        if let NodeBody::Input(state) = &mut self.body {
            state.undo_stack.clear();
            state.redo_stack.clear();
        }
        true
    }

    pub(crate) fn set_placeholder(&mut self, text: &str) -> bool {
        let NodeBody::Input(state) = &mut self.body else {
            return false;
        };
        if state.placeholder.as_deref() == Some(text) {
            return false;
        }
        state.placeholder = Some(text.to_string());
        true
    }

    pub(crate) fn set_src(&mut self, src: &str) -> bool {
        let NodeBody::Image(current) = &mut self.body else {
            return false;
        };
        if current.as_deref() == Some(src) {
            return false;
        }
        *current = Some(Arc::from(src));
        true
    }

    pub(crate) fn set_multiline(&mut self, multiline: bool) -> bool {
        let NodeBody::Input(state) = &mut self.body else {
            return false;
        };
        if state.multiline == multiline {
            return false;
        }
        state.multiline = multiline;
        true
    }

    pub(crate) fn set_auto_scroll(&mut self, enabled: bool) -> bool {
        let Some(s) = self.body.scroll_state_mut() else {
            return false;
        };
        if s.auto_scroll == enabled {
            return false;
        }
        s.auto_scroll = enabled;
        s.stick_to_bottom = enabled;
        true
    }

    pub(crate) fn set_stick_to_bottom(&mut self, stick: bool) {
        if let Some(s) = self.body.scroll_state_mut() {
            s.stick_to_bottom = stick;
        }
    }

    pub(crate) fn auto_scroll(&self) -> bool {
        self.body.scroll_state().is_some_and(|s| s.auto_scroll)
    }

    pub(crate) fn stick_to_bottom(&self) -> bool {
        self.body.scroll_state().is_some_and(|s| s.stick_to_bottom)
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
        if self.style.layout.scroll_stick == ScrollStick::Bottom && !self.auto_scroll() {
            self.set_auto_scroll(true);
        }
    }

    pub(crate) fn selection_range(&self) -> Option<(usize, usize)> {
        self.body.text_body()?.selection_range()
    }

    pub(crate) fn set_caret(&mut self, next: usize) -> bool {
        self.body.text_body_mut().is_some_and(|t| t.set_caret(next))
    }

    pub(crate) fn place_caret(&mut self, offset: usize) {
        if let Some(t) = self.body.text_body_mut() {
            t.place_caret(offset);
        }
    }

    pub(crate) fn clear_selection(&mut self) -> bool {
        self.body.text_body_mut().is_some_and(TextBody::clear_selection)
    }

    pub(crate) fn drain_selection(&mut self) -> Option<String> {
        self.body.text_body_mut()?.drain_selection()
    }

    pub(crate) fn snapshot(&self) -> Option<TextSnapshot> {
        let state = self.input()?;
        Some(TextSnapshot { text: state.edit.text.clone(), caret: state.edit.caret })
    }

    pub(crate) fn record_undo(&mut self) {
        let Some(snapshot) = self.snapshot() else {
            return;
        };
        let Some(state) = self.input_mut() else {
            return;
        };
        push_bounded(&mut state.undo_stack, snapshot);
        state.redo_stack.clear();
    }

    fn restore_snapshot(&mut self, snapshot: TextSnapshot) {
        let Some(state) = self.input_mut() else {
            return;
        };
        let TextSnapshot { text, caret } = snapshot;
        state.edit.caret = text.as_deref().map_or(0, |value| clamp_caret(value, caret));
        state.edit.text = text;
        state.edit.selection_anchor = None;
        state.composing = None;
    }

    pub(crate) fn undo(&mut self) -> bool {
        self.step_history(true)
    }

    pub(crate) fn redo(&mut self) -> bool {
        self.step_history(false)
    }

    fn step_history(&mut self, undo: bool) -> bool {
        let Some(state) = self.input_mut() else {
            return false;
        };
        let stack = if undo { &mut state.undo_stack } else { &mut state.redo_stack };
        let Some(prev) = stack.pop_back() else {
            return false;
        };
        let current = self.snapshot().expect("input snapshot");
        let state = self.input_mut().expect("input state");
        let target = if undo { &mut state.redo_stack } else { &mut state.undo_stack };
        push_bounded(target, current);
        self.restore_snapshot(prev);
        true
    }

    pub(crate) fn to_node_snapshot(&self, id: NodeId) -> NodeSnapshot {
        let (text, placeholder, src, multiline) = match &self.body {
            NodeBody::View(_) => (None, None, None, false),
            NodeBody::Text(t) => (t.text.as_deref().map(str::to_string), None, None, false),
            NodeBody::Input(s) => {
                (s.edit.text.as_deref().map(str::to_string), s.placeholder.clone(), None, s.multiline)
            }
            NodeBody::Image(src) => (None, None, src.as_ref().map(|s| s.to_string()), false),
        };
        NodeSnapshot {
            id,
            kind: self.kind(),
            parent: self.parent,
            children: self.children.clone(),
            style: self.style.clone(),
            text,
            placeholder,
            src,
            multiline,
            scroll_y: self.scroll_y(),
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

pub(crate) fn ancestor_chain<'a>(
    nodes: &'a BTreeMap<NodeId, UiNode>,
    start: Option<NodeId>,
) -> impl Iterator<Item = (NodeId, &'a UiNode)> + 'a {
    let mut cur = start;
    std::iter::from_fn(move || {
        let id = cur?;
        let node = nodes.get(&id)?;
        cur = node.parent;
        Some((id, node))
    })
}

fn push_bounded(stack: &mut VecDeque<TextSnapshot>, snapshot: TextSnapshot) {
    if stack.len() >= MAX_UNDO_DEPTH {
        stack.pop_front();
    }
    stack.push_back(snapshot);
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
