//! An environment's trust list: the export keys whose files it believes
//! (`promotion-trust.yaml` at the root of its working tree, reviewed like everything there).
use crate::file::Trust;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    keys: Vec<Key>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Key {
    id: String,
    public: String,
}

/// The trust list's file name at a working tree's root.
pub const FILE: &str = "promotion-trust.yaml";

/// Read a trust list; each key's id must be its public key's id.
///
/// # Errors
/// Not strict YAML of this shape, a key that is not 32 bytes of hex, or an id that does not
/// match its key.
pub fn read(text: &str, limits: kyubi_strict::Limits) -> Result<Trust, String> {
    let list: List =
        kyubi_strict::load(text, kyubi_strict::Format::Yaml, limits).map_err(|e| e.to_string())?;
    let mut keys = Vec::new();
    for key in list.keys {
        let public = kyubi_fs::hex::decode(&key.public)
            .filter(|p| p.len() == 32)
            .ok_or_else(|| format!("key {}: not an Ed25519 public key", key.id))?;
        if crate::key::id_of(&public) != key.id {
            return Err(format!("key {}: the id is not its key's", key.id));
        }
        keys.push((key.id, public));
    }
    Ok(Trust(keys))
}
