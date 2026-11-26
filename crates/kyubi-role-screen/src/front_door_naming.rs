//! Points to name: every configured channel of a source without a mapping row becomes a naming
//! candidate (its raw name, its address, where it was found), through the same merge and import
//! as `mapping export` then `mapping import`. Kept as unsure rows, so Site › Tags offers them to a
//! person and the syntax engine infers their pattern. A row a person already has is never touched.
use super::Ports;
use anyhow::Context as _;
use kyubi_adapter_contract::discovery::{BrowseVariable, EngineeringProperties};
use kyubi_context::mapping_rules::MappingStatus;
use kyubi_engine_api as api;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Duration;

/// One candidate's names: from the set-up's browse when it found the point, else its address.
struct Named {
    name: String,
    path: Vec<String>,
}

/// The names the set-up's browses found, by (source, address).
fn found_names(draft: Option<&api::SetupDraft>) -> HashMap<(String, String), Named> {
    let mut found = HashMap::new();
    for source in draft.map(|d| d.sources.as_slice()).unwrap_or_default() {
        for point in &source.found {
            found.insert(
                (source.id.clone(), point.channel.address.clone()),
                Named {
                    name: point
                        .name
                        .clone()
                        .unwrap_or_else(|| point.channel.address.clone()),
                    path: point.path.clone(),
                },
            );
        }
    }
    found
}

impl Ports {
    /// Add every configured channel that has no mapping row yet as an unsure row to name, kept
    /// as imported `by` (the person who signed, or `kyubi` when the engine offers them at start).
    /// Returns how many were added; none to add stores nothing.
    /// Offer a signed set-up's points to name again, when signing found the mapping busy;
    /// recorded as the person who signed, never silently dropped.
    pub(crate) fn retry_naming(&self) {
        let Some(by) = self.naming_pending.lock().ok().and_then(|p| p.clone()) else {
            return;
        };
        match self.name_candidates(&by) {
            Ok(added) => {
                tracing::info!("{added} points offered to name after the set-up {by} signed");
                if let Ok(mut pending) = self.naming_pending.lock() {
                    *pending = None;
                }
            }
            Err(e) => tracing::debug!("the points to name are not added yet: {e:#}"),
        }
    }

    pub(crate) fn name_candidates(&self, by: &str) -> anyhow::Result<usize> {
        // One at a time, as every set-up edit: the start and a signing may both ask; the second
        // then finds nothing to add.
        let _one = self
            .setup_draft
            .lock()
            .map_err(|_| anyhow::anyhow!("the naming candidates' lock is poisoned"))?;
        let channels = kyubi_collector::workspace::load(&self.config)?;
        let schema = channels.context.mapping_schema()?;
        let configured = kyubi_base::mapping_import::configured_channels(&channels, self.demo)?;
        let store = kyubi_collector::state::store(&self.config);
        let held = kyubi_collector::mapping_bundle::current(&store)?;
        let bytes = match std::fs::read(&held.mapping) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e).context("cannot read the stored mapping"),
        };
        let base_digest = kyubi_collector::mapping_commit::head_digest(&store)?;
        let existing = if bytes.is_empty() {
            Vec::new()
        } else {
            kyubi_mapping_csv::read_mapping_with(&schema, &bytes)?
        };
        let have: HashSet<(String, String)> = existing
            .iter()
            .map(|r| (r.device.clone(), r.address.clone()))
            .collect();
        let mut missing: BTreeMap<String, Vec<&kyubi_core::SourceChannel>> = BTreeMap::new();
        for channel in &configured {
            let key = (
                channel.device.as_str().to_owned(),
                channel.address.as_str().to_owned(),
            );
            if !have.contains(&key) {
                missing.entry(key.0).or_default().push(channel);
            }
        }
        if missing.is_empty() {
            return Ok(0);
        }
        let draft = self.setup_draft().ok().map(|(_, draft)| draft);
        let named = found_names(draft.as_ref());
        let ontology = kyubi_collector::ontology::selected(channels.ontology.as_ref());
        let rules: Vec<kyubi_context::mapping_prefill::SiteRule> =
            kyubi_base::mapping_export::read_stored_rules(&schema, &held.rules)?
                .into_iter()
                .filter(|line| line.status == MappingStatus::Confirmed)
                .map(|line| line.rule)
                .collect();
        let mut rows = existing;
        let mut added = 0;
        for (device, points) in &missing {
            let known = kyubi_context::mapping_prefill::Known::from_rows(&rows, &schema);
            let suggest = kyubi_context::mapping_export::Suggest::new(
                &rules, &known, &ontology, true, &schema,
            );
            let mut properties = HashMap::new();
            let variables: Vec<BrowseVariable> = points
                .iter()
                .map(|channel| {
                    let address = channel.address.as_str().to_owned();
                    let found = named.get(&(device.clone(), address.clone()));
                    let name = found.map_or_else(|| address.clone(), |n| n.name.clone());
                    properties.insert(
                        address.clone(),
                        EngineeringProperties {
                            unit: None,
                            range: None,
                        },
                    );
                    BrowseVariable {
                        names: None,
                        node: address,
                        display_name: name.clone(),
                        name,
                        path: found.map(|n| n.path.clone()).unwrap_or_default(),
                        parent_type: None,
                        suggested: channel.encoding,
                    }
                })
                .collect();
            let merged = kyubi_context::mapping_export::merge(
                rows,
                device,
                &variables,
                &[],
                &properties,
                &suggest,
            );
            added += merged.added;
            rows = merged.rows;
        }
        for row in &mut rows {
            for (field, value) in channels.context.defaults() {
                if schema.column(field, None).is_some() && row.cell(field).is_empty() {
                    row.set_cell(field, value.clone());
                }
            }
        }
        if added == 0 {
            return Ok(0);
        }
        let metadata = kyubi_context::mapping_revision::ExportMetadata {
            base_digest,
            captured_at: kyubi_collector::log_view::utc_text(
                std::time::UNIX_EPOCH
                    + Duration::from_millis(u64::try_from((self.now)().get()).unwrap_or(0)),
            ),
        };
        let csv = kyubi_mapping_csv::write_mapping_with_metadata(&schema, &rows, Some(&metadata))?;
        let dir = kyubi_collector::state::dir(&self.config)
            .join("front-door-drafts")
            .join("naming-candidates");
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(&self.screens.change_file);
        kyubi_collector::files::save(&path, &csv)?;
        let stored = kyubi_base::commands::mapping_import::run_with_clock(
            &self.roles,
            &self.config,
            &kyubi_base::cli::MappingImportArgs {
                allow_unprotected: false,
                file: path.clone(),
                yes: true,
                into: None,
                demo_plant: self.demo,
                by: Some(by.to_owned()),
                edge: None,
            },
            &mut std::io::empty(),
            &mut std::io::sink(),
            &mut std::io::sink(),
            self.now,
        );
        let _ = std::fs::remove_dir_all(&dir);
        stored.context("the points to name were not kept")?;
        tracing::info!("{added} points to name added to Site › Tags");
        Ok(added)
    }
}
