//! Readable SQL table names (`assets_current`, `parts_history`): part of the contract. The rules a
//! name must meet are settings (`[names]`); each database's own length and words are in its SQL
//! profile and checked again by the output. A suffix is added only when two contracts in one
//! database would clash, and the contract says why.
use crate::{Contract, NameSettings, Refused};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// A name a table may have: allowed characters only, not too long, not a reserved word. Nothing
/// else (quotes, spaces, dots, `;`, other scripts) ever reaches a statement.
///
/// # Errors
/// Why the name is refused, in plain words.
pub(crate) fn check(name: &str, rules: &NameSettings) -> Result<(), Refused> {
    let shown: String = name.chars().take(rules.max_chars).collect();
    let mut chars = name.chars();
    let starts = chars.next().is_some_and(|c| rules.first.contains(c));
    if !starts || !chars.all(|c| rules.rest.contains(c)) {
        return Err(Refused::new(format!(
            "table name `{shown}`: only {} to start and {} after",
            rules.first, rules.rest
        )));
    }
    if name.chars().count() > rules.max_chars {
        return Err(Refused::new(format!(
            "table name `{shown}`: longer than {} characters",
            rules.max_chars
        )));
    }
    if rules.reserved.contains(name) {
        return Err(Refused::new(format!(
            "table name `{name}`: a reserved word"
        )));
    }
    Ok(())
}

/// A table role: `<entity>.<current|history|ids>`, lower-case words.
///
/// # Errors
/// Not of that shape.
pub(crate) fn role(role: &str) -> Result<(), Refused> {
    let word = |w: &str| {
        !w.is_empty()
            && w.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    };
    match role.split_once('.') {
        Some((entity, kind)) if word(entity) && ["current", "history", "ids"].contains(&kind) => {
            Ok(())
        }
        _ => Err(Refused::new(format!(
            "table role `{role}`: not <entity>.current, .history or .ids"
        ))),
    }
}

/// `name` made distinct for `output`: the output's digest as a suffix, the name cut to fit.
pub(crate) fn suffixed(name: &str, output: &str, rules: &NameSettings) -> String {
    let digest = kyubi_fs::hex::encode(&Sha256::digest(output.as_bytes()));
    let suffix = &digest[..rules.suffix_chars.min(digest.len())];
    let room = rules.max_chars.saturating_sub(suffix.len() + 1);
    let stem: String = name.chars().take(room).collect();
    format!("{stem}_{suffix}")
}

/// Whether two outputs write into one database: the same package and the same settings, apart
/// from those the settings say do not pick the database.
#[must_use]
pub fn same_database(
    a: (&str, &BTreeMap<String, String>),
    b: (&str, &BTreeMap<String, String>),
    rules: &NameSettings,
) -> bool {
    let picks = |s: &BTreeMap<String, String>| -> BTreeMap<String, String> {
        s.iter()
            .filter(|(k, _)| !rules.own_settings.contains(*k))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    };
    a.0 == b.0 && picks(a.1) == picks(b.1)
}

/// The table names other contracts in the same database already hold: name to output.
#[must_use]
pub fn taken<'a>(others: impl IntoIterator<Item = &'a Contract>) -> BTreeMap<String, String> {
    others
        .into_iter()
        .flat_map(|c| c.table.iter().map(|t| (t.name.clone(), c.output.clone())))
        .collect()
}
