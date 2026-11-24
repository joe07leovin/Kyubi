//! Site › Tags, built the same way for a real box and the simulator: the naming pattern read
//! from the tag names (kyubi-syntax), the pattern as the person has it on screen, how many
//! waiting tags fit it, and a page of tags with where each is or would be placed. Placing goes
//! through the mapping's review and apply; this only reads.
use kyubi_engine_api as api;
use kyubi_syntax::pattern::{Named, Pattern, Position, read};
use sha2::{Digest as _, Sha256};
use std::num::NonZeroUsize;

/// One tag as the screen needs it.
#[derive(Debug, Clone)]
pub struct Item {
    /// Identity.
    pub tag: api::TagRef,
    /// The source's own name.
    pub name: String,
    /// Its unit, when the mapping knows it.
    pub unit: Option<String>,
    /// Whether its place is confirmed.
    pub placed: bool,
    /// Kyubi's guess of its place, level by level (empty when none).
    pub place: Vec<String>,
    /// Its confirmed place, by level (schema column), when placed.
    pub cells: Vec<(String, String)>,
    /// Why Kyubi guessed that place, in words (empty when no guess).
    pub why: String,
    /// Its newest value as text with its unit.
    pub last: Option<String>,
    /// When it was read.
    pub at_ms: Option<i64>,
}

/// Everything the view needs besides the tags.
pub struct Ask<'a> {
    /// The pattern as on screen, if sent.
    pub pattern: Option<&'a api::NamePattern>,
    /// Which tags to list.
    pub show: api::TagShow,
    /// Words to look for.
    pub search: Option<&'a str>,
    /// Continuation.
    pub after: Option<&'a api::Name>,
    /// Page size.
    pub limit: NonZeroUsize,
    /// The schema's levels.
    pub levels: &'a [api::ColumnView],
    /// How the sources' packages build their names, when one profile covers every tag.
    pub profile: Option<&'a kyubi_syntax::roles::Profile>,
    /// Ways to confirm.
    pub evidence: &'a [api::EvidenceView],
    /// Syntax settings (bounds).
    pub settings: &'a kyubi_syntax::Settings,
    /// The mapping view a placing is reviewed against.
    pub view: api::Digest,
}

/// The digest of exactly these tags, as a placing names them.
pub fn digest<'a>(tags: impl IntoIterator<Item = &'a api::TagRef>) -> api::Digest {
    let mut lines: Vec<String> = tags
        .into_iter()
        .map(|t| format!("{}\t{}", t.device, t.address))
        .collect();
    lines.sort();
    api::Digest(kyubi_core::Hash32::from_bytes(
        Sha256::digest(lines.join("\n").as_bytes()).into(),
    ))
}

/// The engine's pattern as the syntax engine's, checked.
///
/// # Errors
/// The pattern is refused by the syntax settings.
pub fn pattern(
    sent: &api::NamePattern,
    settings: &kyubi_syntax::Settings,
) -> Result<Pattern, api::Error> {
    let pattern = Pattern {
        separator: sent.separator.clone(),
        positions: sent
            .positions
            .iter()
            .map(|p| Position {
                role: p.role.clone(),
                typed: p.typed,
                meanings: p.meanings.clone(),
            })
            .collect(),
    };
    pattern
        .check(settings)
        .map_err(|_| api::Error::InvalidRequest)?;
    Ok(pattern)
}

fn to_api(pattern: &Pattern) -> api::NamePattern {
    api::NamePattern {
        separator: pattern.separator.clone(),
        positions: pattern
            .positions
            .iter()
            .map(|p| api::PatternPosition {
                role: p.role.clone(),
                typed: p.typed,
                meanings: p.meanings.clone(),
            })
            .collect(),
    }
}

/// The waiting tags that fit `pattern`.
pub fn fitting<'a>(items: &'a [Item], pattern: &Pattern) -> Vec<&'a Item> {
    items
        .iter()
        .filter(|i| !i.placed && pattern.place(&i.name).is_ok())
        .collect()
}

/// Site › Tags.
///
/// # Errors
/// The pattern sent is refused, the names have no pattern, or the continuation is stale.
pub fn view(items: &[Item], ask: &Ask<'_>) -> Result<api::TagPatternView, api::Error> {
    let named: Vec<Named<'_>> = items
        .iter()
        .map(|i| Named {
            name: &i.name,
            unit: i.unit.as_deref(),
        })
        .collect();
    let reading = read(&named, ask.settings).ok_or(api::Error::NotFound)?;
    // Kyubi's first reading: each value meaning itself, and each position the level proposed
    // for it (the sources' naming profile, else its shape); only a person's placing confirms.
    let mut proposals: Vec<Option<String>> = vec![None; reading.positions.len()];
    let pattern = match ask.pattern {
        Some(sent) => pattern(sent, ask.settings)?,
        None => {
            let mut first = reading.proposed();
            let levels: Vec<String> = ask.levels.iter().map(|l| l.column.clone()).collect();
            let proposed =
                kyubi_syntax::roles::propose(&reading, &levels, ask.profile, &ask.settings.roles);
            for ((position, slot), p) in
                first.positions.iter_mut().zip(&mut proposals).zip(proposed)
            {
                if !p.role.is_empty() {
                    position.role = p.role;
                    *slot = Some(p.why);
                }
            }
            first
        }
    };
    let positions = reading
        .positions
        .iter()
        .zip(&pattern.positions)
        .zip(&proposals)
        .map(|((learned, chosen), why)| api::PatternColumn {
            role: chosen.role.clone(),
            proposed: why.clone(),
            typed: learned.typed,
            distinct: learned.distinct,
            values: learned
                .values
                .iter()
                .map(|v| api::PatternValue {
                    value: v.value.clone(),
                    meaning: chosen.meanings.get(&v.value).cloned().unwrap_or_default(),
                    count: v.count,
                    unit: v.unit.clone(),
                })
                .collect(),
            not_shown: learned.not_shown,
        })
        .collect();
    let fits: Vec<bool> = items
        .iter()
        .map(|i| pattern.place(&i.name).is_ok())
        .collect();
    let fit: Vec<&Item> = items
        .iter()
        .zip(&fits)
        .filter(|(i, f)| !i.placed && **f)
        .map(|(i, _)| i)
        .collect();
    let placed = items.iter().filter(|i| i.placed).count() as u64;
    let words = ask
        .search
        .map(str::to_lowercase)
        .filter(|w| !w.trim().is_empty());
    let mut rows: Vec<api::PatternRow> = items
        .iter()
        .zip(&fits)
        .filter(|(i, f)| match ask.show {
            api::TagShow::All => true,
            api::TagShow::Placed => i.placed,
            api::TagShow::Waiting => !i.placed,
            api::TagShow::Fit => !i.placed && **f,
            api::TagShow::Misfit => !i.placed && !**f,
        })
        .map(|(i, f)| {
            let (place, why) = match (i.placed, pattern.place(&i.name)) {
                // Placed: as stored, in the pattern's order of levels (the others when it names none).
                (true, _) => {
                    let ordered: Vec<String> = pattern
                        .positions
                        .iter()
                        .filter_map(|q| {
                            i.cells
                                .iter()
                                .find(|(c, _)| !q.role.is_empty() && c == &q.role)
                        })
                        .map(|(_, v)| v.clone())
                        .collect();
                    let place = if ordered.is_empty() {
                        i.cells.iter().map(|(_, v)| v.clone()).collect()
                    } else {
                        ordered
                    };
                    (place, "placed".to_owned())
                }
                (false, Ok(at)) => (
                    at.into_iter().map(|(_, m)| m).collect(),
                    "fits pattern".to_owned(),
                ),
                (false, Err(misfit)) if i.why.is_empty() => (i.place.clone(), misfit.to_string()),
                (false, Err(_)) => (i.place.clone(), i.why.clone()),
            };
            api::PatternRow {
                tag: i.tag.clone(),
                name: i.name.clone(),
                placed: i.placed,
                fits: *f,
                place,
                why,
                last: i.last.clone(),
                at_ms: i.at_ms,
            }
        })
        .filter(|r| {
            words.as_ref().is_none_or(|w| {
                r.name.to_lowercase().contains(w.as_str())
                    || r.place.join(" ").to_lowercase().contains(w.as_str())
            })
        })
        .collect();
    rows.sort_by(|a, b| (!a.fits, &a.name).cmp(&(!b.fits, &b.name)));
    let listed = rows.len();
    let start = match ask.after {
        None => 0,
        Some(name) => name
            .as_str()
            .parse::<usize>()
            .ok()
            .filter(|n| *n <= listed)
            .ok_or(api::Error::NotFound)?,
    };
    let end = start.saturating_add(ask.limit.get()).min(listed);
    let next = (end < listed)
        .then(|| api::Name::new(end.to_string()))
        .transpose()?;
    let mut sources: Vec<String> = items.iter().map(|i| i.tag.device.clone()).collect();
    sources.sort();
    sources.dedup();
    Ok(api::TagPatternView {
        view: ask.view,
        example: reading.example,
        patterned: reading.patterned,
        sources,
        levels: ask.levels.to_vec(),
        pattern: to_api(&pattern),
        positions,
        total: items.len() as u64,
        placed,
        waiting: items.len() as u64 - placed,
        fit: fit.len() as u64,
        fit_digest: digest(fit.iter().map(|i| &i.tag)),
        misfit: items.len() as u64 - placed - fit.len() as u64,
        evidence: ask.evidence.to_vec(),
        rows: api::Page {
            items: rows.drain(start..end).collect(),
            next,
        },
        listed: listed as u64,
    })
}
