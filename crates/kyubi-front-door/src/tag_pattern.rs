//! Site › Tags, built the same way for a real box and the simulator: the naming pattern read
//! from the tag names (kyubi-syntax), the pattern as the person has it on screen, how many
//! waiting tags fit it, and a page of tags with where each is or would be placed. Placing goes
//! through the mapping's review and apply; this only reads.
use kyubi_engine_api as api;
use kyubi_syntax::pattern::{Named, Pattern, Position, Reading, read};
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
    /// The schema's place levels, top first (site … equipment, then the measure's level).
    pub hierarchy: &'a [String],
    /// What the dictionary reads in one value, if anything.
    pub measure: &'a dyn Fn(&str) -> Option<api::MeasureProposal>,
}

/// Whether `value` is named like `level` (`AREA3`, `Area-3` for `area`; not `Areal`).
fn named_like(value: &str, level: &str) -> bool {
    let lower = value.to_lowercase();
    lower
        .strip_prefix(&level.to_lowercase())
        .is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphabetic()))
}

fn proposal(role: &str, reason: String, confidence: &str) -> Option<api::PositionProposal> {
    Some(api::PositionProposal {
        role: role.to_owned(),
        reason,
        confidence: confidence.to_owned(),
    })
}

/// Kyubi's proposal of each position's level, from what the names show: a position named
/// like a level is that level; the last one is what is measured; the one with the most
/// values is the machine; one value in every name is the site, or tells nothing apart; a few
/// values fill the levels between. Levels stay in the schema's order, top first.
pub fn propose(reading: &Reading, hierarchy: &[String]) -> Vec<Option<api::PositionProposal>> {
    let n = reading.positions.len();
    let mut out: Vec<Option<api::PositionProposal>> = vec![None; n];
    let mut level: Vec<Option<usize>> = vec![None; n];
    let (Some(last), true) = (hierarchy.len().checked_sub(1), n > 0) else {
        return out;
    };
    let taken = |level: &[Option<usize>], k: usize| level.contains(&Some(k));
    level[n - 1] = Some(last);
    out[n - 1] = proposal(
        &hierarchy[last],
        "the last part of every name: what is measured".into(),
        "high",
    );
    for (i, learned) in reading.positions.iter().enumerate().take(n - 1) {
        let total: u64 = learned.values.iter().map(|v| v.count).sum();
        let found = (0..last).filter(|k| !taken(&level, *k)).find(|k| {
            let like: u64 = learned
                .values
                .iter()
                .filter(|v| named_like(&v.value, &hierarchy[*k]))
                .map(|v| v.count)
                .sum();
            total > 0 && like * 2 > total
        });
        if let Some(k) = found {
            level[i] = Some(k);
            let example = learned.values.first().map_or("", |v| v.value.as_str());
            out[i] = proposal(
                &hierarchy[k],
                format!("its values are named like the level: {example}"),
                "high",
            );
        }
    }
    if let Some(machine) = last.checked_sub(1).filter(|k| !taken(&level, *k))
        && let Some(i) = (0..n - 1)
            .filter(|i| level[*i].is_none() && reading.positions[*i].distinct > 1)
            .max_by_key(|i| (reading.positions[*i].distinct, *i))
    {
        let d = reading.positions[i].distinct;
        level[i] = Some(machine);
        out[i] = proposal(
            &hierarchy[machine],
            format!("{d} different values, the most of any part: the machines"),
            if d >= 3 { "medium" } else { "low" },
        );
    }
    for i in 0..n - 1 {
        if level[i].is_some() {
            continue;
        }
        let above = level[..i].iter().flatten().max().map_or(0, |k| k + 1);
        let below = level[i + 1..]
            .iter()
            .flatten()
            .min()
            .copied()
            .unwrap_or(last);
        let free = (above..below).find(|k| !taken(&level, *k));
        let d = reading.positions[i].distinct;
        out[i] = match (free, d) {
            (Some(k), 1) => {
                level[i] = Some(k);
                proposal(
                    &hierarchy[k],
                    "the same in every name: the whole site".into(),
                    "medium",
                )
            }
            (Some(k), _) => {
                level[i] = Some(k);
                proposal(
                    &hierarchy[k],
                    format!("few values ({d}): a {}", hierarchy[k]),
                    "low",
                )
            }
            (None, 1) => proposal(
                "",
                "the same in every name: it tells no tag apart".into(),
                "medium",
            ),
            (None, _) => proposal("", "no level is left between its neighbours".into(), "low"),
        };
    }
    out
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
        .map_err(|_| api::Error::from(api::Reason::PatternInvalid))?;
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
    // Kyubi's first reading: each value meaning itself, each position at the level Kyubi
    // proposes, for a person to confirm or change: from what the names show, else from how the
    // sources' packages build their names (their naming profile, else the position's shape).
    let mut proposals = propose(&reading, ask.hierarchy);
    if proposals.iter().any(Option::is_none) {
        let levels: Vec<String> = ask.levels.iter().map(|l| l.column.clone()).collect();
        let by_profile =
            kyubi_syntax::roles::propose(&reading, &levels, ask.profile, &ask.settings.roles);
        let mut taken: std::collections::BTreeSet<String> =
            proposals.iter().flatten().map(|p| p.role.clone()).collect();
        for (slot, p) in proposals.iter_mut().zip(by_profile) {
            if slot.is_none() && !p.role.is_empty() && taken.insert(p.role.clone()) {
                *slot = proposal(&p.role, p.why, "medium");
            }
        }
    }
    let pattern = match ask.pattern {
        Some(sent) => pattern(sent, ask.settings)?,
        None => {
            let mut first = reading.proposed();
            for (position, proposed) in first.positions.iter_mut().zip(&proposals) {
                if let Some(p) = proposed {
                    position.role.clone_from(&p.role);
                }
            }
            first
        }
    };
    let measured = ask.hierarchy.last();
    let positions = reading
        .positions
        .iter()
        .zip(&pattern.positions)
        .zip(proposals)
        .map(|((learned, chosen), proposal)| api::PatternColumn {
            role: chosen.role.clone(),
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
                    measure: (Some(&chosen.role) == measured)
                        .then(|| (ask.measure)(&v.value))
                        .flatten(),
                })
                .collect(),
            not_shown: learned.not_shown,
            proposal,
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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Sparkplug-style names (EXAMPLE values): each position gets a level, with its reason.
    #[test]
    fn positions_of_slash_names_are_proposed_in_the_schema_order() {
        let mut names = Vec::new();
        for (machine, signals) in [
            ("DEV1", ["PV", "busVoltage", "frequency"]),
            ("DEV2", ["PV", "busVoltage", "frequency"]),
            ("MAA2", ["PV", "actuDayRunTime", "frequency"]),
        ] {
            for signal in signals {
                names.push(format!("Group/Site/PLC1/AREA3/{machine}/{signal}"));
            }
        }
        let named: Vec<Named<'_>> = names
            .iter()
            .map(|name| Named { name, unit: None })
            .collect();
        let settings = kyubi_syntax::Settings::shipped();
        let reading = read(&named, &settings).unwrap();
        assert_eq!(reading.positions.len(), 6);
        let hierarchy: Vec<String> = ["site", "area", "unit", "equipment", "signal"]
            .map(str::to_owned)
            .to_vec();
        let proposed = propose(&reading, &hierarchy);
        let roles: Vec<&str> = proposed
            .iter()
            .map(|p| p.as_ref().unwrap().role.as_str())
            .collect();
        assert_eq!(roles, ["", "site", "", "area", "equipment", "signal"]);
        for p in proposed.iter().flatten() {
            assert!(!p.reason.is_empty() && !p.confidence.is_empty(), "{p:?}");
        }
        assert_eq!(proposed[3].as_ref().unwrap().confidence, "high");
        assert!(
            proposed[4]
                .as_ref()
                .unwrap()
                .reason
                .contains("3 different values")
        );
        // Without a word that names a level, one value in every name is the site.
        let plain: Vec<String> = names.iter().map(|n| n.replace("Site", "Plant1")).collect();
        let named: Vec<Named<'_>> = plain
            .iter()
            .map(|name| Named { name, unit: None })
            .collect();
        let proposed = propose(&read(&named, &settings).unwrap(), &hierarchy);
        let roles: Vec<&str> = proposed
            .iter()
            .map(|p| p.as_ref().unwrap().role.as_str())
            .collect();
        assert_eq!(roles, ["site", "", "", "area", "equipment", "signal"]);
        // A schema with no levels proposes nothing.
        assert!(propose(&reading, &[]).iter().all(Option::is_none));
    }
}
