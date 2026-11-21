//! The plan: what the bundle is rendered from. Neutral data (no target, tool or vendor), every
//! name checked before it is used, lists sorted, so the same site gives the same plan and the
//! same files. A plan is written into the bundle and can be read back (`--model`).

use std::collections::BTreeSet;

use anyhow::{Context as _, bail, ensure};
use serde::{Deserialize, Serialize};

/// The longest name the plan accepts.
const NAME_CHARS: usize = 63;
/// The most sources, outputs or machine kinds a plan holds.
pub const MAX_ITEMS: usize = 10_000;

/// What a deploy bundle is rendered from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    /// The site, as people name it (free text, always quoted when written).
    pub site: String,
    /// The site's identifier, used in names: lower-case letters, digits and hyphens.
    pub site_id: String,
    /// This box's edge id.
    pub edge: String,
    /// The install profile (edge, edge-screen, central, everything).
    pub profile: String,
    /// How long history is kept, in days.
    pub retention_days: u32,
    /// What Kyubi reads.
    pub sources: Vec<Endpoint>,
    /// Where Kyubi sends.
    pub outputs: Vec<Endpoint>,
    /// The kinds of machine the model holds, each with its measures.
    pub machine_kinds: Vec<MachineKind>,
}

/// A source or an output and where it is on the network.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Endpoint {
    /// The source's or output's name.
    pub name: String,
    /// The installed package that reads or sends.
    pub adapter: String,
    /// A host name or address; empty when it has none (a file source).
    pub host: String,
    /// The port; zero when it has none.
    pub port: u16,
    /// Secrets it uses, by reference only (`secret://<name>`); never a value.
    pub secrets: Vec<String>,
}

/// A kind of machine and its measures.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MachineKind {
    /// The kind's identifier.
    pub name: String,
    /// What a machine of this kind measures.
    pub measures: Vec<String>,
}

/// A name used in files, paths and identifiers: lower-case letters, digits, `-` and `_`,
/// starting with a letter or digit.
pub fn is_identifier(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= NAME_CHARS
        && text
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && text
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// A host: a DNS name or an address, no spaces, quotes, slashes or control characters.
fn is_host(text: &str) -> bool {
    text.len() <= 253
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':' | b'[' | b']'))
}

/// Free text that is written quoted: one line, bounded, no control characters.
fn is_text(text: &str) -> bool {
    !text.is_empty() && text.chars().count() <= 200 && !text.chars().any(char::is_control)
}

/// A secret reference: `secret://` and an identifier. A value is never accepted here.
pub fn is_secret_ref(text: &str) -> bool {
    text.strip_prefix("secret://").is_some_and(is_identifier)
}

impl Plan {
    /// Check every name and value, and put every list in order.
    pub fn checked(mut self) -> anyhow::Result<Self> {
        ensure!(
            is_text(&self.site),
            "the site name must be one line of at most 200 characters"
        );
        for (what, value) in [
            ("site_id", &self.site_id),
            ("edge", &self.edge),
            ("profile", &self.profile),
        ] {
            ensure!(
                is_identifier(value),
                "{what} {value:?} must be lower-case letters, digits, - or _ (at most {NAME_CHARS})"
            );
        }
        ensure!(self.retention_days > 0, "retention_days must be at least 1");
        ensure!(
            self.sources.len() + self.outputs.len() + self.machine_kinds.len() <= MAX_ITEMS,
            "the plan holds more than {MAX_ITEMS} items"
        );
        for (side, list) in [("source", &mut self.sources), ("output", &mut self.outputs)] {
            let mut seen = BTreeSet::new();
            for e in list.iter_mut() {
                ensure!(
                    is_identifier(&e.name),
                    "{side} name {:?} must be lower-case letters, digits, - or _",
                    e.name
                );
                ensure!(
                    seen.insert(e.name.clone()),
                    "{side} {} appears twice",
                    e.name
                );
                ensure!(
                    is_identifier(&e.adapter),
                    "{side} {}: adapter {:?} is not a package name",
                    e.name,
                    e.adapter
                );
                ensure!(
                    is_host(&e.host),
                    "{side} {}: host {:?} is not a host name or address",
                    e.name,
                    e.host
                );
                for s in &e.secrets {
                    if !is_secret_ref(s) {
                        bail!(
                            "{side} {}: a secret must be a reference secret://<name>, never a value",
                            e.name
                        );
                    }
                }
                e.secrets.sort();
            }
            list.sort_by(|a, b| a.name.cmp(&b.name));
        }
        let mut seen = BTreeSet::new();
        for k in &mut self.machine_kinds {
            ensure!(
                is_identifier(&k.name),
                "machine kind {:?} must be lower-case letters, digits, - or _",
                k.name
            );
            ensure!(
                seen.insert(k.name.clone()),
                "machine kind {} appears twice",
                k.name
            );
            for m in &k.measures {
                ensure!(
                    is_identifier(m),
                    "machine kind {}: measure {m:?} must be lower-case letters, digits, - or _",
                    k.name
                );
            }
            k.measures.sort();
            k.measures.dedup();
        }
        self.machine_kinds.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(self)
    }

    /// Read a saved plan, capped, and check it.
    pub fn read(path: &std::path::Path) -> anyhow::Result<Self> {
        let bytes = kyubi_fs::read_bounded(
            path,
            std::num::NonZeroUsize::new(16 << 20).context("a literal cap")?,
        )
        .with_context(|| format!("cannot read {}", path.display()))?;
        let plan: Self = serde_json::from_slice(&bytes)
            .with_context(|| format!("{} is not a plan", path.display()))?;
        plan.checked()
    }
}
