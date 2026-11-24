//! The learning engine behind the screens: its packs (config/learning beside the configuration,
//! else the shipped ones), the mapping's signal-to-word bindings, and its read side as the
//! engine API's learning view.
use kyubi_context::mapping_rules::RawMappingRow;
use kyubi_engine_api as api;
use kyubi_learning::{Kind, Pack, PackLook};
use sha2::{Digest as _, Sha256};
use std::collections::HashMap;
use std::path::Path;

/// The learning packs: `learning/` beside the configuration, else beside the program, else the
/// repository's; a pack that fails its checks is left out and logged.
pub(crate) fn packs(config: &Path, limit: std::num::NonZeroUsize) -> Vec<Pack> {
    let candidates = [
        Some(super::front_door::beside(config, "learning")),
        kyubi_collector::deploy_folder::data_folder("config", "learning")
            .map(|folder| folder.join("learning")),
    ];
    let Some(folder) = candidates.into_iter().flatten().find(|f| f.is_dir()) else {
        return Vec::new();
    };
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
pub(crate) fn view(looked: &[PackLook]) -> api::LearningView {
    let mut digest = Sha256::new();
    let packs = looked
        .iter()
        .map(|p| {
            digest.update(p.pack.id.as_bytes());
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
                    a: fit.a,
                    b: fit.b,
                    c: fit.c,
                    r2: fit.r2,
                    samples: fit.samples,
                    bins: bins.clone(),
                }),
                samples: p.samples as u64,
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

#[cfg(test)]
mod policy_tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::front_door::Screens;
    use std::num::NonZeroUsize;

    #[test]
    fn learning_pack_reads_honor_the_captured_non_default_byte_budget() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("site.toml");
        let folder = root.path().join("learning");
        std::fs::create_dir(&folder).unwrap();
        let content = include_str!("../../../config/learning/pump-curve.toml");
        let path = folder.join("pack.toml");
        std::fs::write(&path, content).unwrap();
        let enough = NonZeroUsize::new(content.len()).unwrap();
        assert_eq!(packs(&config, enough).len(), 1);
        assert!(packs(&config, NonZeroUsize::MIN).is_empty());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), content);
        assert_eq!(packs(&config, enough).len(), 1);
    }

    #[test]
    fn legacy_screen_defaults_are_data_and_explicit_pack_limits_are_captured() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("site.toml");
        let shipped = Screens::load(&config).unwrap();
        let mut table: toml::Table =
            toml::from_str(include_str!("../../../config/screens.toml")).unwrap();
        for key in [
            "sentence_bytes",
            "drafts",
            "found",
            "description_chars",
            "learning_pack_bytes",
        ] {
            table.remove(key);
        }
        let path = root.path().join("screens.toml");
        std::fs::write(&path, toml::to_string(&table).unwrap()).unwrap();
        let legacy = Screens::load(&config).unwrap();
        assert_eq!(legacy.sentence_bytes, shipped.sentence_bytes);
        assert_eq!(legacy.drafts, shipped.drafts);
        assert_eq!(legacy.found, shipped.found);
        assert_eq!(legacy.description_chars, shipped.description_chars);
        assert_eq!(legacy.learning_pack_bytes, shipped.learning_pack_bytes);
        table.insert("learning_pack_bytes".into(), toml::Value::Integer(1));
        std::fs::write(&path, toml::to_string(&table).unwrap()).unwrap();
        let captured = Screens::load(&config).unwrap();
        table.insert("learning_pack_bytes".into(), toml::Value::Integer(2));
        std::fs::write(&path, toml::to_string(&table).unwrap()).unwrap();
        assert_eq!(captured.learning_pack_bytes.get(), 1);
        assert_eq!(Screens::load(&config).unwrap().learning_pack_bytes.get(), 2);
        table.insert("learning_pack_bytes".into(), toml::Value::Integer(0));
        std::fs::write(&path, toml::to_string(&table).unwrap()).unwrap();
        assert!(Screens::load(&config).is_err());
    }
}
