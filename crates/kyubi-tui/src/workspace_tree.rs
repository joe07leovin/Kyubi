//! Exact source hierarchy navigation. Display labels never become source identities.
use crate::workspace::WorkspaceApp;
use crossterm::event::{KeyCode, KeyEvent};
use kyubi_context::mapping_rules::RawMappingRow;
use kyubi_context::mapping_schema::MappingSchema;
use std::collections::{BTreeMap, BTreeSet};

/// A complete ancestry path and its signal count.
pub(crate) struct TreeNode {
    pub path: Vec<String>,
    pub count: usize,
    pub branch: bool,
}
fn parts(row: &RawMappingRow, schema: &MappingSchema) -> Vec<String> {
    std::iter::once(row.device.clone())
        .chain(
            schema
                .entity_fields()
                .iter()
                .map(|name| row.cell(name).to_owned()),
        )
        .collect()
}
impl WorkspaceApp {
    pub(crate) fn in_scope(&self, row: &RawMappingRow) -> bool {
        self.scope.as_ref().is_none_or(|scope| {
            let Some(draft) = &self.draft else {
                return false;
            };
            let actual = parts(row, draft.review().schema());
            scope.len() <= actual.len() && scope.iter().zip(&actual).all(|(a, b)| a == b)
        })
    }
    pub(crate) fn tree(&self) -> Vec<TreeNode> {
        let mut nodes = BTreeMap::<Vec<String>, usize>::new();
        for connection in &self.connections {
            nodes.insert(vec![connection.id.to_string()], 0);
        }
        if let Some(w) = &self.draft {
            for entry in w.review().entries() {
                let path = parts(&entry.row, w.review().schema());
                for len in 1..=path.len() {
                    *nodes.entry(path[..len].to_vec()).or_default() += 1;
                }
            }
        }
        let branches: BTreeSet<Vec<String>> = nodes
            .keys()
            .filter(|path| path.len() > 1)
            .map(|path| path[..path.len() - 1].to_vec())
            .collect();
        nodes
            .into_iter()
            .filter(|(path, _)| !(1..path.len()).any(|len| self.collapsed.contains(&path[..len])))
            .map(|(path, count)| {
                let branch = path.len() == 1 || (count > 0 && branches.contains(&path));
                TreeNode {
                    path,
                    count,
                    branch,
                }
            })
            .collect()
    }
    pub(crate) fn tree_key(&mut self, key: KeyEvent) {
        if self.busy && key.code == KeyCode::Enter {
            self.message =
                "Browse in progress; Esc cancels. Wait before opening another branch.".into();
            return;
        }
        let nodes = self.tree();
        self.tree_cursor = self.tree_cursor.min(nodes.len().saturating_sub(1));
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.tree_cursor = self.tree_cursor.saturating_sub(1)
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.tree_cursor = (self.tree_cursor + 1).min(nodes.len().saturating_sub(1))
            }
            KeyCode::Char('r') => {
                if let Some(node) = nodes.get(self.tree_cursor) {
                    self.connection = self
                        .connections
                        .iter()
                        .position(|c| c.id.as_str() == node.path[0])
                        .unwrap_or(0);
                }
                self.start_browse();
            }
            KeyCode::Left => {
                if let Some(node) = nodes.get(self.tree_cursor) {
                    if node.branch && !self.collapsed.contains(&node.path) {
                        self.collapsed.insert(node.path.clone());
                    } else if node.path.len() > 1 {
                        self.tree_cursor = nodes
                            .iter()
                            .position(|n| n.path == node.path[..node.path.len() - 1])
                            .unwrap_or(0);
                    }
                }
            }
            KeyCode::Right => {
                if let Some(node) = nodes.get(self.tree_cursor) {
                    self.collapsed.remove(&node.path);
                }
            }
            KeyCode::Enter => {
                if let Some(node) = nodes.get(self.tree_cursor) {
                    self.connection = self
                        .connections
                        .iter()
                        .position(|c| c.id.as_str() == node.path[0])
                        .unwrap_or(0);
                    if node.count == 0 {
                        self.scope = Some(node.path.clone());
                        self.start_browse();
                    } else {
                        self.scope = Some(node.path.clone());
                        self.cursor = 0;
                        self.offset = 0;
                        self.connection_focus = false;
                        self.message = format!(
                            "Showing {} signals in {}. Tab returns to the tree; choose a connection to show its full catalog. Collection is not running here.",
                            self.view().len(),
                            node.path.join(" / ")
                        );
                    }
                }
            }
            _ => {}
        }
    }
}
