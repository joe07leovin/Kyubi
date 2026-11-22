//! Workspace discovery over the same bounded package port as file exports.
use super::*;
use kyubi_adapter_contract::adapter_capabilities::{BrowseFactory, BrowseIssue};
use kyubi_collector::discovery::DiscoverySnapshot;
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ReportEvidence {
    pub omitted: Vec<BrowseIssue>,
    pub limits: Vec<String>,
}
pub(super) type Evidence = BTreeMap<String, ReportEvidence>;
pub(super) struct State {
    pub draft: Option<MappingWorkspace>,
    pub collection: Collection,
    pub evidence: Evidence,
}

pub(super) async fn discover(
    config: &Path,
    id: &DeviceId,
    state: State,
    factory: &dyn BrowseFactory,
    policy: kyubi_adapter_contract::configuration::ConfigurationPolicy,
) -> anyhow::Result<Discovery> {
    let empty = DiscoverySnapshot {
        raw_names: Vec::new(),
        report: kyubi_adapter_contract::discovery::BrowseSnapshot {
            root: id.to_string(),
            variables: Vec::new(),
            nodes_found: 0,
            limits_reached: vec!["Discovery has not completed".into()],
            skipped: Vec::new(),
        },
        properties: Default::default(),
        channels: Vec::new(),
    };
    // Capture both bases before opening the network session, never after it.
    let opening = merge(
        config,
        id,
        state.draft,
        state.collection,
        state.evidence,
        empty,
        policy,
    )?;
    let definition = opening
        .collection
        .installed
        .as_ref()
        .ok_or_else(|| anyhow!("No installed sources configured; use connections list"))?
        .definitions(policy.security)
        .map_err(anyhow::Error::msg)?
        .into_iter()
        .find(|definition| definition.connection.id == id.as_str())
        .ok_or_else(|| anyhow!("Unknown installed source; use connections list"))?;
    definition
        .connection
        .validate(policy.admission)
        .map_err(anyhow::Error::msg)?;
    let snapshot = kyubi_collector::discovery::discovery_snapshot(
        factory,
        &definition,
        policy.admission.max_capacity,
    )
    .await?;
    merge(
        config,
        id,
        Some(opening.draft),
        opening.collection,
        opening.evidence,
        snapshot,
        policy,
    )
}

fn merge(
    config: &Path,
    id: &DeviceId,
    old: Option<MappingWorkspace>,
    mut collection: Collection,
    mut evidence: Evidence,
    snapshot: DiscoverySnapshot,
    policy: kyubi_adapter_contract::configuration::ConfigurationPolicy,
) -> anyhow::Result<Discovery> {
    let store = kyubi_collector::state::store(config);
    let _lock = kyubi_collector::files::lock_destination(&store)?;
    mapping_commit::reconcile(&store, &mut std::io::sink())?;
    mapping_commit::verify_active(&store)?;
    anyhow::ensure!(
        kyubi_collector::settings::effective(config)? == policy,
        "Workspace policy changed; reopen before browsing again"
    );
    anyhow::ensure!(
        collection.config_digest == mapping_commit::digest_of(config_text(config)?.as_bytes()),
        "Connection configuration changed; previous draft unchanged"
    );
    let head = collection_head(config, &store)?;
    if let Some(draft) = &old {
        anyhow::ensure!(
            draft.base().collection_digest == head
                && draft.base().mapping.base_digest == mapping_commit::head_digest(&store)?,
            "Workspace revision changed during discovery; previous draft unchanged"
        );
    } else {
        collection = capture(config, &store)?;
    }
    let channels = validate_collection(config, &serde_json::to_vec(&collection)?)?;
    anyhow::ensure!(
        channels
            .installed
            .connections
            .iter()
            .any(|source| source.id == id.as_str()),
        "Unknown installed source; use connections list"
    );
    let held = mapping_bundle::current(&store)?;
    let (mut existing, stored, base, original, desired, catalog, mut observed) =
        if let Some(draft) = old {
            (
                draft.review().snapshot().rows,
                draft.review().stored_rows().to_vec(),
                draft.base().clone(),
                draft.original_collection(),
                draft.collection(),
                draft.catalog(),
                draft
                    .catalog()
                    .iter()
                    .filter(|source| draft.was_discovered(&SignalKey::of(source)))
                    .map(SignalKey::of)
                    .collect::<BTreeSet<_>>(),
            )
        } else {
            let rows = match std::fs::read(&held.mapping) {
                Ok(bytes) => {
                    kyubi_mapping_csv::read_mapping(&channels.context.mapping_schema()?, &bytes)?
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
                Err(error) => return Err(error.into()),
            };
            let stored = rows
                .iter()
                .filter(|row| MappingStatus::parse(&row.status) == Some(MappingStatus::Confirmed))
                .cloned()
                .collect();
            let original = sources(&channels);
            let catalog = channels
                .mapping_catalog
                .clone()
                .unwrap_or_else(|| original.clone());
            (
                rows,
                stored,
                WorkspaceBase {
                    mapping: ExportMetadata {
                        base_digest: mapping_commit::head_digest(&store)?,
                        captured_at: kyubi_collector::log_view::utc_text(
                            std::time::SystemTime::now(),
                        ),
                    },
                    collection_digest: head,
                },
                original.clone(),
                original,
                catalog,
                BTreeSet::new(),
            )
        };
    let mut catalog: BTreeMap<_, _> = catalog
        .into_iter()
        .map(|source| (SignalKey::of(&source), source))
        .collect();
    let entries = collection
        .source_catalog
        .get_mut(id.as_str())
        .ok_or_else(|| anyhow!("Package source is missing its retained catalogue"))?;
    let positions: BTreeMap<_, _> = entries
        .iter()
        .enumerate()
        .map(|(index, entry)| (entry.address.clone(), index))
        .collect();
    observed.retain(|key| &key.device != id);
    for wire in &snapshot.channels {
        let source = wire.source_channel(id)?;
        let key = SignalKey::of(&source);
        anyhow::ensure!(
            catalog.get(&key).is_none_or(|previous| previous == &source),
            "Source representation changed; review its configured encoding before refresh"
        );
        if let Some(index) = positions.get(&wire.address) {
            anyhow::ensure!(
                entries[*index].source_channel(id)? == source,
                "Source representation changed; previous draft unchanged"
            );
            // Keep reviewed read options rather than adopting discovery defaults.
        } else {
            entries.push(wire.clone());
        }
        catalog.insert(key.clone(), source);
        observed.insert(key);
    }
    collection.package_catalog(policy.admission.max_capacity)?;
    let mut report = snapshot.report;
    if !report.skipped.is_empty() {
        report
            .limits_reached
            .push("Omitted resources prevent complete comparison".into());
    }
    evidence.insert(
        id.to_string(),
        ReportEvidence {
            omitted: report.skipped.clone(),
            limits: report.limits_reached.clone(),
        },
    );
    let inventory = collection
        .source_catalog
        .values()
        .map(Vec::len)
        .chain(evidence.values().map(|report| report.omitted.len()))
        .try_fold(0_usize, |total, count| total.checked_add(count));
    anyhow::ensure!(
        inventory.is_some_and(|total| total <= policy.admission.max_capacity.get()),
        "Discovery metadata exceeds admission.max_capacity; previous draft unchanged"
    );
    existing.retain(|row| {
        !(row.device == id.as_str()
            && row.reason == "Configured source; not browsed"
            && channels.context.columns().all(|column| {
                matches!(
                    column.name.as_str(),
                    "device" | "address" | "status" | "reason"
                ) || row.cell(&column.name).is_empty()
            })
            && row.status == "suggested")
    });
    // Omitted evidence cannot invent a readable protocol/encoding. Only an
    // already-known address can become a mapping row.
    report.skipped.retain(|issue| {
        issue.address.as_ref().is_some_and(|address| {
            catalog
                .keys()
                .any(|key| &key.device == id && key.address.as_str() == address)
        })
    });
    let rules =
        crate::mapping_export::read_stored_rules(&channels.context.mapping_schema()?, &held.rules)?;
    let mut rows = crate::mapping_export::workspace_rows(
        &channels,
        id.as_str(),
        &report,
        &snapshot.properties,
        existing,
        &rules,
        &channels.context.mapping_schema()?,
    );
    for source in catalog.values() {
        if !rows.iter().any(|row| {
            row.device == source.device.as_str() && row.address == source.address.as_str()
        }) {
            rows.push(RawMappingRow {
                row: rows.len() + 2,
                device: source.device.to_string(),
                address: source.address.to_string(),
                status: "suggested".into(),
                reason: "Configured source; not browsed".into(),
                ..Default::default()
            });
        }
    }
    let mut draft = MappingWorkspace::new(
        ReviewSession::new(rows, stored, channels.context.mapping_schema()?),
        catalog.into_values().collect(),
        original,
        base,
    )?;
    set_collection(&mut draft, &desired)?;
    draft.set_discovered(observed)?;
    let notice = notice(
        format!(
            "Metadata snapshot: {} readable resources. No live readings; new signals stay uncollected.",
            report.variables.len()
        ),
        &evidence,
    );
    Ok(Discovery {
        draft,
        collection,
        notice,
        evidence,
    })
}

pub(super) fn notice(mut text: String, evidence: &Evidence) -> String {
    for (source, report) in evidence {
        if report.limits.is_empty() {
            text.push_str(&format!("\n{source}: complete discovery snapshot"));
        } else {
            text.push_str(&format!(
                "\n{source}: partial discovery — {}",
                report.limits.join("; ")
            ));
        }
        for issue in &report.omitted {
            text.push_str(&format!(
                "\n{source}: {} — {}",
                issue.resource, issue.reason
            ));
        }
    }
    text
}
