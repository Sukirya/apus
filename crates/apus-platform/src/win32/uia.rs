use super::{WindowEvent, WindowHandle};
use std::cell::Cell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::{offset_of, ManuallyDrop};
use std::ptr::null_mut;
use std::sync::{Arc, Mutex, RwLock, Weak};
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
use windows_sys::Win32::System::Com::SAFEARRAY;
use windows_sys::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayDestroy, SafeArrayPutElement};
use windows_sys::Win32::System::Variant::*;
use windows_sys::Win32::UI::Accessibility::*;
use windows_sys::Win32::UI::Accessibility::{
    NavigateDirection_FirstChild as NAVIGATE_DIRECTION_FIRST_CHILD,
    NavigateDirection_LastChild as NAVIGATE_DIRECTION_LAST_CHILD,
    NavigateDirection_NextSibling as NAVIGATE_DIRECTION_NEXT_SIBLING,
    NavigateDirection_Parent as NAVIGATE_DIRECTION_PARENT,
    NavigateDirection_PreviousSibling as NAVIGATE_DIRECTION_PREVIOUS_SIBLING,
    UIA_AriaRolePropertyId as UIA_ARIA_ROLE_PROPERTY_ID, UIA_ControlTypePropertyId as UIA_CONTROL_TYPE_PROPERTY_ID,
    UIA_ExpandCollapseExpandCollapseStatePropertyId as UIA_EXPAND_COLLAPSE_EXPAND_COLLAPSE_STATE_PROPERTY_ID,
    UIA_ExpandCollapsePatternId as UIA_EXPAND_COLLAPSE_PATTERN_ID,
    UIA_FrameworkIdPropertyId as UIA_FRAMEWORK_ID_PROPERTY_ID,
    UIA_HasKeyboardFocusPropertyId as UIA_HAS_KEYBOARD_FOCUS_PROPERTY_ID, UIA_InvokePatternId as UIA_INVOKE_PATTERN_ID,
    UIA_IsContentElementPropertyId as UIA_IS_CONTENT_ELEMENT_PROPERTY_ID,
    UIA_IsControlElementPropertyId as UIA_IS_CONTROL_ELEMENT_PROPERTY_ID,
    UIA_IsEnabledPropertyId as UIA_IS_ENABLED_PROPERTY_ID,
    UIA_IsKeyboardFocusablePropertyId as UIA_IS_KEYBOARD_FOCUSABLE_PROPERTY_ID,
    UIA_IsRequiredForFormPropertyId as UIA_IS_REQUIRED_FOR_FORM_PROPERTY_ID,
    UIA_NamePropertyId as UIA_NAME_PROPERTY_ID,
    UIA_SelectionItemIsSelectedPropertyId as UIA_SELECTION_ITEM_IS_SELECTED_PROPERTY_ID,
    UIA_SelectionItemPatternId as UIA_SELECTION_ITEM_PATTERN_ID, UIA_TogglePatternId as UIA_TOGGLE_PATTERN_ID,
    UIA_ToggleToggleStatePropertyId as UIA_TOGGLE_TOGGLE_STATE_PROPERTY_ID,
    UIA_ValueIsReadOnlyPropertyId as UIA_VALUE_IS_READ_ONLY_PROPERTY_ID,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

#[cfg(test)]
mod tests;

pub(super) const ACTION_MESSAGE: u32 = WM_APP + 2;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccessibleAction {
    Focus,
    Invoke,
    Toggle,
    Select,
    Expand,
    Collapse,
}

#[derive(Default, Debug, PartialEq)]
pub struct AccessibleNode {
    pub id: u32,
    pub parent: Option<u32>,
    pub role: String,
    pub name: String,
    pub bounds: [i32; 4],
    pub disabled: bool,
    pub focused: bool,
    pub focusable: bool,
    pub clickable: bool,
    pub checked: Option<bool>,
    pub mixed: bool,
    pub selected: Option<bool>,
    pub expanded: Option<bool>,
    pub read_only: bool,
    pub required: bool,
}
impl AccessibleNode {
    fn control_type(&self) -> i32 {
        match self.role.as_str() {
            "button" => UIA_ButtonControlTypeId,
            "checkbox" | "switch" => UIA_CheckBoxControlTypeId,
            "radio" => UIA_RadioButtonControlTypeId,
            "textbox" | "searchbox" => UIA_EditControlTypeId,
            "link" => UIA_HyperlinkControlTypeId,
            "img" => UIA_ImageControlTypeId,
            "text" | "heading" => UIA_TextControlTypeId,
            "listbox" | "list" => UIA_ListControlTypeId,
            "option" | "listitem" => UIA_ListItemControlTypeId,
            "combobox" => UIA_ComboBoxControlTypeId,
            "menu" => UIA_MenuControlTypeId,
            "menubar" => UIA_MenuBarControlTypeId,
            "menuitem" | "menuitemcheckbox" | "menuitemradio" => UIA_MenuItemControlTypeId,
            "tab" => UIA_TabItemControlTypeId,
            "tablist" => UIA_TabControlTypeId,
            "tabpanel" | "region" => UIA_PaneControlTypeId,
            "dialog" | "alertdialog" => UIA_WindowControlTypeId,
            "tooltip" => UIA_ToolTipControlTypeId,
            "progressbar" => UIA_ProgressBarControlTypeId,
            "slider" => UIA_SliderControlTypeId,
            "separator" => UIA_SeparatorControlTypeId,
            "toolbar" => UIA_ToolBarControlTypeId,
            "tree" => UIA_TreeControlTypeId,
            "treeitem" => UIA_TreeItemControlTypeId,
            "status" => UIA_StatusBarControlTypeId,
            "window" => UIA_WindowControlTypeId,
            _ => UIA_GroupControlTypeId,
        }
    }
    fn toggle_state(&self) -> Option<i32> {
        if self.mixed {
            Some(ToggleState_Indeterminate)
        } else {
            self.checked.map(i32::from)
        }
    }
    fn supports(&self, a: AccessibleAction) -> bool {
        use AccessibleAction::*;
        if a == Focus {
            return self.focusable;
        }
        self.clickable
            && match a {
                Invoke => true,
                Toggle => self.toggle_state().is_some(),
                Select => self.selected.is_some(),
                Expand | Collapse => self.expanded.is_some(),
                Focus => false,
            }
    }
}
type Key = Option<u32>;
struct Entry {
    data: AccessibleNode,
    sibling_index: usize,
    children: Vec<u32>,
    provider: Arc<Provider>,
}
#[derive(Default)]
struct Snapshot {
    nodes: HashMap<Key, Entry>,
    order: Vec<u32>,
    focus: Key,
}
struct Pending {
    provider: Weak<Provider>,
    action: AccessibleAction,
}
struct Shared {
    hwnd: isize,
    current: RwLock<Arc<Snapshot>>,
    pending: Mutex<HashMap<usize, Pending>>,
}
pub(super) struct Automation {
    shared: Arc<Shared>,
    active: Cell<bool>,
}
impl Automation {
    pub(super) fn new(hwnd: HWND) -> Self {
        let shared = Arc::new(Shared { hwnd: hwnd as isize, current: RwLock::default(), pending: Mutex::default() });
        let mut initial = Snapshot::default();
        initial.nodes.insert(
            None,
            Entry {
                data: AccessibleNode { role: "window".into(), ..Default::default() },
                sibling_index: 0,
                children: vec![],
                provider: Provider::new(&shared, None),
            },
        );
        *shared.current.write().unwrap() = Arc::new(initial);
        Self { shared, active: Cell::new(false) }
    }
    pub(super) fn activate(&self) -> bool {
        !self.active.replace(true)
    }
    pub(super) fn respond(&self, w: WPARAM, l: LPARAM) -> LRESULT {
        let snapshot = self.shared.current.read().unwrap().clone();
        let Some(root) = snapshot.nodes.get(&None) else { return 0 };
        // SAFETY: root is retained throughout the call. UIA AddRefs any stored interface.
        unsafe { UiaReturnRawElementProvider(self.shared.hwnd as HWND, w, l, root.provider.simple_ptr()) }
    }
    pub(super) fn disconnect(&self) {
        let old = std::mem::take(&mut *self.shared.current.write().unwrap());
        if self.active.get() {
            // SAFETY: Invalidate retained clients before the HWND can be recycled.
            unsafe {
                UiaReturnRawElementProvider(self.shared.hwnd as HWND, 0, 0, null_mut());
            }
        }
        drop(old);
    }
    pub(super) fn take_action(&self, token: usize) -> Option<WindowEvent> {
        let pending = self.shared.pending.lock().ok()?.remove(&token)?;
        let provider = pending.provider.upgrade()?;
        let snapshot = self.shared.current.read().ok()?;
        let entry = snapshot.nodes.get(&provider.key)?;
        if !Arc::ptr_eq(&entry.provider, &provider) {
            return None;
        }
        let node = &entry.data;
        if pending.action == AccessibleAction::Focus && node.focused {
            return None;
        }
        (!node.disabled && node.supports(pending.action))
            .then_some(WindowEvent::AccessibilityAction { id: provider.key?, action: pending.action })
    }
}
impl WindowHandle {
    pub fn accessibility_active(&self) -> bool {
        self.automation.active.get()
    }
    pub fn update_accessibility(&self, nodes: Vec<AccessibleNode>) {
        let shared = &self.automation.shared;
        let old = shared.current.read().unwrap().clone();
        let Some(root) = old.nodes.get(&None) else { return };
        let size = self.physical_size();
        let bounds = [0, 0, size.width as i32, size.height as i32];
        if root.data.bounds == bounds
            && old.order.len() == nodes.len()
            && old.order.iter().zip(&nodes).all(|(&id, data)| id == data.id && old.nodes[&Some(id)].data == *data)
        {
            return;
        }
        let mut next = Snapshot::default();
        next.nodes.insert(
            None,
            Entry {
                data: AccessibleNode { role: "window".into(), bounds, ..Default::default() },
                sibling_index: 0,
                children: vec![],
                provider: root.provider.clone(),
            },
        );
        for data in nodes {
            let key = Some(data.id);
            if next.nodes.contains_key(&key) {
                continue;
            }
            let Some(parent) = next.nodes.get_mut(&data.parent) else { continue };
            let sibling_index = parent.children.len();
            parent.children.push(data.id);
            if data.focused {
                next.focus = key;
            }
            next.order.push(data.id);
            let provider =
                old.nodes.get(&key).map(|e| e.provider.clone()).unwrap_or_else(|| Provider::new(shared, key));
            next.nodes.insert(key, Entry { data, sibling_index, children: vec![], provider });
        }
        let next = Arc::new(next);
        *shared.current.write().unwrap() = next.clone();
        // SAFETY: publish before notifying; no locks held across reentrant UIA calls.
        unsafe {
            if UiaClientsAreListening() == 0 {
                return;
            }
            if old.order != next.order
                || next.nodes.iter().any(|(k, e)| old.nodes.get(k).is_none_or(|v| v.data.parent != e.data.parent))
            {
                UiaRaiseStructureChangedEvent(
                    root.provider.simple_ptr(),
                    StructureChangeType_ChildrenInvalidated,
                    null_mut(),
                    0,
                );
            }
            if old.focus != next.focus {
                if let Some(entry) = next.nodes.get(&next.focus) {
                    UiaRaiseAutomationEvent(entry.provider.simple_ptr(), UIA_AutomationFocusChangedEventId);
                }
            }
            for (key, e) in &next.nodes {
                let Some(prev) = old.nodes.get(key) else { continue };
                if prev.data == e.data {
                    continue;
                }
                for prop in [
                    UIA_NamePropertyId,
                    UIA_IsEnabledPropertyId,
                    UIA_ToggleToggleStatePropertyId,
                    UIA_SelectionItemIsSelectedPropertyId,
                    UIA_ExpandCollapseExpandCollapseStatePropertyId,
                ] {
                    let before = property(&prev.data, prop);
                    let after = property(&e.data, prop);
                    if before != after {
                        let mut a = before.variant();
                        let mut b = after.variant();
                        UiaRaiseAutomationPropertyChangedEvent(e.provider.simple_ptr(), prop, a, b);
                        VariantClear(&mut a);
                        VariantClear(&mut b);
                    }
                }
            }
        }
    }
}
#[derive(PartialEq)]
enum Value<'a> {
    Empty,
    Bool(bool),
    Number(i32),
    Text(&'a str),
}
impl Value<'_> {
    fn variant(&self) -> VARIANT {
        // SAFETY: Zero is VT_EMPTY. The tag always matches the initialized union member.
        unsafe {
            let mut v: VARIANT = std::mem::zeroed();
            let inner = &mut v.Anonymous.Anonymous;
            match self {
                Self::Empty => {}
                Self::Bool(b) => {
                    inner.vt = VT_BOOL;
                    inner.Anonymous.boolVal = if *b { -1 } else { 0 };
                }
                Self::Number(n) => {
                    inner.vt = VT_I4;
                    inner.Anonymous.lVal = *n;
                }
                Self::Text(s) => {
                    let wide = super::to_wide(s);
                    inner.vt = VT_BSTR;
                    inner.Anonymous.bstrVal = SysAllocString(wide.as_ptr());
                }
            }
            v
        }
    }
}
fn property(n: &AccessibleNode, id: i32) -> Value<'_> {
    use Value::*;
    match id {
        UIA_NAME_PROPERTY_ID => Text(&n.name),
        UIA_ARIA_ROLE_PROPERTY_ID => Text(&n.role),
        UIA_FRAMEWORK_ID_PROPERTY_ID => Text("Apus"),
        UIA_CONTROL_TYPE_PROPERTY_ID => Number(n.control_type()),
        UIA_IS_ENABLED_PROPERTY_ID => Bool(!n.disabled),
        UIA_IS_KEYBOARD_FOCUSABLE_PROPERTY_ID => Bool(n.focusable && !n.disabled),
        UIA_HAS_KEYBOARD_FOCUS_PROPERTY_ID => Bool(n.focused),
        UIA_IS_CONTROL_ELEMENT_PROPERTY_ID | UIA_IS_CONTENT_ELEMENT_PROPERTY_ID => Bool(true),
        UIA_IS_REQUIRED_FOR_FORM_PROPERTY_ID => Bool(n.required),
        UIA_VALUE_IS_READ_ONLY_PROPERTY_ID => Bool(n.read_only),
        UIA_TOGGLE_TOGGLE_STATE_PROPERTY_ID => n.toggle_state().map_or(Empty, Number),
        UIA_SELECTION_ITEM_IS_SELECTED_PROPERTY_ID => n.selected.map_or(Empty, Bool),
        UIA_EXPAND_COLLAPSE_EXPAND_COLLAPSE_STATE_PROPERTY_ID => n.expanded.map_or(Empty, |b| Number(i32::from(b))),
        _ => Empty,
    }
}

type Ptr = *mut c_void;
type Out = *mut Ptr;
type Hr = i32;
const GONE: Hr = UIA_E_ELEMENTNOTAVAILABLE as i32;
const INVALID: Hr = UIA_E_INVALIDOPERATION as i32;
type Command = unsafe extern "system" fn(Ptr) -> Hr;
type GetInt = unsafe extern "system" fn(Ptr, *mut i32) -> Hr;
type GetObject = unsafe extern "system" fn(Ptr, Out) -> Hr;
#[repr(C)]
struct Unknown {
    query: unsafe extern "system" fn(Ptr, *const GUID, Out) -> Hr,
    add: unsafe extern "system" fn(Ptr) -> u32,
    release: unsafe extern "system" fn(Ptr) -> u32,
}
#[repr(C)]
struct Simple {
    base: Unknown,
    options: GetInt,
    pattern: unsafe extern "system" fn(Ptr, i32, Out) -> Hr,
    property: unsafe extern "system" fn(Ptr, i32, *mut VARIANT) -> Hr,
    host: GetObject,
}
#[repr(C)]
struct Fragment {
    base: Unknown,
    navigate: unsafe extern "system" fn(Ptr, i32, Out) -> Hr,
    runtime: unsafe extern "system" fn(Ptr, *mut *mut SAFEARRAY) -> Hr,
    bounds: unsafe extern "system" fn(Ptr, *mut UiaRect) -> Hr,
    embedded: unsafe extern "system" fn(Ptr, *mut *mut SAFEARRAY) -> Hr,
    focus: Command,
    root: GetObject,
}
#[repr(C)]
struct Root {
    base: Unknown,
    point: unsafe extern "system" fn(Ptr, f64, f64, Out) -> Hr,
    focus: GetObject,
}
#[repr(C)]
struct Invoke {
    base: Unknown,
    invoke: Command,
}
#[repr(C)]
struct Toggle {
    base: Unknown,
    toggle: Command,
    state: GetInt,
}
#[repr(C)]
struct Expand {
    base: Unknown,
    expand: Command,
    collapse: Command,
    state: GetInt,
}
#[repr(C)]
struct Selection {
    base: Unknown,
    select: Command,
    add: Command,
    remove: Command,
    selected: GetInt,
    container: GetObject,
}
#[repr(C)]
struct Provider {
    simple: &'static Simple,
    fragment: &'static Fragment,
    root: &'static Root,
    invoke: &'static Invoke,
    toggle: &'static Toggle,
    expand: &'static Expand,
    selection: &'static Selection,
    shared: Weak<Shared>,
    key: Key,
    runtime_id: u32,
}
const SIMPLE: usize = offset_of!(Provider, simple);
const FRAGMENT: usize = offset_of!(Provider, fragment);
const ROOT: usize = offset_of!(Provider, root);
const INVOKE: usize = offset_of!(Provider, invoke);
const TOGGLE: usize = offset_of!(Provider, toggle);
const EXPAND: usize = offset_of!(Provider, expand);
const SELECT: usize = offset_of!(Provider, selection);

impl Provider {
    fn new(shared: &Arc<Shared>, key: Key) -> Arc<Self> {
        static NEXT_ID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
        Arc::new(Self {
            simple: &Simple { base: const { unknown::<SIMPLE>() }, options, pattern, property: get_property, host },
            fragment: &Fragment {
                base: const { unknown::<FRAGMENT>() },
                navigate,
                runtime,
                bounds,
                embedded,
                focus: set_focus,
                root: get_root,
            },
            root: &Root { base: const { unknown::<ROOT>() }, point, focus: get_focus },
            invoke: &Invoke { base: const { unknown::<INVOKE>() }, invoke },
            toggle: &Toggle { base: const { unknown::<TOGGLE>() }, toggle, state: toggle_state },
            expand: &Expand { base: const { unknown::<EXPAND>() }, expand, collapse, state: expanded },
            selection: &Selection {
                base: const { unknown::<SELECT>() },
                select,
                add: select,
                remove,
                selected,
                container,
            },
            shared: Arc::downgrade(shared),
            runtime_id: NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            key,
        })
    }
    fn simple_ptr(&self) -> Ptr {
        std::ptr::from_ref(self).cast_mut().cast()
    }
    fn snapshot(&self) -> Option<Arc<Snapshot>> {
        let shared = self.shared.upgrade()?;
        let s = shared.current.read().ok()?.clone();
        std::ptr::eq(self, s.nodes.get(&self.key)?.provider.as_ref()).then_some(s)
    }
    fn queue(&self, action: AccessibleAction) -> Hr {
        let Some(shared) = self.shared.upgrade() else { return GONE };
        let Some(s) = self.snapshot() else { return GONE };
        let e = &s.nodes[&self.key];
        let n = &e.data;
        if n.disabled {
            return UIA_E_ELEMENTNOTENABLED as Hr;
        }
        if !n.supports(action) {
            return INVALID;
        }
        if matches!(
            (action, n.expanded),
            (AccessibleAction::Expand, Some(true)) | (AccessibleAction::Collapse, Some(false))
        ) || action == AccessibleAction::Select && n.selected == Some(true)
        {
            return S_OK;
        }
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);
        let token = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let Ok(mut pending) = shared.pending.lock() else { return E_FAIL };
        if pending.len() >= 256 {
            return E_FAIL;
        }
        pending.insert(token, Pending { provider: Arc::downgrade(&e.provider), action });
        // SAFETY: Post only a token. Never pass a pointer through a window message.
        if unsafe { PostMessageW(shared.hwnd as HWND, ACTION_MESSAGE, token, 0) } == 0 {
            pending.remove(&token);
            return GONE;
        }
        S_OK
    }
}
// SAFETY: UIA supplies a live COM interface and writable
// [out] pointers per UIAutomationCore.h. OFFSET is the field used for that vtable.
unsafe fn provider<'a, const OFFSET: usize>(p: Ptr) -> &'a Provider {
    &*p.byte_sub(OFFSET).cast::<Provider>()
}
const fn unknown<const O: usize>() -> Unknown {
    Unknown { query: query::<O>, add: add::<O>, release: release::<O> }
}
unsafe extern "system" fn add<const O: usize>(p: Ptr) -> u32 {
    let a = ManuallyDrop::new(Arc::from_raw(p.byte_sub(O).cast::<Provider>()));
    Arc::increment_strong_count(Arc::as_ptr(&a));
    Arc::strong_count(&a) as u32
}
unsafe extern "system" fn release<const O: usize>(p: Ptr) -> u32 {
    let a = Arc::from_raw(p.byte_sub(O).cast::<Provider>());
    (Arc::strong_count(&a) - 1) as u32
}
unsafe fn give(n: &Provider, offset: usize, out: Out) -> Hr {
    let ptr = n.simple_ptr();
    add::<SIMPLE>(ptr);
    *out = ptr.byte_add(offset);
    S_OK
}
unsafe extern "system" fn query<const O: usize>(p: Ptr, iid: *const GUID, out: Out) -> Hr {
    if out.is_null() || iid.is_null() {
        return E_POINTER;
    }
    *out = null_mut();
    let n = provider::<O>(p);
    let g = &*iid;
    let id = ((g.data1 as u128) << 96)
        | ((g.data2 as u128) << 80)
        | ((g.data3 as u128) << 64)
        | u64::from_be_bytes(g.data4) as u128;
    let offset = match id {
        0x00000000_0000_0000_c000_000000000046 | 0xd6dd68d1_86fd_4332_8666_9abedea2d24c => SIMPLE,
        0xf7063da8_8359_439c_9297_bbc5299a7d87 => FRAGMENT,
        0x620ce2a5_ab8f_40a9_86cb_de3c75599b58 if n.key.is_none() => ROOT,
        0x54fcb24b_e18e_47a2_b4d3_eccbe77599a2 => INVOKE,
        0x56d00bd0_c4f4_433c_a836_1a52a57e0892 => TOGGLE,
        0xd847d3a5_cab0_4a98_8c32_ecb45c59ad24 => EXPAND,
        0x2acad808_b2d4_452d_a407_91ff1ad167b2 => SELECT,
        _ => return E_NOINTERFACE,
    };
    give(n, offset, out)
}
unsafe extern "system" fn options(_: Ptr, out: *mut i32) -> Hr {
    *out = ProviderOptions_ServerSideProvider;
    S_OK
}
unsafe extern "system" fn pattern(p: Ptr, id: i32, out: Out) -> Hr {
    *out = null_mut();
    let n = provider::<SIMPLE>(p);
    let Some(s) = n.snapshot() else { return GONE };
    let (action, offset) = match id {
        UIA_INVOKE_PATTERN_ID => (AccessibleAction::Invoke, INVOKE),
        UIA_TOGGLE_PATTERN_ID => (AccessibleAction::Toggle, TOGGLE),
        UIA_EXPAND_COLLAPSE_PATTERN_ID => (AccessibleAction::Expand, EXPAND),
        UIA_SELECTION_ITEM_PATTERN_ID => (AccessibleAction::Select, SELECT),
        _ => return S_OK,
    };
    if s.nodes[&n.key].data.supports(action) {
        give(n, offset, out);
    }
    S_OK
}
unsafe extern "system" fn get_property(p: Ptr, id: i32, out: *mut VARIANT) -> Hr {
    *out = std::mem::zeroed();
    let n = provider::<SIMPLE>(p);
    let Some(s) = n.snapshot() else { return GONE };
    if let Some(key) = n.key {
        *out = if id == UIA_AutomationIdPropertyId {
            Value::Text(&format!("apus-{key}")).variant()
        } else {
            property(&s.nodes[&n.key].data, id).variant()
        };
    } else if id == UIA_FrameworkIdPropertyId {
        *out = Value::Text("Apus").variant();
    }
    S_OK
}
unsafe extern "system" fn host(p: Ptr, out: Out) -> Hr {
    *out = null_mut();
    let n = provider::<SIMPLE>(p);
    if n.key.is_some() {
        return S_OK;
    }
    let Some(shared) = n.shared.upgrade() else { return GONE };
    if n.snapshot().is_none() {
        return GONE;
    }
    UiaHostProviderFromHwnd(shared.hwnd as HWND, out)
}
unsafe extern "system" fn navigate(p: Ptr, dir: i32, out: Out) -> Hr {
    *out = null_mut();
    let n = provider::<FRAGMENT>(p);
    let Some(s) = n.snapshot() else { return GONE };
    let e = &s.nodes[&n.key];
    let dest = match dir {
        NAVIGATE_DIRECTION_PARENT => n.key.map(|_| e.data.parent),
        NAVIGATE_DIRECTION_FIRST_CHILD => e.children.first().copied().map(Some),
        NAVIGATE_DIRECTION_LAST_CHILD => e.children.last().copied().map(Some),
        NAVIGATE_DIRECTION_PREVIOUS_SIBLING | NAVIGATE_DIRECTION_NEXT_SIBLING if n.key.is_some() => {
            let siblings = &s.nodes[&e.data.parent].children;
            e.sibling_index
                .checked_add_signed(if dir == NAVIGATE_DIRECTION_PREVIOUS_SIBLING { -1 } else { 1 })
                .and_then(|i| siblings.get(i))
                .copied()
                .map(Some)
        }
        _ => None,
    };
    if let Some(key) = dest {
        give(&s.nodes[&key].provider, FRAGMENT, out);
    }
    S_OK
}
unsafe extern "system" fn runtime(p: Ptr, out: *mut *mut SAFEARRAY) -> Hr {
    *out = null_mut();
    let n = provider::<FRAGMENT>(p);
    if n.key.is_none() {
        return S_OK;
    }
    let id = n.runtime_id;
    let a = SafeArrayCreateVector(VT_I4, 0, 2);
    if a.is_null() {
        return E_OUTOFMEMORY;
    }
    for (i, value) in [UiaAppendRuntimeId, id].iter().enumerate() {
        let hr = SafeArrayPutElement(a, &(i as i32), std::ptr::from_ref(value).cast());
        if hr < 0 {
            SafeArrayDestroy(a);
            return hr;
        }
    }
    *out = a;
    S_OK
}
unsafe fn origin(n: &Provider) -> Option<POINT> {
    let mut pt = POINT { x: 0, y: 0 };
    (ClientToScreen(n.shared.upgrade()?.hwnd as HWND, &mut pt) != 0).then_some(pt)
}
unsafe extern "system" fn bounds(p: Ptr, out: *mut UiaRect) -> Hr {
    let n = provider::<FRAGMENT>(p);
    let Some(s) = n.snapshot() else { return GONE };
    let Some(pt) = origin(n) else { return GONE };
    let [x, y, w, h] = s.nodes[&n.key].data.bounds;
    *out = UiaRect { left: pt.x as f64 + x as f64, top: pt.y as f64 + y as f64, width: w as f64, height: h as f64 };
    S_OK
}
unsafe extern "system" fn embedded(_: Ptr, out: *mut *mut SAFEARRAY) -> Hr {
    *out = null_mut();
    S_OK
}
unsafe extern "system" fn get_root(p: Ptr, out: Out) -> Hr {
    *out = null_mut();
    let Some(s) = provider::<FRAGMENT>(p).snapshot() else { return GONE };
    give(&s.nodes[&None].provider, ROOT, out)
}
unsafe extern "system" fn point(p: Ptr, x: f64, y: f64, out: Out) -> Hr {
    *out = null_mut();
    let n = provider::<ROOT>(p);
    let Some(s) = n.snapshot() else { return GONE };
    let Some(pt) = origin(n) else { return GONE };
    let (x, y) = (x - pt.x as f64, y - pt.y as f64);
    for k in s.order.iter().rev().copied().map(Some).chain([None]) {
        let e = &s.nodes[&k];
        let [l, t, w, h] = e.data.bounds.map(f64::from);
        if x >= l && y >= t && x < l + w && y < t + h {
            return give(&e.provider, FRAGMENT, out);
        }
    }
    S_OK
}
unsafe extern "system" fn get_focus(p: Ptr, out: Out) -> Hr {
    *out = null_mut();
    let Some(s) = provider::<ROOT>(p).snapshot() else { return GONE };
    if s.focus.is_some() {
        give(&s.nodes[&s.focus].provider, FRAGMENT, out);
    }
    S_OK
}
unsafe extern "system" fn set_focus(p: Ptr) -> Hr {
    provider::<FRAGMENT>(p).queue(AccessibleAction::Focus)
}
unsafe extern "system" fn invoke(p: Ptr) -> Hr {
    provider::<INVOKE>(p).queue(AccessibleAction::Invoke)
}
unsafe extern "system" fn toggle(p: Ptr) -> Hr {
    provider::<TOGGLE>(p).queue(AccessibleAction::Toggle)
}
unsafe extern "system" fn select(p: Ptr) -> Hr {
    provider::<SELECT>(p).queue(AccessibleAction::Select)
}
unsafe extern "system" fn expand(p: Ptr) -> Hr {
    provider::<EXPAND>(p).queue(AccessibleAction::Expand)
}
unsafe extern "system" fn collapse(p: Ptr) -> Hr {
    provider::<EXPAND>(p).queue(AccessibleAction::Collapse)
}
unsafe extern "system" fn remove(_: Ptr) -> Hr {
    INVALID
}
unsafe extern "system" fn container(p: Ptr, out: Out) -> Hr {
    *out = null_mut();
    let n = provider::<SELECT>(p);
    let Some(s) = n.snapshot() else { return GONE };
    let parent = s.nodes[&n.key].data.parent;
    if parent.is_some() {
        give(&s.nodes[&parent].provider, SIMPLE, out);
    }
    S_OK
}
unsafe extern "system" fn selected(p: Ptr, out: *mut i32) -> Hr {
    let n = provider::<SELECT>(p);
    let Some(s) = n.snapshot() else { return GONE };
    *out = i32::from(s.nodes[&n.key].data.selected == Some(true));
    S_OK
}
unsafe extern "system" fn expanded(p: Ptr, out: *mut i32) -> Hr {
    let n = provider::<EXPAND>(p);
    let Some(s) = n.snapshot() else { return GONE };
    *out = i32::from(s.nodes[&n.key].data.expanded == Some(true));
    S_OK
}
unsafe extern "system" fn toggle_state(p: Ptr, out: *mut i32) -> Hr {
    let n = provider::<TOGGLE>(p);
    let Some(s) = n.snapshot() else { return GONE };
    *out = s.nodes[&n.key].data.toggle_state().unwrap_or_default();
    S_OK
}
