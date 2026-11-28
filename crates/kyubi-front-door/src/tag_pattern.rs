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
    /// Why its source's signed inbound contract keeps it waiting ("contract broken: ..."),
    /// when it does: it never fits, so it is never placed by the pattern.
    pub held: Option<String>,
    /// The same guess with each value's level (schema column), when Kyubi knows it: what an
    /// inbound contract proposal pins a messy name by.
    pub guessed: Vec<(String, String)>,
    /// Its confirmed place, by level (schema column), when placed.
    pub cells: Vec<(String, String)>,
    /// Why Kyubi guessed that place, in words (empty when no guess).
    pub why: String,
    /// Evidence weight of a placement suggestion.
    pub confidence: Option<u8>,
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
    /// The levels a tag cannot be placed without that the site has no value for, by field.
    pub needed: &'a [String],
    /// How people name the levels the site gives one value for (shown as a reason).
    pub site_wide: &'a [String],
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

/// Kyubi's proposal of each position's level, from the schema's data and the names alone (no
/// level is known by name here): the last position is what is measured (the schema's last
/// level); the positions before it take the schema's other levels in order, right-aligned, so
/// the levels nearest the measure sit nearest it. With fewer positions than levels, a level the
/// site already has a value for or one the schema does not require is left out first, from the
/// top; a required level left over is missing (`missing`). Positions left of the chain are
/// ignored: one value in every name is the site's own (`site_wide`, the levels the site names
/// once), else it tells no tag apart.
pub fn propose(
    reading: &Reading,
    hierarchy: &[String],
    needed: &[String],
    site_wide: &[String],
) -> Vec<Option<api::PositionProposal>> {
    let n = reading.positions.len();
    let mut out: Vec<Option<api::PositionProposal>> = vec![None; n];
    let (Some(last), true) = (hierarchy.len().checked_sub(1), n > 0) else {
        return out;
    };
    out[n - 1] = proposal(
        &hierarchy[last],
        "the last part of every name: what is measured".into(),
        "high",
    );
    let before = n - 1;
    // The levels to place, top first; dropped from the top while they outnumber the positions.
    let mut chain: Vec<usize> = (0..last).collect();
    while chain.len() > before {
        match chain.iter().position(|k| !needed.contains(&hierarchy[*k])) {
            Some(at) => {
                chain.remove(at);
            }
            None => {
                chain.drain(..chain.len() - before);
            }
        }
    }
    let start = before - chain.len();
    for (offset, k) in chain.iter().enumerate() {
        let at = start + offset;
        let learned = &reading.positions[at];
        let d = learned.distinct;
        let total: u64 = learned.values.iter().map(|v| v.count).sum();
        let like: u64 = learned
            .values
            .iter()
            .filter(|v| named_like(&v.value, &hierarchy[*k]))
            .map(|v| v.count)
            .sum();
        out[at] = proposal(
            &hierarchy[*k],
            if total > 0 && like * 2 > total {
                let example = learned.values.first().map_or("", |v| v.value.as_str());
                format!("its values are named like the level: {example}")
            } else {
                format!(
                    "part {} of {n}, where the schema's {} level stands ({d} {})",
                    at + 1,
                    hierarchy[*k],
                    if d == 1 { "value" } else { "values" }
                )
            },
            if total > 0 && like * 2 > total {
                "high"
            } else {
                "medium"
            },
        );
    }
    for (at, slot) in out.iter_mut().enumerate().take(start) {
        let learned = &reading.positions[at];
        *slot = if learned.distinct == 1 {
            let value = learned.values.first().map_or("", |v| v.value.as_str());
            proposal(
                "",
                if site_wide.is_empty() {
                    format!("the same in every name ({value}): it tells no tag apart")
                } else {
                    format!(
                        "the same in every name ({value}): the site's own {}, given once in set-up",
                        site_wide.join(" or ")
                    )
                },
                "medium",
            )
        } else {
            proposal(
                "",
                "before the levels the schema has: not placed".into(),
                "low",
            )
        };
    }
    out
}

/// The levels a tag cannot be placed without that the pattern does not fill: `needed` (the
/// schema's required levels the site has no value for) less the pattern's levels.
pub fn missing(
    pattern: &Pattern,
    needed: &[String],
    levels: &[api::ColumnView],
) -> Vec<api::ColumnView> {
    needed
        .iter()
        .filter(|field| !pattern.positions.iter().any(|p| &p.role == *field))
        .map(|field| {
            levels
                .iter()
                .find(|l| &l.column == field)
                .cloned()
                .unwrap_or_else(|| api::ColumnView {
                    column: field.clone(),
                    header: field.clone(),
                })
        })
        .collect()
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
        .filter(|i| !i.placed && i.held.is_none() && pattern.place(&i.name).is_ok())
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
    let mut proposals = propose(&reading, ask.hierarchy, ask.needed, ask.site_wide);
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
        .map(|i| i.held.is_none() && pattern.place(&i.name).is_ok())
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
                (false, _) if i.held.is_some() => {
                    (i.place.clone(), i.held.clone().unwrap_or_default())
                }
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
                confidence: i.confidence,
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
    let missing = missing(&pattern, ask.needed, ask.levels);
    let mut group_counts = std::collections::BTreeMap::new();
    // Interleave placement groups before paging, preserving the name order in each.
    let mut ranked: Vec<_> = rows
        .into_iter()
        .map(|row| {
            let group = if row.placed {
                "placed"
            } else if !missing.is_empty() || row.place.is_empty() {
                "needs"
            } else if row.fits {
                "fit"
            } else {
                "suggested"
            };
            let count = group_counts.entry(group.to_owned()).or_insert(0u64);
            let rank = *count;
            *count += 1;
            (rank, row)
        })
        .collect();
    ranked.sort_by_key(|(rank, _)| *rank);
    let listed = ranked.len();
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
        group_counts,
        view: ask.view,
        example: reading.example,
        patterned: reading.patterned,
        sources,
        levels: ask.levels.to_vec(),
        missing,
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
            items: ranked.drain(start..end).map(|(_, row)| row).collect(),
            next,
        },
        listed: listed as u64,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn reading_of(names: &[String]) -> Reading {
        let named: Vec<Named<'_>> = names
            .iter()
            .map(|name| Named { name, unit: None })
            .collect();
        read(&named, &kyubi_syntax::Settings::shipped()).unwrap()
    }

    fn roles(proposed: &[Option<api::PositionProposal>]) -> Vec<String> {
        proposed
            .iter()
            .map(|p| p.as_ref().unwrap().role.clone())
            .collect()
    }

    /// EXAMPLE names of `parts` positions: one value in the first ones, then a few, then many.
    fn names(prefix: &[&str]) -> Vec<String> {
        let mut out = Vec::new();
        for machine in ["DEV1", "DEV2", "MAA2"] {
            for signal in ["PV", "busVoltage", "frequency"] {
                let mut parts: Vec<&str> = prefix.to_vec();
                parts.extend([machine, signal]);
                out.push(parts.join("/"));
            }
        }
        out
    }

    fn strings(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    /// Levels as a pack's data gives them (EXAMPLE field names; nothing here is known by name
    /// to the proposer): the chain is right-aligned, a level with a site value or one the pack
    /// does not require is left out first, and the site's own level reads one value in every
    /// name.
    #[test]
    fn positions_take_the_packs_levels_as_a_complete_right_aligned_chain() {
        let hierarchy = strings(&["site", "area", "unit", "equipment", "signal"]);
        let site_wide = strings(&["Enterprise"]);
        // Six parts: every level has a part, the first is the enterprise's one value.
        let six = reading_of(&names(&["Group", "SiteA", "PLC1", "AREA3"]));
        let proposed = propose(
            &six,
            &hierarchy,
            &strings(&["area", "equipment"]),
            &site_wide,
        );
        assert_eq!(
            roles(&proposed),
            ["", "site", "area", "unit", "equipment", "signal"]
        );
        assert!(proposed[0].as_ref().unwrap().reason.contains("Enterprise"));
        for p in proposed.iter().flatten() {
            assert!(!p.reason.is_empty() && !p.confidence.is_empty(), "{p:?}");
        }
        // Three parts: the site has its value (not needed) and the process unit is optional.
        let three = reading_of(&names(&["AREA3"]));
        let proposed = propose(
            &three,
            &hierarchy,
            &strings(&["area", "equipment"]),
            &site_wide,
        );
        assert_eq!(roles(&proposed), ["area", "equipment", "signal"]);
        // A pack of three levels, every one required.
        let batch = strings(&["unit", "equipment", "signal"]);
        let proposed = propose(&three, &batch, &batch, &[]);
        assert_eq!(roles(&proposed), ["unit", "equipment", "signal"]);
        // Too few parts for what is required: the nearest levels are placed, the others missing.
        let all = strings(&["plant", "line", "machine", "point"]);
        let two = reading_of(&strings(&["M1/T", "M1/P", "M2/T", "M2/P"]));
        let proposed = propose(&two, &all, &all, &[]);
        assert_eq!(roles(&proposed), ["machine", "point"]);
        let pattern = Pattern {
            separator: "/".into(),
            positions: proposed
                .iter()
                .map(|p| Position {
                    role: p.as_ref().unwrap().role.clone(),
                    typed: false,
                    meanings: Default::default(),
                })
                .collect(),
        };
        let levels: Vec<api::ColumnView> = all
            .iter()
            .map(|l| api::ColumnView {
                column: l.clone(),
                header: l.to_uppercase(),
            })
            .collect();
        let gone: Vec<String> = missing(&pattern, &all, &levels)
            .into_iter()
            .map(|l| l.header)
            .collect();
        assert_eq!(gone, ["PLANT", "LINE"]);
        // A schema with no levels proposes nothing.
        assert!(propose(&six, &[], &[], &[]).iter().all(Option::is_none));
    }
}
