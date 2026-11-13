//! Composition for named-file intake. Recognition and missing requests belong to
//! the shared names mechanism; all answers stay outside the active mapping.
use anyhow::{Context as _, Result, ensure};
use kyubi_core::{
    adapter::ResourceKind,
    adapter_capabilities::{BrowseFactory, SourceDefinition},
    configuration::ConfigurationPolicy,
};
use kyubi_names::finding::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};
const STATE: &str = "places.json";
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Place {
    path: PathBuf,
    budget: Budget,
    notices: Vec<String>,
}
#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    places: BTreeMap<String, Place>,
    revisions: Vec<Revision>,
    proposals: Vec<Proposal>,
    captures: kyubi_context::source_names::Book,
    #[serde(default)]
    reader_revision: String,
}
fn load(config: &Path, policy: ConfigurationPolicy) -> Result<Saved> {
    match kyubi_fs::read_bounded(
        &crate::names::directory(config).join(STATE),
        policy.runtime.runtime_input_max_bytes,
    ) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Saved::default()),
        Err(e) => Err(e.into()),
    }
}
fn save(config: &Path, saved: &Saved, policy: ConfigurationPolicy) -> Result<()> {
    crate::names::write(
        &crate::names::directory(config).join(STATE),
        &serde_json::to_vec(saved)?,
        policy,
    )
}
pub(super) fn default_budget() -> Result<Budget> {
    toml::from_str(include_str!("../../kyubi-names/finding-policy.toml")).map_err(Into::into)
}
fn words(path: Option<&Path>, policy: ConfigurationPolicy) -> Result<Wording> {
    let text = path
        .map(|p| kyubi_fs::read_bounded(p, policy.runtime.runtime_input_max_bytes))
        .transpose()?;
    Ok(toml::from_str(match &text {
        Some(b) => std::str::from_utf8(b)?,
        None => include_str!("../../kyubi-names/missing-words.toml"),
    })?)
}
fn readers(
    config: &Path,
    policy: ConfigurationPolicy,
) -> Result<Vec<(SourceDefinition, Recognition)>> {
    let channels = crate::workspace::load_for_edit(config)?;
    let packages = kyubi_config::packages::DirectoryPackages::in_state(
        &crate::state::dir(config),
        policy.packages,
    )
    .map_err(anyhow::Error::msg)?
    .artifacts()
    .map_err(anyhow::Error::msg)?;
    let source_policy: kyubi_core::installed_sources::SourcePolicy =
        kyubi_config::input::parse_toml(kyubi_config::installed_sources::DEFAULTS)?;
    let mut out = Vec::new();
    for (package, _) in packages {
        let manifest = package.manifest;
        if manifest.resources != ResourceKind::Names {
            continue;
        }
        let Some(declaration) = manifest
            .setup
            .fields
            .iter()
            .find(|f| f.id == "recognition")
            .and_then(|f| f.default.as_deref())
        else {
            continue;
        };
        let recognition: Recognition = serde_json::from_str(declaration)
            .context("Invalid installed reader recognition declaration")?;
        let connection = channels
            .installed
            .connections
            .iter()
            .find(|c| c.digest == package.digest)
            .cloned()
            .unwrap_or_else(|| kyubi_core::installed_sources::InstalledConnection {
                resource: ResourceKind::Names,
                id: manifest.id.clone(),
                adapter: manifest.id.clone(),
                version: manifest.version.clone(),
                digest: package.digest,
                runtime: None,
                enabled: true,
                settings: kyubi_core::connection_setup::SetupDraft {
                    adapter: manifest.id.clone(),
                    values: manifest
                        .setup
                        .fields
                        .iter()
                        .map(|f| (f.id.clone(), f.default.clone().unwrap_or_default()))
                        .collect(),
                },
                channels: vec![],
                policy: source_policy.clone(),
            });
        let runtime_profile = connection
            .runtime
            .as_ref()
            .and_then(|id| channels.installed.runtimes.iter().find(|r| &r.id == id))
            .cloned();
        out.push((
            SourceDefinition {
                connection,
                runtime_profile,
                security: policy.security,
            },
            recognition,
        ));
    }
    Ok(out)
}
async fn scan(
    config: &Path,
    saved: &mut Saved,
    policy: ConfigurationPolicy,
    factory: &dyn BrowseFactory,
) -> Result<usize> {
    let readers = readers(config, policy)?;
    let reader_revision = hash(&serde_json::to_vec(
        &readers
            .iter()
            .map(|(definition, recognition)| (&definition.connection.digest, recognition))
            .collect::<Vec<_>>(),
    )?);
    let readers_changed = saved.reader_revision != reader_revision;
    let mut new = 0;
    for (id, place) in &mut saved.places {
        let walk = walk(&place.path, place.budget, None).map_err(anyhow::Error::msg)?;
        place.notices = walk.notices;
        for File { path, bytes } in walk.files {
            let digest = hash(&bytes);
            let location = (id.clone(), path.clone());
            let known_index = saved.revisions.iter().position(|r| r.digest == digest);
            if let Some(index) = known_index {
                saved.revisions[index].locations.insert(location.clone());
                if !readers_changed {
                    continue;
                }
            } else {
                ensure!(
                    saved.revisions.len() < policy.admission.max_capacity.get(),
                    "Place revision admission budget reached; existing evidence retained"
                );
            }
            let evidence = crate::names::directory(config)
                .join("evidence")
                .join(&digest);
            if evidence.exists() {
                ensure!(
                    kyubi_fs::read_bounded(&evidence, policy.runtime.runtime_input_max_bytes)?
                        == bytes,
                    "Retained place evidence changed; intake stopped"
                );
            } else {
                crate::names::write(&evidence, &bytes, policy)?;
            }
            let mut claims = Vec::new();
            for (definition, recognition) in &readers {
                let limits = kyubi_names::Limits {
                    document_bytes: policy.runtime.runtime_input_max_bytes,
                    rows: policy.admission.max_capacity,
                    xml_depth: policy.admission.max_capacity,
                    xml_nodes: policy.admission.max_capacity,
                    runtime_threads: policy.admission.max_capacity,
                };
                if let Some(device) = recognition
                    .recognise(&bytes, limits)
                    .map_err(anyhow::Error::msg)?
                {
                    let reader = format!(
                        "{}@{}",
                        definition.connection.adapter, definition.connection.version
                    );
                    claims.push(Claim {
                        reader: reader.clone(),
                        device: device.clone(),
                    });
                    let mut supplied = definition.clone();
                    supplied.connection.settings.values.insert(
                        "document".into(),
                        serde_json::to_string(std::str::from_utf8(&bytes)?)?,
                    );
                    match crate::mapping_export::discovery_snapshot(
                        factory,
                        &supplied,
                        policy.admission.max_capacity,
                    )
                    .await
                    {
                        Ok(snapshot) => {
                            for issue in &snapshot.report.skipped {
                                place.notices.push(format!(
                                    "Reader {reader}: {} — {}",
                                    issue.resource, issue.reason
                                ));
                            }
                            saved.captures.add(kyubi_context::source_names::Capture {
                                source: format!("{id}:{}:{reader}", path.display()),
                                device: device.unwrap_or_else(|| "device not known".into()),
                                digest: digest.clone(),
                                points: snapshot.raw_names,
                                complete: snapshot.report.limits_reached.is_empty(),
                            });
                        }
                        Err(error) => place.notices.push(format!(
                            "Reader {reader} claimed {} but could not extract it: {error:#}",
                            path.display()
                        )),
                    }
                }
            }
            if let Some(index) = known_index {
                saved.revisions[index].claims = claims;
            } else {
                saved.revisions.push(Revision {
                    digest,
                    locations: BTreeSet::from([location]),
                    claims,
                    file_type: path
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("without extension")
                        .to_lowercase(),
                });
                new += 1;
            }
        }
    }
    saved.reader_revision = reader_revision;
    Ok(new)
}
fn facts(
    config: &Path,
    saved: &Saved,
    policy: ConfigurationPolicy,
) -> Result<(Vec<Point>, BTreeSet<String>)> {
    let channels = crate::workspace::load_for_edit(config)?;
    let mut devices: BTreeSet<_> = channels
        .installed
        .connections
        .iter()
        .filter(|c| c.resource != ResourceKind::Names && c.resource != ResourceKind::Sink)
        .map(|c| c.id.clone())
        .collect();
    devices.extend(
        channels
            .installed_channels
            .iter()
            .map(|c| c.device.to_string()),
    );
    devices.extend(
        saved
            .revisions
            .iter()
            .flat_map(|r| &r.claims)
            .filter_map(|c| c.device.clone()),
    );
    let mut points = Vec::new();
    for capture in crate::names::read(config, policy)?
        .book
        .proposals()
        .into_iter()
        .chain(saved.captures.proposals())
    {
        if capture.vanished {
            continue;
        }
        devices.insert(capture.capture.device.clone());
        points.push(Point {
            device: capture.capture.device.clone(),
            address: capture.point.channel.address.clone(),
            name: capture.point.name.clone(),
            unit: capture
                .point
                .hints
                .names
                .as_ref()
                .and_then(|m| m.unit.clone())
                .unwrap_or_default(),
            class: String::new(),
            confirmed: false,
        });
    }
    let held = crate::mapping_bundle::current(&crate::state::store(config))?;
    if held.mapping.is_file() {
        for row in kyubi_mapping_csv::read_mapping(
            &channels.context.mapping_schema()?,
            &kyubi_fs::read_bounded(&held.mapping, policy.runtime.runtime_input_max_bytes)?,
        )? {
            devices.insert(row.device.clone());
            points.push(Point {
                device: row.device,
                address: row.address,
                name: row.tag_name,
                unit: row.uom,
                class: if row.status == "confirmed" {
                    row.equipment_class
                } else {
                    String::new()
                },
                confirmed: row.status == "confirmed",
            });
        }
    }
    let mut merged = BTreeMap::<(String, String, bool), Point>::new();
    for point in points {
        let key = (point.device.clone(), point.address.clone(), point.confirmed);
        if let Some(previous) = merged.get_mut(&key) {
            if !point.name.is_empty() {
                previous.name = point.name;
            }
            if !point.unit.is_empty() {
                previous.unit = point.unit;
            }
            if !point.class.is_empty() {
                previous.class = point.class;
            }
            previous.confirmed |= point.confirmed;
        } else {
            merged.insert(key, point);
        }
    }
    Ok((merged.into_values().collect(), devices))
}
fn report(saved: &Saved, new: usize) {
    println!("{new} new file revisions; evidence kept by SHA-256; names remain proposals");
    let mut unknowns = BTreeMap::<&str, usize>::new();
    for (id, place) in &saved.places {
        let mut counts = BTreeMap::<String, usize>::new();
        println!("Place {id}: {}", place.path.display());
        for revision in saved
            .revisions
            .iter()
            .filter(|r| r.locations.iter().any(|(p, _)| p == id))
        {
            if revision.claims.is_empty() {
                *counts.entry("unknown".into()).or_default() += 1;
            }
            for claim in &revision.claims {
                *counts.entry(claim.reader.clone()).or_default() += 1;
            }
            println!(
                "  {}: {}",
                revision.digest,
                if revision.claims.is_empty() {
                    format!("unknown type {} — device not known", revision.file_type)
                } else {
                    revision
                        .claims
                        .iter()
                        .map(|c| {
                            format!(
                                "{} — {}",
                                c.reader,
                                c.device.as_deref().unwrap_or("device not known")
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("; ")
                }
            );
        }
        for (kind, count) in counts {
            println!("  {count} files: {kind}");
        }
        for notice in &place.notices {
            println!("  {notice}");
        }
    }
    for revision in saved.revisions.iter().filter(|r| r.claims.is_empty()) {
        *unknowns.entry(&revision.file_type).or_default() += 1;
    }
    if let Some((kind, count)) = unknowns
        .into_iter()
        .max_by_key(|(kind, count)| (*count, *kind))
    {
        println!("Most wanted reader: {count} files of type {kind}");
    }
}
pub(super) async fn poll(config: &Path, factory: &dyn BrowseFactory) -> Result<()> {
    let policy = crate::settings::effective(config)?;
    if !crate::names::directory(config).join(STATE).is_file() {
        return Ok(());
    }
    let _lock =
        crate::mapping_export::lock_destination(&crate::names::directory(config).join(STATE))?;
    let mut saved = load(config, policy)?;
    let new = scan(config, &mut saved, policy, factory).await?;
    save(config, &saved, policy)?;
    if new > 0 {
        report(&saved, new);
    }
    Ok(())
}
pub(super) fn command(
    config: &Path,
    command: &crate::cli::NamesCommand,
    factory: &dyn BrowseFactory,
) -> Result<()> {
    use crate::cli::NamesCommand;
    let policy = crate::settings::effective(config)?;
    let root = crate::names::directory(config);
    kyubi_fs::create_dir_durable(&root)?;
    let _lock = crate::mapping_export::lock_destination(&root.join(STATE))?;
    let mut saved = load(config, policy)?;
    match command {
        NamesCommand::AddPlace {
            id,
            folder,
            policy: file,
        } => {
            ensure!(
                !id.trim().is_empty() && !id.chars().any(char::is_control),
                "A place needs a readable ID"
            );
            ensure!(
                !saved.places.contains_key(id),
                "Place already exists; existing place unchanged"
            );
            let budget: Budget = match file {
                Some(p) => toml::from_str(std::str::from_utf8(&kyubi_fs::read_bounded(
                    p,
                    policy.runtime.runtime_input_max_bytes,
                )?)?)?,
                None => default_budget()?,
            };
            ensure!(folder.is_dir(), "A place must be an existing folder");
            ensure!(
                saved.places.len() < policy.admission.max_capacity.get(),
                "Place count budget reached"
            );
            saved.places.insert(
                id.clone(),
                Place {
                    path: std::path::absolute(folder)?,
                    budget,
                    notices: vec![],
                },
            );
            save(config, &saved, policy)?;
            println!(
                "Place {id} added, read-only: {} entries, depth {}, {} bytes, {} ms",
                budget.files, budget.depth, budget.bytes, budget.elapsed_ms
            );
        }
        NamesCommand::Found => {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            let new = runtime.block_on(scan(config, &mut saved, policy, factory))?;
            save(config, &saved, policy)?;
            report(&saved, new);
        }
        NamesCommand::Missing { words: file } | NamesCommand::Answer { words: file, .. } => {
            let (points, devices) = facts(config, &saved, policy)?;
            let lines = missing(
                &points,
                &devices,
                &saved.revisions,
                &words(file.as_deref(), policy)?,
            )
            .map_err(anyhow::Error::msg)?;
            if let NamesCommand::Answer {
                id,
                by,
                text,
                file,
                does_not_exist,
                ..
            } = command
            {
                let original = lines.iter().find(|l| &l.id == id).cloned();
                let mut request = original.clone();
                if request.is_none() {
                    for parent in &saved.proposals {
                        if !lines.iter().any(|line| line.id == parent.request.id) {
                            continue;
                        }
                        for candidate in &parent.candidates {
                            let point = candidate_request(&parent.request, candidate)
                                .map_err(anyhow::Error::msg)?;
                            if &point.id == id {
                                request = Some(point);
                            }
                        }
                    }
                }
                let request =
                    request.context("Missing line changed or unknown; run names missing again")?;
                let candidates = if *does_not_exist && original.is_some() {
                    peers(&request, &points)
                } else {
                    vec![]
                };
                let answer = if *does_not_exist {
                    Answer::DoesNotExist
                } else if let Some(path) = file {
                    let path = std::path::absolute(path)?;
                    ensure!(path.exists(), "Answer evidence does not exist");
                    let digest = if path.is_file() {
                        let bytes =
                            kyubi_fs::read_bounded(&path, policy.runtime.runtime_input_max_bytes)?;
                        crate::names::write(
                            &root.join("evidence").join(hash(&bytes)),
                            &bytes,
                            policy,
                        )?;
                        Some(hash(&bytes))
                    } else {
                        None
                    };
                    Answer::Evidence { path, digest }
                } else {
                    Answer::Text {
                        value: text.clone().context("Choose one answer")?,
                    }
                };
                ensure!(
                    saved.proposals.len() < policy.admission.max_capacity.get(),
                    "Answer admission budget reached"
                );
                let proposal = proposal(
                    request,
                    answer,
                    by.clone(),
                    crate::mapping_export::utc_text(std::time::SystemTime::now()),
                    candidates,
                )
                .map_err(anyhow::Error::msg)?;
                println!(
                    "Answer proposed by {}; not applied. {} one-point peer candidates; use names answers",
                    proposal.by,
                    proposal.candidates.len()
                );
                saved.proposals.push(proposal);
                save(config, &saved, policy)?;
            } else {
                for line in lines {
                    println!(
                        "{} | {} | {} | {} | What would fill it: {} | Usually held by: {}",
                        line.id,
                        line.device,
                        line.address.as_deref().unwrap_or("whole device"),
                        line.words.missing,
                        line.words.needs,
                        line.words.holder
                    );
                }
            }
        }
        NamesCommand::Answers => {
            for p in &saved.proposals {
                println!(
                    "{} | {} | {} | {} | proposal only | {}",
                    p.request.id,
                    p.request.device,
                    p.by,
                    p.at,
                    serde_json::to_string(&p.answer)?
                );
                for c in &p.candidates {
                    let point = candidate_request(&p.request, c).map_err(anyhow::Error::msg)?;
                    if saved
                        .proposals
                        .iter()
                        .any(|answer| answer.request.id == point.id)
                    {
                        continue;
                    }
                    println!(
                        "  Next point to confirm or correct: {} | {} | {} | {} | {} | from confirmed device {}. Answer with names answer {} --by PERSON --text ANSWER; proposal only",
                        point.id, p.request.device, c.address, c.name, c.unit, c.device, point.id
                    );
                    break;
                }
            }
        }
        _ => anyhow::bail!("Not a place command"),
    }
    Ok(())
}
