//! Reading an export back (a SCADA tag export, say) as naming evidence: a tree of folders and
//! items in JSON, read as the pack declares (`[import]`: the key of children, of a name, what
//! makes a folder, which keys are evidence and of what), never by vendor code. Each item gives a
//! `tag` (its path) and one piece of evidence per declared field, with its place in the file
//! (a JSON pointer). A person confirms; nothing here changes the model.
use crate::{Error, Limits, fail};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

/// What makes an item a folder.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Folder {
    /// The key it is told by.
    pub key: String,
    /// The value that makes it a folder.
    pub equals: String,
}

/// One field read as evidence.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldSpec {
    /// The evidence's kind (`address`, `unit`, `low`, `high`, `encoding`…).
    pub kind: String,
    /// The item's key it is read from.
    pub key: String,
    /// A map of the pack read backwards (the target's word back to Kyubi's value).
    #[serde(default)]
    pub unmap: Option<String>,
}

/// How an export is read.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    /// The key holding an item's children.
    pub children: String,
    /// The key holding an item's name.
    pub name: String,
    /// What makes an item a folder.
    pub folder: Folder,
    /// The fields read as evidence.
    #[serde(rename = "field")]
    pub fields: Vec<FieldSpec>,
}

/// One piece of evidence, with where in the file it was read.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Evidence {
    /// `tag` (the item's path), or a field's kind.
    pub kind: String,
    /// The item's path (folders and name joined with `/`).
    pub subject: String,
    /// What it says.
    pub value: String,
    /// Where: the item's JSON pointer.
    pub place: String,
}

fn text(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// Read `bytes` as `spec` says.
///
/// # Errors
/// Not JSON, larger than a file may be, nested deeper or holding more items than the limits,
/// or an item whose name is missing, not text, or holds a `/` or a control character.
pub fn read(
    spec: &Spec,
    unmaps: &BTreeMap<String, BTreeMap<String, Option<String>>>,
    bytes: &[u8],
    limits: Limits,
) -> Result<Vec<Evidence>, Error> {
    if bytes.len() > limits.file_bytes {
        return Err(fail!(
            "the export is larger than {} bytes",
            limits.file_bytes
        ));
    }
    // serde_json refuses nesting past its own 128 levels; the import's limit is checked below.
    let root: Value =
        serde_json::from_slice(bytes).map_err(|e| fail!("the export is not JSON: {e}"))?;
    let mut out = Vec::new();
    let mut items = 0_usize;
    walk(spec, unmaps, &root, "", "", 0, limits, &mut items, &mut out)?;
    out.sort();
    out.dedup();
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn walk(
    spec: &Spec,
    unmaps: &BTreeMap<String, BTreeMap<String, Option<String>>>,
    item: &Value,
    parent: &str,
    pointer: &str,
    depth: usize,
    limits: Limits,
    items: &mut usize,
    out: &mut Vec<Evidence>,
) -> Result<(), Error> {
    if depth > limits.import_depth {
        return Err(fail!(
            "the export nests deeper than {} folders",
            limits.import_depth
        ));
    }
    *items += 1;
    if *items > limits.import_items {
        return Err(fail!(
            "the export holds more than {} items",
            limits.import_items
        ));
    }
    let Value::Object(fields) = item else {
        return Err(fail!("{pointer}: an item is a JSON object"));
    };
    let name = fields
        .get(&spec.name)
        .and_then(Value::as_str)
        .filter(|n| !n.is_empty() && !n.contains('/') && !n.chars().any(char::is_control))
        .ok_or_else(|| {
            fail!(
                "{pointer}: an item's {} is plain text without '/'",
                spec.name
            )
        })?;
    // The export's own top folder is the site: its children's paths start below it.
    let path = match (depth, parent.is_empty()) {
        (0, _) => String::new(),
        (_, true) => name.to_owned(),
        (_, false) => format!("{parent}/{name}"),
    };
    let folder =
        fields.get(&spec.folder.key).and_then(Value::as_str) == Some(spec.folder.equals.as_str());
    if folder {
        if let Some(children) = fields.get(&spec.children) {
            let Value::Array(children) = children else {
                return Err(fail!(
                    "{pointer}/{}: a folder's children are a list",
                    spec.children
                ));
            };
            for (at, child) in children.iter().enumerate() {
                let here = format!("{pointer}/{}/{at}", spec.children);
                walk(
                    spec,
                    unmaps,
                    child,
                    &path,
                    &here,
                    depth + 1,
                    limits,
                    items,
                    out,
                )?;
            }
        }
        return Ok(());
    }
    let place = if pointer.is_empty() {
        "/".to_owned()
    } else {
        pointer.to_owned()
    };
    out.push(Evidence {
        kind: "tag".into(),
        subject: path.clone(),
        value: name.to_owned(),
        place: place.clone(),
    });
    for field in &spec.fields {
        let Some(value) = fields.get(&field.key).and_then(text) else {
            continue;
        };
        let value = match &field.unmap {
            Some(map) => match unmaps.get(map).and_then(|m| m.get(&value)) {
                Some(Some(kyubi)) => kyubi.clone(),
                // Unknown or shared by two Kyubi values: no evidence rather than a guess.
                _ => continue,
            },
            None => value,
        };
        if value.chars().any(char::is_control) {
            continue;
        }
        out.push(Evidence {
            kind: field.kind.clone(),
            subject: path.clone(),
            value,
            place: place.clone(),
        });
    }
    Ok(())
}
