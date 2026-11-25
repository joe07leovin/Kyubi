//! The screens' view of an output's contract (engine API types), made from the contract, the
//! fit and the edge schema. One home, used by the engine and by the simulated front door.
use crate::{Central, Contract, EdgeSchema, Fit};
use kyubi_engine_api as api;

/// A contract as the screens show it.
#[must_use]
pub fn contract_view(contract: &Contract) -> api::ContractView {
    api::ContractView {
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

/// One output's contract view: the map's two sides, its lines, fit, proposal and pause.
#[must_use]
pub fn output_view(
    output: &str,
    contract: Option<&Contract>,
    fit: &Fit,
    proposal: Option<&Contract>,
    paused: Option<String>,
    schema: Option<&EdgeSchema>,
    central: &Central,
) -> api::OutputContractView {
    api::OutputContractView {
        output: output.into(),
        contract: contract.map(contract_view),
        fit: fit_view(fit),
        proposal: proposal.map(contract_view),
        paused,
        parts: central
            .parts()
            .map(|p| api::MapPart {
                name: p.name.clone(),
                group: p.group.clone(),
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
                    })
                    .collect()
            })
            .unwrap_or_default(),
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
