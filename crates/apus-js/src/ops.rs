use apus_runtime::{
    AnchorPlacement, EventKind, HandlerId, NodeId, NodeKind, PortalAnchor, StyleCondition, TreeOp, VariantRule,
};
use rquickjs::{Array, Object};

use crate::get_field;

fn parse_pairs(arr: &Array<'_>, label: &str) -> Result<Vec<(String, String)>, String> {
    let mut pairs = Vec::with_capacity(arr.len());
    for entry in arr.iter::<Array<'_>>() {
        let pair = entry.map_err(|e| format!("{label}: expected [key, value] pair: {e}"))?;
        let key: String = pair.get(0).map_err(|e| format!("{label}[0]: {e}"))?;
        let value: String = pair.get(1).map_err(|e| format!("{label}[1]: {e}"))?;
        pairs.push((key, value));
    }
    Ok(pairs)
}

fn parse_condition(raw: &str) -> Result<StyleCondition, String> {
    match raw {
        "hover" => Ok(StyleCondition::Hover),
        "active" => Ok(StyleCondition::Active),
        "focus" => Ok(StyleCondition::Focus),
        "focus-visible" => Ok(StyleCondition::FocusVisible),
        "disabled" => Ok(StyleCondition::Disabled),
        "group-hover" => Ok(StyleCondition::GroupHover),
        "group-active" => Ok(StyleCondition::GroupActive),
        "group-focus" => Ok(StyleCondition::GroupFocus),
        other => {
            if let Some(rest) = other.strip_prefix("data:") {
                if let Some((k, v)) = rest.split_once('=') {
                    Ok(StyleCondition::DataEquals { key: k.to_string(), value: v.to_string() })
                } else {
                    Ok(StyleCondition::DataPresent(rest.to_string()))
                }
            } else if let Some(rest) = other.strip_prefix("group-data:") {
                if let Some((k, v)) = rest.split_once('=') {
                    Ok(StyleCondition::GroupDataEquals { key: k.to_string(), value: v.to_string() })
                } else {
                    Ok(StyleCondition::GroupDataPresent(rest.to_string()))
                }
            } else {
                Err(format!("unknown style condition `{other}`"))
            }
        }
    }
}

fn parse_variants(arr: &Array<'_>) -> Result<Vec<VariantRule>, String> {
    let mut out = Vec::with_capacity(arr.len());
    for item in arr.iter::<Array<'_>>() {
        let tuple = item.map_err(|e| format!("setClassStyle.variants: expected tuple: {e}"))?;
        let cond_arr: Array<'_> = tuple.get(0).map_err(|e| format!("setClassStyle.variants[0]: {e}"))?;
        let key: String = tuple.get(1).map_err(|e| format!("setClassStyle.variants[1]: {e}"))?;
        let value: String = tuple.get(2).map_err(|e| format!("setClassStyle.variants[2]: {e}"))?;
        let mut conditions = Vec::with_capacity(cond_arr.len());
        for c in cond_arr.iter::<String>() {
            conditions.push(parse_condition(&c.map_err(|e| format!("variant condition: {e}"))?)?);
        }
        out.push(VariantRule { conditions, key, value });
    }
    Ok(out)
}

pub(crate) fn parse_ops_array(arr: &Array<'_>) -> Result<Vec<TreeOp>, String> {
    let mut out = Vec::with_capacity(arr.len());
    for item in arr.iter::<Object<'_>>() {
        let obj = item.map_err(|e| format!("expected op object: {e}"))?;
        let kind: String = obj.get("op").map_err(|e| format!("missing `op` field: {e}"))?;
        let op = match kind.as_str() {
            "create" => {
                let id: u32 = get_field(&obj, "create", "id")?;
                let node_kind: String = get_field(&obj, "create", "kind")?;
                let kind = match node_kind.as_str() {
                    "view" => NodeKind::View,
                    "text" => NodeKind::Text,
                    "input" => NodeKind::Input,
                    "image" => NodeKind::Image,
                    other => return Err(format!("unknown node kind `{other}`")),
                };
                TreeOp::Create { id: NodeId(id), kind }
            }
            "setRoot" => {
                let id: u32 = get_field(&obj, "setRoot", "id")?;
                TreeOp::SetRoot { id: NodeId(id) }
            }
            "appendChild" => {
                let parent: u32 = get_field(&obj, "appendChild", "parent")?;
                let child: u32 = get_field(&obj, "appendChild", "child")?;
                TreeOp::AppendChild { parent: NodeId(parent), child: NodeId(child) }
            }
            "insertChild" => {
                let parent: u32 = get_field(&obj, "insertChild", "parent")?;
                let child: u32 = get_field(&obj, "insertChild", "child")?;
                let index: usize = get_field(&obj, "insertChild", "index")?;
                TreeOp::InsertChild { parent: NodeId(parent), child: NodeId(child), index }
            }
            "remove" => {
                let id: u32 = get_field(&obj, "remove", "id")?;
                TreeOp::Remove { id: NodeId(id) }
            }
            "setStyle" => {
                let id: u32 = get_field(&obj, "setStyle", "id")?;
                let key: String = get_field(&obj, "setStyle", "key")?;
                let value: String = get_field(&obj, "setStyle", "value")?;
                TreeOp::SetStyle { id: NodeId(id), key, value }
            }
            "setInlineStyle" => {
                let id: u32 = get_field(&obj, "setInlineStyle", "id")?;
                let decls_arr: Array<'_> = get_field(&obj, "setInlineStyle", "decls")?;
                TreeOp::SetInlineStyle { id: NodeId(id), decls: parse_pairs(&decls_arr, "setInlineStyle.decls")? }
            }
            "setClassStyle" => {
                let id: u32 = get_field(&obj, "setClassStyle", "id")?;
                let base_arr: Array<'_> = get_field(&obj, "setClassStyle", "base")?;
                let variants_arr: Array<'_> = get_field(&obj, "setClassStyle", "variants")?;
                let is_group: bool = obj.get("isGroup").unwrap_or(false);
                TreeOp::SetClassStyle {
                    id: NodeId(id),
                    base: parse_pairs(&base_arr, "setClassStyle.base")?,
                    variants: parse_variants(&variants_arr)?,
                    is_group,
                }
            }
            "setTokens" => {
                let id: u32 = get_field(&obj, "setTokens", "id")?;
                let tokens_arr: Array<'_> = get_field(&obj, "setTokens", "tokens")?;
                TreeOp::SetTokens { id: NodeId(id), tokens: parse_pairs(&tokens_arr, "setTokens.tokens")? }
            }
            "setData" => {
                let id: u32 = get_field(&obj, "setData", "id")?;
                let key: String = get_field(&obj, "setData", "key")?;
                let value: Option<String> = get_field(&obj, "setData", "value")?;
                TreeOp::SetData { id: NodeId(id), key, value }
            }
            "setDisabled" => {
                let id: u32 = get_field(&obj, "setDisabled", "id")?;
                let disabled: bool = get_field(&obj, "setDisabled", "disabled")?;
                TreeOp::SetDisabled { id: NodeId(id), disabled }
            }
            "setFocusable" => {
                let id: u32 = get_field(&obj, "setFocusable", "id")?;
                let focusable: bool = get_field(&obj, "setFocusable", "focusable")?;
                TreeOp::SetFocusable { id: NodeId(id), focusable }
            }
            "setFocusTrap" => {
                let id: u32 = get_field(&obj, "setFocusTrap", "id")?;
                let enabled: bool = get_field(&obj, "setFocusTrap", "enabled")?;
                let restore_focus: bool = obj.get("restoreFocus").unwrap_or(true);
                TreeOp::SetFocusTrap { id: NodeId(id), enabled, restore_focus }
            }
            "focus" => {
                let id: Option<u32> = get_field(&obj, "focus", "id")?;
                TreeOp::Focus { id: id.map(NodeId) }
            }
            "setPortal" => {
                let id: u32 = get_field(&obj, "setPortal", "id")?;
                let enabled: bool = get_field(&obj, "setPortal", "enabled")?;
                let anchor_opt: Option<Object<'_>> = obj.get("anchor").unwrap_or(None);
                let anchor = match anchor_opt {
                    Some(a) => {
                        let target: u32 = get_field(&a, "setPortal.anchor", "target")?;
                        let placement_raw: String = a.get("placement").unwrap_or_else(|_| "bottom-start".into());
                        let placement = AnchorPlacement::parse(&placement_raw)
                            .ok_or_else(|| format!("unknown anchor placement `{placement_raw}`"))?;
                        let offset: f32 = a.get("offset").unwrap_or(0.0);
                        let flip: bool = a.get("flip").unwrap_or(true);
                        Some(PortalAnchor { target: NodeId(target), placement, offset, flip })
                    }
                    None => None,
                };
                TreeOp::SetPortal { id: NodeId(id), enabled, anchor }
            }
            "setRole" => {
                let id: u32 = get_field(&obj, "setRole", "id")?;
                let role: Option<String> = get_field(&obj, "setRole", "role")?;
                TreeOp::SetRole { id: NodeId(id), role }
            }
            "setAria" => {
                let id: u32 = get_field(&obj, "setAria", "id")?;
                let key: String = get_field(&obj, "setAria", "key")?;
                let value: Option<String> = get_field(&obj, "setAria", "value")?;
                TreeOp::SetAria { id: NodeId(id), key, value }
            }
            "setText" => {
                let id: u32 = get_field(&obj, "setText", "id")?;
                let text: String = get_field(&obj, "setText", "text")?;
                TreeOp::SetText { id: NodeId(id), text }
            }
            "setPlaceholder" => {
                let id: u32 = get_field(&obj, "setPlaceholder", "id")?;
                let text: String = get_field(&obj, "setPlaceholder", "text")?;
                TreeOp::SetPlaceholder { id: NodeId(id), text }
            }
            "setSrc" => {
                let id: u32 = get_field(&obj, "setSrc", "id")?;
                let src: String = get_field(&obj, "setSrc", "src")?;
                TreeOp::SetSrc { id: NodeId(id), src }
            }
            "setMultiline" => {
                let id: u32 = get_field(&obj, "setMultiline", "id")?;
                let multiline: bool = get_field(&obj, "setMultiline", "multiline")?;
                TreeOp::SetMultiline { id: NodeId(id), multiline }
            }
            "setAutoScroll" => {
                let id: u32 = get_field(&obj, "setAutoScroll", "id")?;
                let enabled: bool = get_field(&obj, "setAutoScroll", "enabled")?;
                TreeOp::SetAutoScroll { id: NodeId(id), enabled }
            }
            "setEvent" => {
                let id: u32 = get_field(&obj, "setEvent", "id")?;
                let event: String = get_field(&obj, "setEvent", "event")?;
                let event = match event.as_str() {
                    "click" => EventKind::Click,
                    "input" => EventKind::Input,
                    "submit" => EventKind::Submit,
                    "pointerdown" => EventKind::PointerDown,
                    "pointerdownoutside" => EventKind::PointerDownOutside,
                    "keydown" => EventKind::KeyDown,
                    "focus" => EventKind::Focus,
                    "blur" => EventKind::Blur,
                    "scroll" => EventKind::Scroll,
                    "resize" => EventKind::Resize,
                    other => return Err(format!("unknown event `{other}`")),
                };
                let handler: Option<u32> = get_field(&obj, "setEvent", "handler")?;
                TreeOp::SetEvent { id: NodeId(id), event, handler: handler.map(HandlerId) }
            }
            other => return Err(format!("unknown op `{other}`")),
        };
        out.push(op);
    }
    Ok(out)
}
