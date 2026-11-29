//! How a published message is spelled under a signed output map: the topic levels and the
//! payload key of each role. The publisher writes with it and anything generated to read what
//! is published (a screen subscribing to live values) takes it from here, so the format has one
//! copy.
use std::collections::{BTreeMap, BTreeSet};

use crate::Topics;

/// The parts of a publication layout a reader needs: topic levels and role -> payload key.
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
pub struct Wire {
    /// Topic level spellings.
    pub topics: Topics,
    /// Role -> emitted payload key.
    pub keys: BTreeMap<String, String>,
}

impl Wire {
    /// The shipped publication layout (`config/publication-layout.toml`).
    ///
    /// # Errors
    /// The shipped file does not parse.
    pub fn shipped() -> Result<Self, String> {
        toml::from_str(include_str!("../../../config/publication-layout.toml"))
            .map_err(|e| e.to_string())
    }
}

/// `keys` under a signed map's lines, each given as (central part, field): a line naming a
/// central part respells the payload key of every role that carries it (data,
/// `central-roles.toml`); the key is the field after its last `.`.
///
/// # Errors
/// A line gives an empty key, or two roles end up with the same key.
pub fn mapped_keys<'a>(
    keys: &BTreeMap<String, String>,
    lines: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Result<BTreeMap<String, String>, String> {
    let roles: BTreeMap<String, Vec<String>> =
        toml::from_str(include_str!("../central-roles.toml")).map_err(|e| e.to_string())?;
    let mut keys = keys.clone();
    for (part, field) in lines {
        let Some(carried) = roles.get(part) else {
            continue;
        };
        let key = field.rsplit_once('.').map_or(field, |(_, k)| k);
        if key.is_empty() {
            return Err(format!(
                "contract line `{part} -> {field}` names no payload key"
            ));
        }
        for role in carried {
            if let Some(slot) = keys.get_mut(role) {
                key.clone_into(slot);
            }
        }
    }
    let mut seen = BTreeSet::new();
    if let Some(twice) = keys.values().find(|k| !seen.insert(*k)) {
        return Err(format!("contract lines give payload key `{twice}` twice"));
    }
    Ok(keys)
}

/// What a payload spelled with `keys` (as [`mapped_keys`] gives them) really holds: each
/// central part a role of it carries, with the payload key that holds it. A line is held only
/// where its part is carried under the key its field gives, so of two lines for one part only
/// the last (the one [`mapped_keys`] kept) is.
///
/// # Errors
/// The shipped central roles do not read.
pub fn emitted(keys: &BTreeMap<String, String>) -> Result<BTreeSet<(String, String)>, String> {
    let roles: BTreeMap<String, Vec<String>> =
        toml::from_str(include_str!("../central-roles.toml")).map_err(|e| e.to_string())?;
    Ok(roles
        .into_iter()
        .flat_map(|(part, carried)| {
            carried
                .into_iter()
                .filter_map(|role| keys.get(&role).cloned())
                .map(move |key| (part.clone(), key))
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_wire_reads_and_a_line_respells_only_its_roles() {
        let wire = Wire::shipped().unwrap();
        let roles: BTreeMap<String, Vec<String>> =
            toml::from_str(include_str!("../central-roles.toml")).unwrap();
        let (part, carried) = roles
            .iter()
            .find(|(_, r)| r.iter().all(|r| wire.keys.contains_key(r)) && !r.is_empty())
            .unwrap();
        let field = format!("readings.{}", "renamed_key");
        let keys = mapped_keys(&wire.keys, [(part.as_str(), field.as_str())]).unwrap();
        for (role, key) in &keys {
            if carried.contains(role) {
                assert_eq!(key, "renamed_key");
            } else {
                assert_eq!(key, &wire.keys[role]);
            }
        }
        assert!(mapped_keys(&wire.keys, [(part.as_str(), "readings.")]).is_err());
    }
}
