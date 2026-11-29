//! The relations people confirmed between machines ("Pump 1 feeds Tank 2"), as the context hub
//! sealed them: `context-links.json` beside the stored mapping holds the whole confirmed set,
//! rewritten through the safe-save after each approval. The hub's log is the audit (who, when,
//! why); this file is what the collector folds into the context it seals, and a change to it
//! seals a new context like a mapping change does.
use anyhow::Result;
use kyubi_context::context_mapping::{ConfirmedLink, node_identity};
use kyubi_context_contract::model_edition::{Link, kind_number};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The file beside `store` (the stored mapping).
pub fn path(store: &Path) -> PathBuf {
    store.with_file_name("context-links.json")
}

/// The confirmed links, read within `maximum` bytes; none when the file is missing.
///
/// # Errors
/// The file is larger than `maximum` or is not a list of links.
pub fn read(store: &Path, maximum: usize) -> Result<Vec<ConfirmedLink>> {
    match crate::run_reload::read(&path(store), maximum)? {
        None => Ok(Vec::new()),
        Some(bytes) => Ok(serde_json::from_slice(&bytes)?),
    }
}

/// Resolve confirmed endpoints with the same identities as the signed context snapshot.
///
/// # Errors
/// A snapshot endpoint identity cannot be decoded as a model node hash.
pub fn edition_links(links: &[ConfirmedLink]) -> Result<BTreeSet<Link>> {
    links
        .iter()
        .map(|link| {
            Ok(Link {
                from: node_identity(&link.from).parse()?,
                kind: kind_number(&link.relation),
                to: node_identity(&link.to).parse()?,
            })
        })
        .collect()
}

/// Keep `links` as the whole confirmed set, sorted and without repeats.
///
/// # Errors
/// The file cannot be written.
pub fn write(store: &Path, links: &[ConfirmedLink]) -> Result<()> {
    let mut held = links.to_vec();
    held.sort();
    held.dedup();
    crate::files::save(&path(store), &serde_json::to_vec_pretty(&held)?)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn the_confirmed_set_reads_back_sorted_once_and_a_missing_file_holds_none() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("store");
        assert!(read(&store, 1024).unwrap().is_empty());
        let link = |to: &str| ConfirmedLink {
            relation: "feeds".into(),
            from: vec![("equipment".into(), "pump-1".into())],
            to: vec![("equipment".into(), to.into())],
        };
        let edges = edition_links(&[link("tank-2"), link("tank-1"), link("tank-2")]).unwrap();
        assert_eq!(edges.len(), 2);
        let expected = link("tank-1");
        assert!(edges.contains(&Link {
            from: node_identity(&expected.from).parse().unwrap(),
            kind: kind_number(&expected.relation),
            to: node_identity(&expected.to).parse().unwrap(),
        }));
        write(&store, &[link("tank-2"), link("tank-1"), link("tank-2")]).unwrap();
        assert_eq!(
            read(&store, 4096).unwrap(),
            [link("tank-1"), link("tank-2")]
        );
        assert!(read(&store, 8).is_err(), "bounded");
    }
}
