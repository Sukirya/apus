use apus_runtime::{NodeId, NodeSnapshot, UiTree};

pub fn resolve(tree: &mut UiTree, w: f32, h: f32, selector: &str) -> Result<(NodeId, f32, f32), String> {
    let (key, value) = selector.split_once('=').ok_or_else(|| format!("expected key=value, got {selector:?}"))?;
    let field: fn(&NodeSnapshot) -> Option<&str> = match key {
        "text" => |n| n.text.as_deref(),
        "role" => |n| n.role.as_deref(),
        "aria-label" => |n| attribute(&n.aria, "label"),
        "data-testid" => |n| attribute(&n.data, "testid"),
        _ => return Err(format!("unknown selector field {key:?}")),
    };
    let snapshots = tree.snapshot_tree();
    let ids: std::collections::BTreeMap<_, _> = snapshots
        .iter()
        .filter(|node| field(node) == Some(value))
        .map(|node| (node.id.0, source_location(node)))
        .collect();
    let describe = |id: u32| match ids[&id] {
        Some(source) => format!("{id} ({source})"),
        None => id.to_string(),
    };
    let layout = tree.layout(w, h).ok_or("no layout")?;
    let mut found = None;
    for node in layout.flat.iter().filter(|node| ids.contains_key(&node.id)) {
        let r = node.clip.map_or(node.rect, |clip| node.rect.intersect(clip));
        let (x, y, right, bottom) = (r.x.max(0.0), r.y.max(0.0), r.right().min(w), r.bottom().min(h));
        if x >= right || y >= bottom {
            continue;
        }
        if let Some((NodeId(first), _, _)) = found {
            return Err(format!("ambiguous {selector:?}: nodes {} and {}", describe(first), describe(node.id)));
        }
        found = Some((NodeId(node.id), (x + right) / 2.0, (y + bottom) / 2.0));
    }
    found.ok_or_else(|| format!("no in-viewport match for {selector:?} ({} tree matches)", ids.len()))
}

pub(crate) fn source_location(node: &NodeSnapshot) -> Option<&str> {
    attribute(&node.data, "apus-source")
}

fn attribute<'a>(attributes: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attributes.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
}

pub fn click_point(tree: &mut UiTree, w: f32, h: f32, selector: &str) -> Result<(f32, f32), String> {
    let (target, x, y) = resolve(tree, w, h, selector)?;
    let hit = tree.hit_test(x, y);
    let mut current = hit;
    while let Some(id) = current {
        if id == target {
            return Ok((x, y));
        }
        current = tree.node_snapshot(id).and_then(|node| node.parent);
    }
    Err(format!("cannot click {selector:?} at ({x}, {y}): expected {target:?} or descendant, hit {hit:?}"))
}
