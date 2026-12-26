use apus_runtime::{
    AnchorPlacement, EventKind, HandlerId, NodeId, NodeKind, PortalAnchor, StyleCondition, TreeOp, VariantRule,
};
use rquickjs::{Array, Object};

use crate::get_field;

fn parse_pairs(arr: &Array<'_>, label: &str) -> Result<Vec<(String, String)>, String> {
    arr.iter::<Array<'_>>()
        .map(|entry| {
            let pair = entry.map_err(|e| format!("{label}: expected [key, value] pair: {e}"))?;
            let key: String = pair.get(0).map_err(|e| format!("{label}[0]: {e}"))?;
            let value: String = pair.get(1).map_err(|e| format!("{label}[1]: {e}"))?;
            Ok((key, value))
        })
        .collect()
}

fn data_condition<R>(raw: &str, present: fn(String) -> R, equals: fn(String, String) -> R) -> R {
    match raw.split_once('=') {
        Some((k, v)) => equals(k.to_string(), v.to_string()),
        None => present(raw.to_string()),
    }
}

fn parse_condition(raw: &str) -> Result<StyleCondition, String> {
    Ok(match raw {
        "dark" => StyleCondition::Dark,
        other if other.starts_with("min-width:") => {
            StyleCondition::MinWidth(other[10..].parse().map_err(|_| format!("invalid breakpoint `{other}`"))?)
        }
        "hover" => StyleCondition::Hover,
        "active" => StyleCondition::Active,
        "focus" => StyleCondition::Focus,
        "focus-visible" => StyleCondition::FocusVisible,
        "disabled" => StyleCondition::Disabled,
        "group-hover" => StyleCondition::GroupHover,
        "group-active" => StyleCondition::GroupActive,
        "group-focus" => StyleCondition::GroupFocus,
        other if other.starts_with("data:") => {
            let rest = &other[5..];
            data_condition(rest, StyleCondition::DataPresent, |key, value| StyleCondition::DataEquals { key, value })
        }
        other if other.starts_with("group-data:") => {
            let rest = &other[11..];
            data_condition(rest, StyleCondition::GroupDataPresent, |key, value| StyleCondition::GroupDataEquals {
                key,
                value,
            })
        }
        other => return Err(format!("unknown style condition `{other}`")),
    })
}

fn parse_variants(arr: &Array<'_>) -> Result<Vec<VariantRule>, String> {
    arr.iter::<Array<'_>>()
        .map(|item| {
            let tuple = item.map_err(|e| format!("setClassStyle.variants: expected tuple: {e}"))?;
            let cond_arr: Array<'_> = tuple.get(0).map_err(|e| format!("setClassStyle.variants[0]: {e}"))?;
            let key: String = tuple.get(1).map_err(|e| format!("setClassStyle.variants[1]: {e}"))?;
            let value: String = tuple.get(2).map_err(|e| format!("setClassStyle.variants[2]: {e}"))?;
            let conditions = cond_arr
                .iter::<String>()
                .map(|c| parse_condition(&c.map_err(|e| format!("variant condition: {e}"))?))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(VariantRule { conditions, key, value })
        })
        .collect()
}

fn parse_anchor(obj: &Object<'_>) -> Result<Option<PortalAnchor>, String> {
    let Some(a) = obj.get::<_, Option<Object<'_>>>("anchor").unwrap_or(None) else {
        return Ok(None);
    };
    let target: u32 = get_field(&a, "setPortal.anchor", "target")?;
    let placement_raw: String = a.get("placement").unwrap_or_else(|_| "bottom-start".into());
    let placement =
        AnchorPlacement::parse(&placement_raw).ok_or_else(|| format!("unknown anchor placement `{placement_raw}`"))?;
    let offset: f32 = a.get("offset").unwrap_or(0.0);
    let flip: bool = a.get("flip").unwrap_or(true);
    Ok(Some(PortalAnchor { target: NodeId(target), placement, offset, flip }))
}

fn parse_event(kind: &str) -> Result<EventKind, String> {
    EventKind::parse(kind).ok_or_else(|| format!("unknown event `{kind}`"))
}

pub(crate) fn parse_ops_array(arr: &Array<'_>) -> Result<Vec<TreeOp>, String> {
    arr.iter::<Object<'_>>()
        .map(|item| {
            let obj = item.map_err(|e| format!("expected op object: {e}"))?;
            let kind: String = obj.get("op").map_err(|e| format!("missing `op` field: {e}"))?;
            let k = kind.as_str();
            let id = |name: &str| get_field::<u32>(&obj, k, name).map(NodeId);
            let boolean = |name: &str| get_field::<bool>(&obj, k, name);
            let optional_id = |name: &str| get_field::<Option<u32>>(&obj, k, name).map(|v| v.map(NodeId));
            let text = |name: &str| get_field::<String>(&obj, k, name);
            Ok(match k {
                "create" => {
                    let node_kind = text("kind")?;
                    let kind = NodeKind::parse(&node_kind).ok_or_else(|| format!("unknown node kind `{node_kind}`"))?;
                    TreeOp::Create { id: id("id")?, kind }
                }
                "setRoot" => TreeOp::SetRoot { id: id("id")? },
                "appendChild" => TreeOp::AppendChild { parent: id("parent")?, child: id("child")? },
                "insertChild" => TreeOp::InsertChild {
                    parent: id("parent")?,
                    child: id("child")?,
                    index: get_field(&obj, k, "index")?,
                },
                "remove" => TreeOp::Remove { id: id("id")? },
                "setStyle" => TreeOp::SetStyle { id: id("id")?, key: text("key")?, value: text("value")? },
                "setInlineStyle" => TreeOp::SetInlineStyle {
                    id: id("id")?,
                    decls: parse_pairs(&get_field::<Array<'_>>(&obj, k, "decls")?, "setInlineStyle.decls")?,
                },
                "setClassStyle" => TreeOp::SetClassStyle {
                    id: id("id")?,
                    base: parse_pairs(&get_field::<Array<'_>>(&obj, k, "base")?, "setClassStyle.base")?,
                    variants: parse_variants(&get_field::<Array<'_>>(&obj, k, "variants")?)?,
                    is_group: obj.get("isGroup").unwrap_or(false),
                },
                "setTokens" => TreeOp::SetTokens {
                    id: id("id")?,
                    tokens: parse_pairs(&get_field::<Array<'_>>(&obj, k, "tokens")?, "setTokens.tokens")?,
                },
                "setData" => TreeOp::SetData { id: id("id")?, key: text("key")?, value: get_field(&obj, k, "value")? },
                "setDisabled" => TreeOp::SetDisabled { id: id("id")?, disabled: boolean("disabled")? },
                "setFocusable" => TreeOp::SetFocusable { id: id("id")?, focusable: boolean("focusable")? },
                "setFocusTrap" => TreeOp::SetFocusTrap {
                    id: id("id")?,
                    enabled: boolean("enabled")?,
                    restore_focus: obj.get("restoreFocus").unwrap_or(true),
                },
                "focus" => TreeOp::Focus { id: optional_id("id")? },
                "setPortal" => {
                    TreeOp::SetPortal { id: id("id")?, enabled: boolean("enabled")?, anchor: parse_anchor(&obj)? }
                }
                "setRole" => TreeOp::SetRole { id: id("id")?, role: get_field(&obj, k, "role")? },
                "setAria" => TreeOp::SetAria { id: id("id")?, key: text("key")?, value: get_field(&obj, k, "value")? },
                "setText" => TreeOp::SetText { id: id("id")?, text: text("text")? },
                "setPlaceholder" => TreeOp::SetPlaceholder { id: id("id")?, text: text("text")? },
                "setSrc" => TreeOp::SetSrc { id: id("id")?, src: text("src")? },
                "setMultiline" => TreeOp::SetMultiline { id: id("id")?, multiline: boolean("multiline")? },
                "setScrollY" => TreeOp::SetScrollY { id: id("id")?, y: get_field(&obj, k, "y")? },
                "setAutoScroll" => TreeOp::SetAutoScroll { id: id("id")?, enabled: boolean("enabled")? },
                "setEvent" => TreeOp::SetEvent {
                    id: id("id")?,
                    event: parse_event(&text("event")?)?,
                    handler: get_field::<Option<u32>>(&obj, k, "handler")?.map(HandlerId),
                },
                other => return Err(format!("unknown op `{other}`")),
            })
        })
        .collect()
}
