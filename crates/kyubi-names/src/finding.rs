//! Bounded named-place intake and proposal-only requests. No format registry or
//! source activation lives here; readers supply content signatures as data.
use serde::{Deserialize, Serialize};
use sha2::Digest;
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroUsize,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// Explicit intake budgets, supplied by a reviewed policy file.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Budget {
    /// Entries visited, including folders and links.
    pub files: NonZeroUsize,
    /// Maximum child-directory depth (zero means this folder only).
    pub depth: usize,
    /// Total source bytes read during one walk.
    pub bytes: NonZeroUsize,
    /// Wall-clock budget for one walk.
    pub elapsed_ms: std::num::NonZeroU64,
}
/// One read-only source, retained as exact bytes for hashing and reader input.
pub struct File {
    /// Source path, never a guessed device identity.
    pub path: PathBuf,
    /// Exact source bytes.
    pub bytes: Vec<u8>,
}
/// Result includes visible budget/link notices; incomplete walks never imply removal.
pub struct Walk {
    /// Successfully admitted files.
    pub files: Vec<File>,
    /// Why intake stopped or a link was skipped.
    pub notices: Vec<String>,
}
/// The one names-folder walker, shared by watched imports and named places.
/// It never follows links, including links in the named root's ancestors.
pub fn walk(root: &Path, budget: Budget, extensions: Option<&[&str]>) -> Result<Walk, String> {
    let root = std::path::absolute(root).map_err(|e| e.to_string())?;
    for parent in root.ancestors() {
        if std::fs::symlink_metadata(parent)
            .map_err(|e| e.to_string())?
            .file_type()
            .is_symlink()
        {
            return Err("A place must not pass through a link".into());
        }
    }
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let start = Instant::now();
    let mut result = Walk {
        files: vec![],
        notices: vec![],
    };
    let mut pending = vec![(root.clone(), 0)];
    let mut entries = 0usize;
    let mut remaining = budget.bytes.get();
    'places: while let Some((dir, depth)) = pending.pop() {
        for entry in std::fs::read_dir(dir).map_err(|e| e.to_string())? {
            if entries >= budget.files.get()
                || start.elapsed() >= Duration::from_millis(budget.elapsed_ms.get())
            {
                result.notices.push("Place budget reached: file count or elapsed time; remaining files were not read".into());
                break 'places;
            }
            entries += 1;
            let entry = entry.map_err(|e| e.to_string())?;
            let path = entry.path();
            let kind = entry.file_type().map_err(|e| e.to_string())?;
            if kind.is_symlink() {
                result
                    .notices
                    .push(format!("Link not followed: {}", path.display()));
                continue;
            }
            if kind.is_dir() {
                if depth < budget.depth {
                    pending.push((path, depth + 1));
                } else {
                    result
                        .notices
                        .push(format!("Place depth budget reached: {}", path.display()));
                }
                continue;
            }
            if !kind.is_file() {
                result
                    .notices
                    .push(format!("Not a regular file: {}", path.display()));
                continue;
            }
            if extensions.is_some_and(|list| {
                !path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| list.contains(&e))
            }) {
                continue;
            }
            // Recheck containment and parents immediately before the bounded regular-file read.
            if !path
                .canonicalize()
                .map_err(|e| e.to_string())?
                .starts_with(&root)
            {
                return Err("Source moved outside its place; intake stopped".into());
            }
            for parent in path.ancestors() {
                if std::fs::symlink_metadata(parent)
                    .map_err(|e| e.to_string())?
                    .file_type()
                    .is_symlink()
                {
                    return Err("Source became a link; intake stopped".into());
                }
            }
            if entry.metadata().map_err(|e| e.to_string())?.len() > remaining as u64 {
                result
                    .notices
                    .push("Place byte budget reached; remaining files were not read".into());
                break 'places;
            }
            let bytes = kyubi_fs::read_bounded(
                &path,
                NonZeroUsize::new(remaining).unwrap_or(NonZeroUsize::MIN),
            )
            .map_err(|e| e.to_string())?;
            remaining = remaining
                .checked_sub(bytes.len())
                .ok_or("Place byte budget reached")?;
            result.files.push(File { path, bytes });
        }
    }
    result.files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(result)
}
/// Reader-owned content declarations. Unknown encodings remain unknown evidence.
#[derive(Clone, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Recognition {
    /// Exact XML root/namespace and optional literal device attribute.
    Xml {
        /// Root local element name.
        root: String,
        /// Exact namespace URI, absent for unqualified documents.
        namespace: Option<String>,
        /// Child path from root to the device declaration.
        #[serde(default)]
        device_path: Vec<String>,
        /// Attribute naming the device, never derived from filename.
        device_attribute: Option<String>,
    },
    /// All bounded regular expressions must match decoded source text.
    Text {
        /// Content signatures supplied by the package.
        patterns: Vec<String>,
    },
}
/// A claimed file may have no source-authored device identity.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Claim {
    /// Installed reader identity.
    pub reader: String,
    /// Source-authored device, if present.
    pub device: Option<String>,
}
impl Recognition {
    /// Content only; malformed documents cannot be claimed by their suffix.
    pub fn recognise(
        &self,
        bytes: &[u8],
        limits: crate::Limits,
    ) -> Result<Option<Option<String>>, String> {
        let Ok(text) = std::str::from_utf8(bytes) else {
            return Ok(None);
        };
        if text.contains('\0') {
            return Ok(None);
        }
        match self {
            Self::Xml {
                root,
                namespace,
                device_path,
                device_attribute,
            } => {
                let Ok(node) = crate::xml::document(text, limits) else {
                    return Ok(None);
                };
                if node.local() != root || &node.namespace != namespace {
                    return Ok(None);
                }
                let mut device = Some(&node);
                for part in device_path {
                    device = device.and_then(|n| n.child(part));
                }
                Ok(Some(
                    device_attribute
                        .as_deref()
                        .and_then(|a| device.and_then(|n| n.attr(a)))
                        .filter(|s| !s.trim().is_empty())
                        .map(str::to_owned),
                ))
            }
            Self::Text { patterns } => {
                if patterns.is_empty() {
                    return Err("Reader has an empty content signature".into());
                }
                for pattern in patterns {
                    let regex = regex::Regex::new(pattern).map_err(|e| e.to_string())?;
                    if !regex.is_match(text) {
                        return Ok(None);
                    }
                }
                Ok(Some(None))
            }
        }
    }
}
/// Stable identity for immutable evidence and proposal bindings.
pub fn hash(bytes: &[u8]) -> String {
    kyubi_core::Hash32::from_bytes(sha2::Sha256::digest(bytes).into()).to_string()
}
/// One observed source revision; duplicate paths/places share exact content identity.
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Revision {
    /// Exact content identity.
    pub digest: String,
    /// All locations where these bytes were seen.
    pub locations: BTreeSet<(String, PathBuf)>,
    /// All claiming readers, including ambiguous claims.
    pub claims: Vec<Claim>,
    /// Extension is only an unknown-type request label, never recognition.
    pub file_type: String,
}
/// Missing-information wording is replaceable pack data.
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Wording {
    /// Condition key to operator wording and suggested holder.
    pub lines: BTreeMap<String, Words>,
}
/// Plain words supplied by the pack.
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Words {
    /// What is missing.
    pub missing: String,
    /// What evidence would fill it.
    pub needs: String,
    /// Who usually holds it.
    pub holder: String,
}
/// One derived missing line, bound to the evidence snapshot by its ID.
#[derive(Clone, Deserialize, Serialize)]
pub struct Missing {
    /// Exact stable request identity.
    pub id: String,
    /// Device or explicit unknown-device grouping.
    pub device: String,
    /// Optional point, allowing one-point-at-a-time proposals.
    pub address: Option<String>,
    /// Condition key from the wording pack.
    pub condition: String,
    /// Human explanation, never a Rust vocabulary table.
    pub words: Words,
}
/// Answers remain proposals; there is deliberately no activation method.
#[derive(Clone, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Answer {
    /// Operator points to evidence; intake is an explicit subsequent operation.
    Evidence {
        /// Explicit file/folder supplied by the person.
        path: PathBuf,
        /// Exact file evidence digest; folders await an explicit place scan.
        digest: Option<String>,
    },
    /// Literal human knowledge, awaiting review.
    Text {
        /// Literal answer.
        value: String,
    },
    /// Human states the requested document is unavailable.
    DoesNotExist,
}
/// One auditable answer with optional proposals from confirmed peers.
#[derive(Clone, Deserialize, Serialize)]
pub struct Proposal {
    /// Exact request snapshot.
    pub request: Missing,
    /// Person's unapproved answer.
    pub answer: Answer,
    /// Who supplied it.
    pub by: String,
    /// Timestamp supplied by the caller.
    pub at: String,
    /// One-point candidates with confirmed peer provenance; never bulk-applied.
    pub candidates: Vec<Candidate>,
}
/// A suggestion tied to one confirmed peer and one exact point.
#[derive(Clone, Deserialize, Serialize)]
pub struct Candidate {
    /// Confirmed peer device.
    pub device: String,
    /// Peer point address.
    pub address: String,
    /// Literal peer label.
    pub name: String,
    /// Literal peer unit.
    pub unit: String,
}
/// Shared proposal entry point for CLI and a future proposing service.
pub fn proposal(
    request: Missing,
    answer: Answer,
    by: String,
    at: String,
    candidates: Vec<Candidate>,
) -> Result<Proposal, String> {
    if by.trim().is_empty() || at.trim().is_empty() || by.chars().any(char::is_control) {
        return Err("An answer needs who and when".into());
    }
    if matches!(&answer, Answer::Text { value } if value.trim().is_empty()) {
        return Err("An answer must not be empty".into());
    }
    Ok(Proposal {
        request,
        answer,
        by,
        at,
        candidates,
    })
}
/// State already known about one device point; only confirmed rows qualify as peers.
#[derive(Clone)]
pub struct Point {
    /// Exact device identity.
    pub device: String,
    /// Exact point identity.
    pub address: String,
    /// Supplied name, empty when missing.
    pub name: String,
    /// Supplied unit, empty when missing.
    pub unit: String,
    /// Confirmed machine classification, empty when unknown.
    pub class: String,
    /// True only for explicitly confirmed mapping rows.
    pub confirmed: bool,
}
/// Derive missing requests without changing any retained evidence or mapping.
pub fn missing(
    points: &[Point],
    devices: &BTreeSet<String>,
    revisions: &[Revision],
    words: &Wording,
) -> Result<Vec<Missing>, String> {
    let snapshot = hash(&serde_json::to_vec(revisions).map_err(|e| e.to_string())?);
    let mut out = Vec::new();
    let mut add = |device: &str,
                   address: Option<&str>,
                   condition: &str,
                   evidence: &str|
     -> Result<(), String> {
        let words = words
            .lines
            .get(condition)
            .ok_or_else(|| format!("Missing wording for {condition}"))?
            .clone();
        let id = hash(
            &serde_json::to_vec(&(device, address, condition, evidence, &snapshot, &words))
                .map_err(|e| e.to_string())?,
        );
        out.push(Missing {
            id,
            device: device.into(),
            address: address.map(str::to_owned),
            condition: condition.into(),
            words,
        });
        Ok(())
    };
    for device in devices {
        let rows: Vec<_> = points.iter().filter(|p| &p.device == device).collect();
        let state = rows
            .iter()
            .map(|p| {
                format!(
                    "{}:{}:{}:{}:{}",
                    p.address, p.name, p.unit, p.class, p.confirmed
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        if rows.iter().all(|p| p.name.is_empty()) {
            add(device, None, "names", &state)?;
        }
        if rows.iter().all(|p| p.class.is_empty()) {
            add(device, None, "kind", &state)?;
        }
        let addresses: BTreeSet<_> = rows
            .iter()
            .filter(|p| !p.name.is_empty())
            .map(|p| &p.address)
            .collect();
        for address in addresses {
            if rows
                .iter()
                .filter(|p| &p.address == address)
                .all(|p| p.unit.is_empty())
            {
                add(device, Some(address), "units", &state)?;
            }
        }
    }
    for revision in revisions.iter().filter(|r| r.claims.is_empty()) {
        add(
            "device not known",
            Some(&revision.digest),
            "reader",
            &revision.file_type,
        )?;
    }
    Ok(out)
}
/// Suggestions require an explicit, confirmed classification shared with the
/// target and an exact point identity. No guessing from names or arrival order.
pub fn peers(request: &Missing, points: &[Point]) -> Vec<Candidate> {
    let classes: BTreeSet<_> = points
        .iter()
        .filter(|p| p.device == request.device && p.confirmed && !p.class.is_empty())
        .map(|p| &p.class)
        .collect();
    points
        .iter()
        .filter(|p| {
            p.device != request.device
                && p.confirmed
                && classes.contains(&p.class)
                && request.address.as_ref().is_none_or(|a| a == &p.address)
        })
        .map(|p| Candidate {
            device: p.device.clone(),
            address: p.address.clone(),
            name: p.name.clone(),
            unit: p.unit.clone(),
        })
        .collect()
}

/// Bind one suggested point to its parent missing line and exact confirmed peer.
pub fn candidate_request(parent: &Missing, candidate: &Candidate) -> Result<Missing, String> {
    let mut request = parent.clone();
    request.address = Some(candidate.address.clone());
    request.id = hash(&serde_json::to_vec(&(&parent.id, candidate)).map_err(|e| e.to_string())?);
    Ok(request)
}
