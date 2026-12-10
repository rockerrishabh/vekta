use std::collections::HashSet;

use crate::{CURRENT_DOCUMENT_SCHEMA_VERSION, CoreError, Document, Node};

/// Includes page roots. Depth counts edges from the page.
pub const MAX_SCENE_NODES: usize = 100_000;
pub const MAX_SCENE_DEPTH: usize = 128;

impl Document {
    /// Validate untrusted scene data before any recursive traversal or session replacement.
    pub fn validate(&self) -> Result<(), CoreError> {
        let invalid = |message: &str| CoreError::InvalidArchive(message.to_owned());
        if self.schema_version != CURRENT_DOCUMENT_SCHEMA_VERSION {
            return Err(invalid("unsupported scene schema"));
        }
        if self.pages.is_empty()
            || self.nodes.len() > MAX_SCENE_NODES
            || self.pages.len() > self.nodes.len()
        {
            return Err(invalid("invalid scene node or page count"));
        }
        let mut seen = HashSet::new();
        let mut pending = Vec::new();
        for &id in &self.pages {
            if !seen.insert(id) || !matches!(self.nodes.get(&id), Some(Node::Page(_))) {
                return Err(invalid("invalid or repeated page root"));
            }
            pending.push((id, 0));
        }
        while let Some((id, depth)) = pending.pop() {
            let node = self
                .nodes
                .get(&id)
                .ok_or_else(|| invalid("missing child node"))?;
            if node.id() != id || (depth > 0 && matches!(node, Node::Page(_))) {
                return Err(invalid("invalid node identity or nested page"));
            }
            let (x, y, width, height, angle) = match node {
                Node::Page(p) => {
                    let mut ids = HashSet::new();
                    if p.guides
                        .iter()
                        .any(|g| !ids.insert(g.id) || !g.position.is_finite())
                    {
                        return Err(invalid("invalid page guide"));
                    }
                    (0.0, 0.0, p.width, p.height, 0.0)
                }
                Node::Frame(n) => (n.x, n.y, n.width, n.height, n.rotation_deg),
                Node::Group(n) => (n.x, n.y, n.width, n.height, n.rotation_deg),
                Node::Rect(n) => (n.x, n.y, n.width, n.height, n.rotation_deg),
            };
            if ![x, y, width, height, angle].into_iter().all(f64::is_finite)
                || width < 0.0
                || height < 0.0
            {
                return Err(invalid("invalid node geometry"));
            }
            for &child in node.children().unwrap_or_default() {
                if depth >= MAX_SCENE_DEPTH || !seen.insert(child) || seen.len() > self.nodes.len()
                {
                    return Err(invalid("invalid child ownership or scene depth"));
                }
                pending.push((child, depth + 1));
            }
        }
        if seen.len() != self.nodes.len() {
            return Err(invalid("scene contains unreachable nodes"));
        }
        Ok(())
    }
}

impl crate::RecoverySnapshot {
    pub(crate) fn validate_history(&self) -> Result<(), CoreError> {
        use crate::command::{apply_inverse_actions, apply_transaction_atomic};
        let invalid =
            || CoreError::RecoveryError("inconsistent recovery snapshot or history".into());
        self.document.validate()?;
        if self.document_id != self.document.id
            || self
                .saved_undo_depth
                .is_some_and(|d| d > self.undo_stack.len().saturating_add(self.redo_stack.len()))
        {
            return Err(invalid());
        }
        for (stack, backwards) in [(&self.undo_stack, true), (&self.redo_stack, false)] {
            let mut current = self.document.clone();
            for entry in stack.iter().rev() {
                let mut tx = entry.forward.clone();
                let before = if backwards {
                    apply_inverse_actions(&current, &entry.inverse)?
                } else {
                    current.clone()
                };
                tx.base_revision = before.revision;
                let (after, inverse, _) = apply_transaction_atomic(&before, &tx)?;
                if inverse != entry.inverse {
                    return Err(invalid());
                }
                let restored = if backwards { &current } else { &before };
                let check = if backwards {
                    &after
                } else {
                    &apply_inverse_actions(&after, &entry.inverse)?
                };
                if check.nodes != restored.nodes || check.pages != restored.pages {
                    return Err(invalid());
                }
                current = if backwards { before } else { after };
            }
        }
        Ok(())
    }
}
