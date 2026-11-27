//! The learning engine behind the screens: its packs (config/learning beside the configuration,
//! else the shipped ones), the mapping's signal-to-word bindings, and its read side as the
//! engine API's learning view.
use kyubi_context::mapping_rules::RawMappingRow;
use kyubi_engine_api as api;
use kyubi_learning::{Kind, Pack, PackLook};
use sha2::{Digest as _, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The learning packs: `learning/` beside the configuration, else beside the program, else the
/// repository's; a pack that fails its checks is left out and logged.
pub(crate) fn packs(config: &Path) -> Vec<Pack> {
    let candidates = [
        Some(super::front_door::beside(config, "learning")),
        std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|p| p.join("config").join("learning"))),
        Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../config/learning")),
    ];
    let Some(folder) = candidates.into_iter().flatten().find(|f| f.is_dir()) else {
        return Vec::new();
    };
    let limit = std::num::NonZeroUsize::new(1 << 20).unwrap_or(std::num::NonZeroUsize::MIN);
    let documents = kyubi_context::pack_files::documents(&folder, limit, "learning")
        .unwrap_or_else(|e| {
            tracing::warn!("learning packs are not read: {e}");
            Vec::new()
        });
    documents
        .into_iter()
        .filter_map(|(path, text)| match Pack::parse(&text) {
            Ok(pack) => Some(pack),
            Err(why) => {
                tracing::warn!("the learning pack {} is left out: {why}", path.display());
                None
            }
        })
        .collect()
}

/// Each mapped signal's word: its measure (signal property), else its signal name.
pub(crate) fn bindings(rows: &[RawMappingRow]) -> HashMap<(String, String), String> {
    rows.iter()
        .filter_map(|row| {
            let word = if row.signal_property.is_empty() {
                &row.signal
            } else {
                &row.signal_property
            };
            (!word.is_empty()).then(|| ((row.device.clone(), row.address.clone()), word.clone()))
        })
        .collect()
}

/// Do not label aggregate values when bindings disagree on their unit.
pub(crate) fn units(
    rows: &[RawMappingRow],
    catalogue: &[kyubi_context::mapping_ontology::Unit],
) -> HashMap<String, Option<String>> {
    let mut units = HashMap::new();
    for row in rows {
        let word = if row.signal_property.is_empty() {
            &row.signal
        } else {
            &row.signal_property
        };
        let code = if row.uom_ucum.is_empty() {
            &row.uom
        } else {
            &row.uom_ucum
        };
        let symbol = (!code.is_empty())
            .then(|| kyubi_context::mapping_ontology::unit_display(catalogue, code).to_owned());
        units
            .entry(word.clone())
            .and_modify(|prior| {
                if *prior != symbol {
                    *prior = None;
                }
            })
            .or_insert(symbol);
    }
    units
}

/// A kind's word on the wire, as the pack files spell it.
pub(crate) fn kind(kind: Kind) -> &'static str {
    match kind {
        Kind::NormalRange => "normal-range",
        Kind::RelationCurve => "relation-curve",
        Kind::Linear => "linear",
        Kind::Logistic => "logistic",
        Kind::TinyNet => "tiny-net",
    }
}

/// The engine's read side as the API view; its digest names every version and decision, so a
/// change made on an older view is refused.
pub(crate) fn view(
    looked: &[PackLook],
    units: &HashMap<String, Option<String>>,
    rows: &[RawMappingRow],
) -> api::LearningView {
    let mut digest = Sha256::new();
    let machines: HashMap<_, _> = rows
        .iter()
        .filter(|row| !row.equipment.is_empty())
        .map(|row| {
            (
                (row.device.as_str(), row.address.as_str()),
                row.equipment.as_str(),
            )
        })
        .collect();
    let packs = looked
        .iter()
        .map(|p| {
            digest.update(p.pack.id.as_bytes());
            for sample in p.ranges.iter().flat_map(|range| &range.outside) {
                digest.update(sample.seq.to_be_bytes());
                digest.update([match sample.fault {
                    None => 0,
                    Some(false) => 1,
                    Some(true) => 2,
                }]);
            }
            for v in &p.versions {
                digest.update(v.model.id.as_bytes());
                digest.update([u8::from(v.decision.is_some())]);
            }
            api::LearningPackView {
                id: p.pack.id.clone(),
                label: p.pack.label.clone(),
                description: p.pack.description.clone(),
                kind: kind(p.pack.kind).to_owned(),
                inputs: p.pack.inputs.clone(),
                state: p.pack.state.clone(),
                target: p.pack.target.clone(),
                ranges: p
                    .ranges
                    .iter()
                    .map(|r| api::LearnedRange {
                        input: r.input.clone(),
                        display: Some(api::RangeDisplay {
                            unit: units.get(&r.input).cloned().flatten(),
                            state_label: usize::try_from(r.state)
                                .ok()
                                .and_then(|n| p.pack.state_labels.get(n))
                                .cloned(),
                            outside: r
                                .outside
                                .iter()
                                .map(|s| api::OutsideReading {
                                    seq: s.seq,
                                    at_ms: s.at_ms,
                                    value: s.value,
                                    prior: Some([s.observed_low, s.observed_high]),
                                    fault: s.fault,
                                    agrees: s.agrees,
                                    source: Some(s.device.clone()),
                                    address: Some(s.address.clone()),
                                    machine: machines
                                        .get(&(s.device.as_str(), s.address.as_str()))
                                        .map(|name| (*name).to_owned()),
                                })
                                .collect(),
                        }),
                        state: r.state,
                        count: r.stats.count,
                        mean: r.stats.mean,
                        spread: r.stats.spread(),
                        low: r.stats.low,
                        high: r.stats.high,
                    })
                    .collect(),
                outside: p.outside,
                curve: p.curve.as_ref().map(|(fit, bins)| api::LearnedCurve {
                    units: p
                        .pack
                        .inputs
                        .first()
                        .and_then(|x| units.get(x)?.as_ref())
                        .zip(p.pack.target.as_ref().and_then(|y| units.get(y)?.as_ref()))
                        .map(|(x, y)| [x.clone(), y.clone()]),
                    a: fit.a,
                    b: fit.b,
                    c: fit.c,
                    r2: fit.r2,
                    samples: fit.samples,
                    bins: bins.clone(),
                }),
                samples: match p.pack.kind {
                    Kind::NormalRange => p.ranges.iter().map(|r| r.stats.count).sum(),
                    Kind::RelationCurve => p.curve.as_ref().map_or(0, |(fit, _)| fit.samples),
                    _ => p.samples as u64,
                },
                versions: p
                    .versions
                    .iter()
                    .map(|v| api::ModelVersionView {
                        id: v.model.id.clone(),
                        version: v.model.version,
                        parameters: v.model.parameters() as u64,
                        held_out_fit: v.model.score.held_out_fit,
                        held_out_loss: v.model.score.held_out_loss,
                        held_out: v.model.score.held_out,
                        from_ms: v.model.from_ms,
                        to_ms: v.model.to_ms,
                        decision: v.decision.as_ref().map(|d| api::ModelDecisionView {
                            approved: d.approved,
                            by: d.by.clone(),
                            at_ms: d.at_ms,
                        }),
                    })
                    .collect(),
                last_run: p.last_run.as_ref().map(|r| api::TrainingRunView {
                    started_ms: r.started_ms,
                    finished_ms: r.finished_ms,
                    samples: r.samples,
                    epochs: r.epochs,
                    first_loss: r.first_loss,
                    last_loss: r.last_loss,
                }),
            }
        })
        .collect();
    api::LearningView {
        view: api::Digest(kyubi_core::Hash32::from_bytes(digest.finalize().into())),
        packs,
    }
}
