//! The screens' view of an output's contract (engine API types), made from the contract, the
//! fit and the edge schema. One home, used by the engine and by the simulated front door.
use crate::{Central, Contract, EdgeSchema, Fit};
use kyubi_engine_api as api;

/// A contract as the screens show it.
#[must_use]
pub fn contract_view(contract: &Contract) -> api::ContractView {
    api::ContractView {
        languages: contract.languages.clone(),
        language: contract.language.clone(),
        cite: contract.cite(),
        base: contract.base.clone(),
        digest: contract.digest(),
        losses: contract.losses.iter().cloned().collect(),
        lines: contract
            .line
            .iter()
            .map(|l| api::ContractLine {
                part: l.part.clone(),
                field: l.field.clone(),
                by: l.by.clone(),
            })
            .collect(),
        tables: contract
            .table
            .iter()
            .map(|t| api::ContractTable {
                role: t.role.clone(),
                name: t.name.clone(),
                by: t.by.clone(),
                why: t.why.clone(),
            })
            .collect(),
    }
}

/// A fit as the screens show it.
#[must_use]
pub fn fit_view(fit: &Fit) -> api::FitView {
    match fit {
        Fit::TakesEverything { .. } => api::FitView::TakesEverything {},
        Fit::Loses(parts) => api::FitView::Loses {
            parts: parts.iter().cloned().collect(),
        },
        Fit::CantTake(why) => api::FitView::CantTake { why: why.clone() },
        Fit::Unknown => api::FitView::Unknown {},
    }
}

/// What the output's host last found when it checked the contract against the target.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Checked {
    /// Why it holds deliveries ("contract broken: ..."), when it does.
    pub paused: Option<String>,
    /// When the engine began holding it.
    pub paused_since_ms: Option<i64>,
    /// The mapped fields it could not check against the target itself.
    pub unchecked: Vec<api::UncheckedFieldView>,
}

/// One output's contract view: the map's two sides, its lines, fit, proposal and what the
/// host's last check found.
#[must_use]
pub fn output_view(
    output: &str,
    contract: Option<&Contract>,
    fit: &Fit,
    proposal: Option<&Contract>,
    checked: Checked,
    schema: Option<&EdgeSchema>,
    central: &Central,
) -> api::OutputContractView {
    let Checked {
        paused,
        paused_since_ms,
        unchecked,
    } = checked;
    api::OutputContractView {
        output: output.into(),
        contract: contract.map(contract_view),
        fit: fit_view(fit),
        proposal: proposal.map(contract_view),
        paused,
        paused_since_ms,
        unchecked,
        parts: central
            .parts()
            .map(|p| api::MapPart {
                name: p.name.clone(),
                group: p.group.clone(),
                kind: p.kind.clone(),
            })
            .collect(),
        fields: schema
            .map(|s| {
                s.field
                    .iter()
                    .map(|f| api::MapField {
                        name: f.name.clone(),
                        kind: f.kind.clone(),
                        required: f.required,
                        object: (!s.object.is_empty())
                            .then(|| f.object().map(str::to_owned))
                            .flatten(),
                        guess: f.guess.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        objects: schema
            .map(|s| {
                s.object
                    .iter()
                    .map(|o| api::MapObject {
                        name: o.name.clone(),
                        title: o.title.clone(),
                        each: o.each.clone(),
                        note: o.note.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        schema: schema.map(|s| s.title.clone()),
        template: schema.and_then(|s| s.template.clone()),
    }
}

/// A contract after one line changed by `by`: `field` now takes `part`, or is unmapped.
#[must_use]
pub fn with_line(contract: &Contract, field: &str, part: Option<&str>, by: &str) -> Contract {
    let mut next = contract.clone();
    next.line.retain(|l| l.field != field);
    if let Some(part) = part {
        next.line.push(crate::Line {
            part: part.into(),
            field: field.into(),
            by: by.into(),
        });
    }
    next
}

/// One tag of a source as a proposal reads it, from what Site › Tags knows: its confirmed
/// cells (the site's levels) when placed, Kyubi's guessed cells when not, each level made a
/// central part through the edge schemas given.
#[must_use]
pub fn source_tag(
    name: &str,
    placed: bool,
    cells: &[(String, String)],
    guessed: &[(String, String)],
    schemas: &[&EdgeSchema],
) -> crate::SourceTag {
    crate::SourceTag {
        name: name.to_owned(),
        placed: placed.then(|| crate::parts_of(cells, schemas)),
        guess: if placed {
            std::collections::BTreeMap::new()
        } else {
            crate::parts_of(guessed, schemas)
        },
    }
}

/// The naming pattern on Tags as a proposal reads it. With `roles` the positions keep the
/// levels a person gave them (a source with no shape of its own); without, only their order
/// and meanings (a source whose edge schema names its levels). A typed position's meanings
/// say what kind a letter is, not which thing: they are left out.
#[must_use]
pub fn shape_of(pattern: &api::NamePattern, roles: bool) -> crate::Shape {
    crate::Shape {
        split: pattern.separator.clone(),
        roles: pattern
            .positions
            .iter()
            .map(|p| if roles { p.role.clone() } else { String::new() })
            .collect(),
        meanings: pattern
            .positions
            .iter()
            .map(|p| {
                if p.typed {
                    std::collections::BTreeMap::new()
                } else {
                    p.meanings.clone()
                }
            })
            .collect(),
    }
}

fn line_key(l: &crate::Line) -> (String, String) {
    let field = l.field.clone();
    let part = l.part.split_once('=').map_or(l.part.as_str(), |(p, _)| p);
    (field, part.to_owned())
}

/// The proposal to show for a source. Nothing signed: Kyubi's fresh proposal. Signed: the
/// fresh proposal merged over the contract in force (a person's lines win; a part already fed
/// keeps its field), shown only when it would place a tag that waits now.
#[must_use]
pub fn source_proposal(
    signed: Option<&crate::Signed>,
    fresh: Option<crate::SourceProposal>,
    tags: &[crate::SourceTag],
    central: &Central,
    settings: &crate::Settings,
) -> Option<crate::SourceProposal> {
    let fresh = fresh?;
    let Some(signed) = signed else {
        return Some(fresh);
    };
    let fields: std::collections::BTreeSet<&str> =
        fresh.schema.field.iter().map(|f| f.name.as_str()).collect();
    let field_of = |l: &crate::Line| {
        l.field
            .split_once('=')
            .map_or(l.field.clone(), |(f, _)| f.to_owned())
    };
    let mut lines: Vec<crate::Line> = signed
        .contract
        .line
        .iter()
        .filter(|l| fields.contains(field_of(l).as_str()))
        .cloned()
        .collect();
    let keys: std::collections::BTreeSet<(String, String)> = lines.iter().map(line_key).collect();
    let fed: std::collections::BTreeSet<String> = lines
        .iter()
        .filter(|l| !l.field.contains('='))
        .map(|l| l.part.clone())
        .collect();
    for l in &fresh.contract.line {
        let structural = !l.field.contains('=');
        if !keys.contains(&line_key(l)) && !(structural && fed.contains(&l.part)) {
            lines.push(l.clone());
        }
    }
    lines.sort();
    let mut contract = fresh.contract.clone();
    contract.languages.clone_from(&signed.contract.languages);
    contract.line = lines;
    let mut now = signed.contract.line.clone();
    now.sort();
    if contract.line == now && fresh.schema == signed.schema {
        return None;
    }
    let before = crate::Inbound::new(&signed.contract, &signed.schema, central, settings).ok()?;
    let after = crate::Inbound::new(&contract, &fresh.schema, central, settings).ok()?;
    let helps = tags.iter().filter(|t| t.placed.is_none()).any(|t| {
        matches!(before.place(&t.name), crate::Placed::Waits(_))
            && matches!(after.place(&t.name), crate::Placed::At(_))
    });
    drop((before, after));
    helps.then_some(crate::SourceProposal { contract, ..fresh })
}

/// One source's contract as the screens show it: the source's own fields on the left, the
/// central parts on the right, the lines, the proposal, how many tags it places, the ones
/// placed before that it does not reproduce (kept as they are), and the tags it does not read
/// (at most `max_shown`, with the whole count).
#[must_use]
pub fn source_view(
    source: &str,
    signed: Option<&crate::Signed>,
    proposal: Option<&crate::SourceProposal>,
    tags: &[crate::SourceTag],
    central: &Central,
    settings: &crate::Settings,
) -> api::SourceContractView {
    let shown = signed.map(|s| &s.schema).or(proposal.map(|p| &p.schema));
    let mut view = api::SourceContractView {
        language_sample: None,
        source: source.into(),
        verdict: api::SourceVerdict::NotSigned {},
        rows: source_rows(signed, proposal, tags, central, settings),
        contract: signed.map(|s| contract_view(&s.contract)),
        proposal: proposal.map(|p| {
            let mut c = p.contract.clone();
            c.version = signed.map_or(1, |s| s.contract.version.saturating_add(1));
            contract_view(&c)
        }),
        fields: shown
            .map(|s| {
                s.field
                    .iter()
                    .map(|f| api::MapField {
                        name: f.name.clone(),
                        kind: f.kind.clone(),
                        required: f.required,
                        object: None,
                        guess: f.guess.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        parts: central
            .parts()
            .map(|p| api::MapPart {
                name: p.name.clone(),
                group: p.group.clone(),
                kind: p.kind.clone(),
            })
            .collect(),
        placed: tags.iter().filter(|t| t.placed.is_some()).count() as u64,
        kept: 0,
        broken: Vec::new(),
        broken_total: 0,
    };
    let Some(inbound) =
        signed.and_then(|s| crate::Inbound::new(&s.contract, &s.schema, central, settings).ok())
    else {
        return view;
    };
    let mut placed = 0u64;
    for t in tags {
        match (inbound.place(&t.name), &t.placed) {
            (crate::Placed::At(at), Some(want)) => {
                placed += 1;
                if !want.iter().all(|(p, v)| at.get(p).is_none_or(|x| x == v)) {
                    view.kept += 1;
                }
            }
            (crate::Placed::Waits(_), Some(_)) => {
                placed += 1;
                view.kept += 1;
            }
            (crate::Placed::At(_), None) => placed += 1,
            (crate::Placed::Waits(why), None) => {
                view.broken_total += 1;
                if view.broken.len() < settings.source.max_shown {
                    view.broken.push(api::BrokenTag {
                        name: t.name.clone(),
                        why,
                    });
                }
            }
        }
    }
    view.placed = placed;
    view.verdict = if view.broken_total == 0 {
        api::SourceVerdict::PlacesEverything {}
    } else {
        api::SourceVerdict::SomeWait {
            waiting: view.broken_total,
        }
    };
    view
}

/// The map's rows: each central part in its group's order, the field that fills it in the
/// signed contract (else the proposal), an example value from the first tag it places, and
/// the names a person confirmed for it.
fn source_rows(
    signed: Option<&crate::Signed>,
    proposal: Option<&crate::SourceProposal>,
    tags: &[crate::SourceTag],
    central: &Central,
    settings: &crate::Settings,
) -> Vec<api::SourceMapRow> {
    let (contract, schema, decided) = match (signed, proposal) {
        (Some(s), _) => (Some(&s.contract), Some(&s.schema), true),
        (None, Some(p)) => (Some(&p.contract), Some(&p.schema), false),
        (None, None) => (None, None, false),
    };
    let inbound = contract
        .zip(schema)
        .and_then(|(c, s)| crate::Inbound::new(c, s, central, settings).ok());
    let mut examples: std::collections::BTreeMap<String, String> =
        std::collections::BTreeMap::new();
    if let Some(inbound) = &inbound {
        for t in tags {
            if let crate::Placed::At(at) = inbound.place(&t.name) {
                for (part, value) in at {
                    examples.entry(part).or_insert(value);
                }
            }
            if examples.len() == central.parts().count() {
                break;
            }
        }
    }
    let lines = contract.map(|c| c.line.as_slice()).unwrap_or_default();
    let mut rows = Vec::new();
    for group in central.groups() {
        for part in central.parts().filter(|p| p.group == group.name) {
            let field = lines
                .iter()
                .find(|l| !l.field.contains('=') && l.part == part.name)
                .map(|l| l.field.clone());
            let names = lines
                .iter()
                .filter(|l| l.part.split_once('=').is_some_and(|(p, _)| p == part.name))
                .count() as u64;
            rows.push(api::SourceMapRow {
                group: group.name.clone(),
                part: part.name.clone(),
                decided: decided && (field.is_some() || names > 0),
                field,
                example: examples.get(&part.name).cloned(),
                names,
            });
        }
    }
    rows
}

/// A change to a source's inbound contract.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceEdit<'a> {
    /// `field` now fills `part` (none: unmapped).
    Line {
        /// The source field (or `level=name`).
        field: &'a str,
        /// The central part (or `part=name`).
        part: Option<&'a str>,
    },
    /// Several lines at once, one version: each field now fills its part (none: unmapped).
    /// A part moved from one field to another is one such change.
    Lines {
        /// The changes, applied in order before the one review.
        lines: &'a [api::LineChange],
    },
    /// Sign the proposal shown, by its digest.
    Proposal {
        /// The digest as shown.
        digest: &'a str,
        /// Exact language order confirmed with the proposal; absent keeps the order shown.
        languages: Option<&'a [String]>,
    },
}

/// Why a change to a source's contract was not applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceEditError {
    /// Nothing to change: no contract signed (for a line) or no proposal (to sign).
    Missing,
    /// What was shown changed since: review again.
    Stale,
    /// The change is refused, in plain words.
    Refused(crate::Refused),
}

/// Apply one change to a source's inbound contract: reviewed against the contract in force
/// (refused whole when it does not check), applied as its next version. The same review,
/// apply and change record as an output's contract; the caller keeps it and seals the change.
///
/// # Errors
/// See [`SourceEditError`].
pub fn source_edit(
    signed: Option<&crate::Signed>,
    proposal: Option<&crate::SourceProposal>,
    edit: &SourceEdit<'_>,
    by: &str,
    central: &Central,
    settings: &crate::Settings,
) -> Result<(crate::Signed, crate::Change), SourceEditError> {
    let current = signed.map(|s| &s.contract);
    let (schema, next) = match edit {
        SourceEdit::Line { field, part } => {
            let s = signed.ok_or(SourceEditError::Missing)?;
            (s.schema.clone(), with_line(&s.contract, field, *part, by))
        }
        SourceEdit::Lines { lines } => {
            let s = signed.ok_or(SourceEditError::Missing)?;
            if lines.is_empty() || lines.len() > settings.max_lines {
                return Err(SourceEditError::Refused(crate::Refused::new(
                    "no line changes, or more than max_lines",
                )));
            }
            (s.schema.clone(), with_lines(&s.contract, lines, by))
        }
        SourceEdit::Proposal { digest, languages } => {
            let p = proposal.ok_or(SourceEditError::Missing)?;
            if p.contract.digest() != *digest {
                return Err(SourceEditError::Stale);
            }
            let mut next = p.contract.clone();
            if let Some(languages) = languages {
                next.languages = languages.to_vec();
            }
            (p.schema.clone(), next)
        }
    };
    let reviewed = Contract::review(current, next, &schema, central, settings)
        .map_err(SourceEditError::Refused)?;
    let (contract, change) =
        Contract::apply(current, reviewed, by).map_err(|_| SourceEditError::Stale)?;
    Ok((crate::Signed { schema, contract }, change))
}

/// Kyubi's proposal for one source, the same on a real box and the simulator: from the source
/// card's edge schema when it names one that says how names read (the pattern on Tags then
/// adds only its meanings, when it reads names the same way), else from the default edge schema
/// with the pattern's own levels; merged over the contract in force (see [`source_proposal`]).
/// None when nothing can be proposed (no names, no schema that says how names read).
#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn propose_for(
    source: &str,
    tags: &[crate::SourceTag],
    card: Option<&EdgeSchema>,
    fallback: Option<&EdgeSchema>,
    pattern: Option<&api::NamePattern>,
    signed: Option<&crate::Signed>,
    central: &Central,
    settings: &crate::Settings,
) -> Option<crate::SourceProposal> {
    let own = card.and_then(|c| c.address.as_ref().map(|a| (c, a)));
    let schemas: Vec<&EdgeSchema> = card.into_iter().chain(fallback).collect();
    let shape = match own {
        Some((_, address)) => pattern
            .filter(|p| p.separator == address.split)
            .map(|p| shape_of(p, false)),
        None => pattern.map(|p| shape_of(p, true)),
    };
    let fresh = crate::propose_source(
        source,
        tags,
        &schemas,
        shape.as_ref(),
        signed.map(|s| &s.schema),
        central,
        settings,
    )
    .ok();
    source_proposal(signed, fresh, tags, central, settings)
}

/// A contract after several lines changed by `by` at once: each `field` now takes its part, or
/// is unmapped.
#[must_use]
pub fn with_lines(contract: &Contract, changes: &[api::LineChange], by: &str) -> Contract {
    changes.iter().fold(contract.clone(), |next, c| {
        with_line(&next, &c.field, c.part.as_deref(), by)
    })
}

/// The map as a person has it on the screen, not signed: `contract` with exactly `lines`,
/// checked like any contract (an unknown field or part, a type that does not fit, too many
/// lines are refused), for "Will send" and its fit.
///
/// # Errors
/// The lines do not make a contract this schema takes.
pub fn unsigned(
    contract: &Contract,
    lines: &[api::PreviewLine],
    schema: &EdgeSchema,
    central: &Central,
    settings: &crate::Settings,
) -> Result<Contract, crate::Refused> {
    if lines.len() > settings.max_lines {
        return Err(crate::Refused::new("more lines than max_lines"));
    }
    let mut next = contract.clone();
    next.line = lines
        .iter()
        .map(|l| crate::Line {
            part: l.part.clone(),
            field: l.field.clone(),
            by: "not signed".into(),
        })
        .collect();
    next.line.sort();
    next.check(schema, central, settings)?;
    Ok(next)
}

/// A contract after one table renamed by `by`: the name it had becomes `from`, so the output
/// renames the table (keeping its rows) once this version is signed. A role the contract did not
/// name yet is added (the table keeps its rows under the output's own name until then).
#[must_use]
pub fn with_table(contract: &Contract, role: &str, name: &str, by: &str) -> Contract {
    let mut next = contract.clone();
    let old = next.table.iter().position(|t| t.role == role);
    let from = old
        .map(|i| next.table.remove(i))
        .map(|t| t.name)
        .filter(|n| n != name);
    next.table.push(crate::TableLine {
        role: role.into(),
        name: name.into(),
        by: by.into(),
        from,
        why: None,
    });
    next.table.sort();
    next
}
