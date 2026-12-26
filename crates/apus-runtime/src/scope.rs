use crate::{HandlerId, NodeId, NodeKind, RuntimeError, TreeOp, UiTree};
use std::collections::BTreeMap;
use std::sync::Arc;

const MAX_DEPTH: usize = 64;
const MAX_LOCAL: u32 = 0xffff;

#[derive(Debug, PartialEq, Eq)]
pub enum ScopeError {
    Version,
    Quota,
    InvalidReference,
    Forbidden,
    Tree(RuntimeError),
}
impl From<RuntimeError> for ScopeError {
    fn from(e: RuntimeError) -> Self {
        Self::Tree(e)
    }
}

pub struct ViewScope {
    root: NodeId,
    owner: Arc<()>,
    parents: BTreeMap<NodeId, Option<NodeId>>,
}

impl ViewScope {
    pub fn mount(tree: &mut UiTree, slot: NodeId, version: u16) -> Result<Self, ScopeError> {
        if version != 1 {
            return Err(ScopeError::Version);
        }
        let root = (0..0x8000)
            .map(|i| NodeId((0x8000 | ((tree.next_scope + i) & 0x7fff)) << 16))
            .find(|id| tree.nodes.range(*id..=NodeId(id.0 | MAX_LOCAL)).next().is_none())
            .ok_or(ScopeError::Quota)?;
        tree.apply_batch(&[
            TreeOp::Create { id: root, kind: NodeKind::View },
            TreeOp::AppendChild { parent: slot, child: root },
        ])?;
        tree.next_scope = (root.0 >> 16) + 1;
        let owner = Arc::new(());
        tree.nodes.get_mut(&root).unwrap().style_boundary = Some(owner.clone());
        Ok(Self { root, owner, parents: BTreeMap::new() })
    }
    pub fn mounted(&self, tree: &UiTree) -> bool {
        tree.nodes
            .get(&self.root)
            .and_then(|n| n.style_boundary.as_ref())
            .is_some_and(|owner| Arc::ptr_eq(owner, &self.owner))
    }
    pub fn root(&self) -> NodeId {
        self.root
    }
    pub fn local_handler(&self, handler: HandlerId) -> Option<HandlerId> {
        (handler.0 & !MAX_LOCAL == self.root.0).then_some(HandlerId(handler.0 & MAX_LOCAL))
    }
    pub fn has_listener(&self, tree: &UiTree, handler: HandlerId, node: Option<NodeId>) -> bool {
        if !self.mounted(tree) || self.local_handler(handler).is_none() {
            return false;
        }
        let active = |id: NodeId| {
            id.0 & !MAX_LOCAL == self.root.0
                && tree.nodes.get(&id).is_some_and(|n| n.events.values().any(|h| *h == handler))
        };
        match node {
            Some(id) => active(id),
            None => tree.nodes.range(self.root..=NodeId(self.root.0 | MAX_LOCAL)).any(|(&id, _)| active(id)),
        }
    }
    pub fn unmount(self, tree: &mut UiTree) -> Result<bool, ScopeError> {
        if !self.mounted(tree) {
            return Err(ScopeError::InvalidReference);
        }
        Ok(tree.apply_batch(&[TreeOp::Remove { id: self.root }])?)
    }
    pub fn apply(&mut self, tree: &mut UiTree, ops: &[TreeOp]) -> Result<bool, ScopeError> {
        if ops.len() > 1024 {
            return Err(ScopeError::Quota);
        }
        if !self.mounted(tree) {
            return Err(ScopeError::InvalidReference);
        }
        let mut parents = self.parents.clone();
        let mut batch = ops.to_vec();
        for op in &mut batch {
            use TreeOp::*;
            let local = |id: NodeId| {
                if id.0 == 0 || parents.contains_key(&id) {
                    Ok(NodeId(self.root.0 | id.0))
                } else {
                    Err(ScopeError::InvalidReference)
                }
            };
            match op {
                Create { id, .. } => {
                    if id.0 == 0 || id.0 > MAX_LOCAL || parents.contains_key(id) {
                        return Err(ScopeError::InvalidReference);
                    }
                    if parents.len() >= 2048 {
                        return Err(ScopeError::Quota);
                    }
                    parents.insert(*id, None);
                    id.0 |= self.root.0;
                }
                AppendChild { parent, child } | InsertChild { parent, child, .. } => {
                    if child.0 == 0 {
                        return Err(ScopeError::Forbidden);
                    }
                    let p = local(*parent)?;
                    let c = local(*child)?;
                    parents.insert(*child, Some(*parent));
                    let mut cursor = *parent;
                    for depth in 0..=MAX_DEPTH {
                        if cursor == *child {
                            return Err(ScopeError::InvalidReference);
                        }
                        if depth == MAX_DEPTH {
                            return Err(ScopeError::Quota);
                        }
                        let Some(next) = parents.get(&cursor).copied().flatten() else {
                            break;
                        };
                        cursor = next;
                    }
                    *parent = p;
                    *child = c;
                }
                Remove { id } => {
                    if id.0 == 0 {
                        return Err(ScopeError::Forbidden);
                    }
                    let target = local(*id)?;
                    let mut stack = vec![*id];
                    while let Some(old) = stack.pop() {
                        parents.remove(&old);
                        stack.extend(parents.iter().filter_map(|(k, p)| (*p == Some(old)).then_some(*k)));
                    }
                    *id = target;
                }
                SetEvent { event: crate::EventKind::PointerDownOutside, handler: Some(_), .. } => {
                    return Err(ScopeError::Forbidden);
                }
                SetEvent { id, handler, .. } => {
                    *id = local(*id)?;
                    if let Some(h) = handler {
                        if h.0 > MAX_LOCAL {
                            return Err(ScopeError::InvalidReference);
                        }
                        h.0 |= self.root.0;
                    }
                }
                SetStyle { id, .. }
                | SetInlineStyle { id, .. }
                | SetClassStyle { id, .. }
                | SetTokens { id, .. }
                | SetData { id, .. }
                | SetDisabled { id, .. }
                | SetFocusable { id, .. }
                | SetRole { id, .. }
                | SetAria { id, .. }
                | SetText { id, .. }
                | SetPlaceholder { id, .. }
                | SetMultiline { id, .. }
                | SetScrollY { id, .. }
                | SetAutoScroll { id, .. } => *id = local(*id)?,
                SetRoot { .. } | Focus { .. } | SetPortal { .. } | SetFocusTrap { .. } | SetSrc { .. } => {
                    return Err(ScopeError::Forbidden)
                }
            }
        }
        for &id in parents.keys() {
            let mut cursor = id;
            for _ in 0..MAX_DEPTH {
                cursor = parents.get(&cursor).copied().flatten().ok_or(ScopeError::InvalidReference)?;
                if cursor.0 == 0 {
                    break;
                }
            }
            if cursor.0 != 0 {
                return Err(ScopeError::Quota);
            }
        }
        let changed = tree.apply_batch(&batch)?;
        self.parents = parents;
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style_resolve::lookup_token;
    use TreeOp::*;
    #[test]
    fn stale_scope_cannot_mutate_reused_namespace() {
        let mut tree = UiTree::new();
        let slot = NodeId(1);
        tree.apply_batch(&[Create { id: slot, kind: NodeKind::View }, SetRoot { id: slot }]).unwrap();
        let mut old = ViewScope::mount(&mut tree, slot, 1).unwrap();
        tree.apply_batch(&[Remove { id: old.root() }]).unwrap();
        tree.next_scope = 0;
        let mut next = ViewScope::mount(&mut tree, slot, 1).unwrap();
        assert_eq!(old.root(), next.root());
        assert_eq!(old.apply(&mut tree, &[]), Err(ScopeError::InvalidReference));
        assert_eq!(old.unmount(&mut tree), Err(ScopeError::InvalidReference));
        let mut nested = Vec::new();
        for i in 1..=65 {
            nested.push(Create { id: NodeId(i), kind: NodeKind::View });
            nested.push(AppendChild { parent: NodeId(i - 1), child: NodeId(i) });
        }
        assert_eq!(next.apply(&mut tree, &nested), Err(ScopeError::Quota));
        assert_eq!(tree.node_count(), 2);
    }
    #[test]
    fn independent_mounts_rollback_and_dispose() {
        let mut tree = UiTree::new();
        let slot = NodeId(7);
        tree.apply_batch(&[
            Create { id: slot, kind: NodeKind::View },
            SetRoot { id: slot },
            SetTokens { id: slot, tokens: vec![("--theme".into(), "red".into())] },
        ])
        .unwrap();
        let mut a = ViewScope::mount(&mut tree, slot, 1).unwrap();
        let mut b = ViewScope::mount(&mut tree, slot, 1).unwrap();
        let id = NodeId(1);
        for s in [&mut a, &mut b] {
            s.apply(&mut tree, &[Create { id, kind: NodeKind::Text }, AppendChild { parent: NodeId(0), child: id }])
                .unwrap();
        }
        let text = NodeId(a.root().0 | 1);
        assert_eq!(lookup_token(&tree.nodes, text, "theme"), None);
        assert!(a.apply(&mut tree, &[SetText { id, text: "wrong".into() }, Remove { id: b.root() }]).is_err());
        assert_ne!(tree.node_text(text), Some("wrong"));
        a.apply(&mut tree, &[SetTokens { id: NodeId(0), tokens: vec![("--theme".into(), "blue".into())] }]).unwrap();
        assert_eq!(lookup_token(&tree.nodes, text, "theme"), Some("blue"));
        a.unmount(&mut tree).unwrap();
        assert_eq!(tree.node_count(), 3);
        b.unmount(&mut tree).unwrap();
        assert_eq!(tree.node_count(), 1);
    }
}
