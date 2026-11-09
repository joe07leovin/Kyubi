//! Typed read-only ontology projection. Never infer edges from display text.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;
/// Actual defined term, namespaced by ontology and term kind.
#[derive(Clone, Serialize, Deserialize)]
pub struct Node {
    /// Stable term identity.
    pub id: String,
    /// Original defined name.
    pub label: String,
    /// Class or measure.
    pub kind: String,
    /// Original description.
    pub description: String,
}
/// Directed actual relationship and its defining origin.
#[derive(Clone, Serialize, Deserialize)]
pub struct Edge {
    /// Subject identity.
    pub source: String,
    /// Object identity.
    pub target: String,
    /// Defined relation.
    pub relation: String,
    /// Class which declared the rule, not a guessed relationship.
    pub origin: String,
}
/// Validated ontology read projection supplied by composition.
pub struct Graph {
    /// Ontology identity/version provenance.
    pub provenance: String,
    /// Declared terms only.
    pub nodes: Vec<Node>,
    /// Actual edges only.
    pub edges: Vec<Edge>,
}
impl Graph {
    /// Bounded search choices and one-hop neighbourhood; page budget applies independently.
    pub fn view(&self, query: &str, focus: Option<&str>, limit: usize) -> Result<Value, String> {
        let matches = self
            .nodes
            .iter()
            .filter(|n| n.label.to_lowercase().contains(&query.to_lowercase()))
            .take(limit)
            .collect::<Vec<_>>();
        let focus = focus.or_else(|| matches.first().map(|n| n.id.as_str()));
        if focus.is_some_and(|id| !self.nodes.iter().any(|n| n.id == id)) {
            return Err("This ontology node no longer exists; reload the graph".into());
        }
        let mut ids = BTreeSet::new();
        if let Some(id) = focus {
            ids.insert(id.to_owned());
        }
        let mut edges = Vec::new();
        let mut limited = false;
        for edge in self
            .edges
            .iter()
            .filter(|e| Some(e.source.as_str()) == focus || Some(e.target.as_str()) == focus)
        {
            if edges.len() >= limit
                || ids.len()
                    + usize::from(!ids.contains(&edge.source))
                    + usize::from(!ids.contains(&edge.target))
                    > limit
            {
                limited = true;
                continue;
            }
            ids.insert(edge.source.clone());
            ids.insert(edge.target.clone());
            edges.push(edge);
        }
        let nodes = self
            .nodes
            .iter()
            .filter(|n| ids.contains(&n.id))
            .collect::<Vec<_>>();
        Ok(
            json!({"provenance":self.provenance,"focus":focus,"matches":matches,"nodes":nodes,"edges":edges,"limited":limited,"total":self.nodes.len()}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_neighbourhood_retains_directed_origin_and_refuses_unknown_focus() {
        let nodes = (0..200)
            .map(|i| Node {
                id: i.to_string(),
                label: format!("Term {i}"),
                kind: "class".into(),
                description: String::new(),
            })
            .collect();
        let edges = (1..200)
            .map(|i| Edge {
                source: "0".into(),
                target: i.to_string(),
                relation: "is a".into(),
                origin: "actual definition".into(),
            })
            .collect();
        let graph = Graph {
            provenance: "company v1".into(),
            nodes,
            edges,
        };
        let view = graph.view("", Some("0"), 12);
        assert!(view.as_ref().is_ok_and(|v| v["limited"] == true
            && v["nodes"].as_array().is_some_and(|v| v.len() <= 12)
            && v["edges"][0]["origin"] == "actual definition"));
        assert!(graph.view("", Some("absent"), 12).is_err());
    }
}
