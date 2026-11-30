//! Reading is checked as a whole; each output alone (hole 41). Every path that resolves or
//! validates connections (start, live reload, the outputs' own hosts, admitting a change, the
//! screens' Test, "Will send" and "What arrived") goes through here, so one output that cannot
//! start holds only itself and never stops reading, another output or a later change.
use kyubi_adapter_contract::{
    adapter::ResourceKind,
    configuration::ConfigurationPolicy,
    installed_sources::{InstalledConnection, InstalledSources, RuntimeProfile},
};
use kyubi_config::installed_sources::Launch;
use kyubi_sink_process::Held;
use std::path::Path;

/// The reading part of `installed`: every connection but the outputs, every runtime but the
/// ones only outputs use (each output checks its own runtime alone, and is held if it fails).
#[must_use]
pub fn reading(installed: &InstalledSources) -> InstalledSources {
    let uses =
        |c: &InstalledConnection, runtime: &RuntimeProfile| c.runtime.as_ref() == Some(&runtime.id);
    let connections: Vec<_> = installed
        .connections
        .iter()
        .filter(|c| c.resource != ResourceKind::Sink)
        .cloned()
        .collect();
    InstalledSources {
        runtimes: installed
            .runtimes
            .iter()
            .filter(|runtime| {
                connections.iter().any(|c| uses(c, runtime))
                    || !installed
                        .connections
                        .iter()
                        .any(|c| c.resource == ResourceKind::Sink && uses(c, runtime))
            })
            .cloned()
            .collect(),
        connections,
        ..installed.clone()
    }
}

/// The runtimes `connection` uses in `installed`.
fn runtimes_of<'a>(
    installed: &'a InstalledSources,
    connection: &InstalledConnection,
) -> Vec<&'a RuntimeProfile> {
    installed
        .runtimes
        .iter()
        .filter(|runtime| connection.runtime.as_ref() == Some(&runtime.id))
        .collect()
}

/// What admitting `candidate` checks as a whole: reading, every output that is new or changed
/// from `current` (its runtime changed or gone counts), one whose name another connection also
/// has, and `also` (the connection a person is testing). An output unchanged from the running
/// revision is not checked again: if it cannot start, its host holds it alone, and it never
/// refuses a change elsewhere.
#[must_use]
pub fn admitted(
    candidate: &InstalledSources,
    current: Option<&InstalledSources>,
    also: Option<&str>,
) -> InstalledSources {
    let clashes = |c: &InstalledConnection| {
        candidate
            .connections
            .iter()
            .filter(|other| other.id == c.id)
            .count()
            > 1
    };
    InstalledSources {
        connections: candidate
            .connections
            .iter()
            .filter(|c| {
                c.resource != ResourceKind::Sink
                    || also == Some(c.id.as_str())
                    || clashes(c)
                    || current.is_none_or(|current| {
                        !current.connections.contains(c)
                            || runtimes_of(current, c) != runtimes_of(candidate, c)
                    })
            })
            .cloned()
            .collect(),
        ..candidate.clone()
    }
}

/// `admitted` against the revision running at `config` now (none readable: every output is
/// checked), for admitting candidates.
pub fn admitting(
    config: &Path,
    also: Option<&str>,
) -> Box<dyn Fn(&InstalledSources) -> InstalledSources> {
    let current = crate::workspace::load(config).ok().map(|c| c.installed);
    let also = also.map(str::to_owned);
    Box::new(move |candidate| admitted(candidate, current.as_ref(), also.as_deref()))
}

/// One output alone, with every check reading gets as a whole: a name of its own, settings
/// within admission, a known runtime, its pinned package installed, valid credential
/// declarations, a valid delivery declaration and no selected channels. `repeated` says an
/// earlier output of the same revision has its name. Why not, as `Held`, otherwise.
///
/// # Errors
/// The output cannot start; only it is held.
pub fn output(
    state: &Path,
    installed: &InstalledSources,
    connection: &InstalledConnection,
    repeated: bool,
    policy: &ConfigurationPolicy,
) -> Result<Launch, Held> {
    let id = &connection.id;
    let held = |why: String| Held::new(why.clone(), format!("output {id}: {why}"));
    if repeated
        || installed
            .connections
            .iter()
            .any(|c| c.id == *id && (c.resource != ResourceKind::Sink || !c.enabled))
    {
        return Err(Held::new(
            format!("{id} has the same name as another connection: rename one of them"),
            format!("output {id}: another connection has the id {id}"),
        ));
    }
    let one = InstalledSources {
        connections: vec![connection.clone()],
        runtimes: runtimes_of(installed, connection)
            .into_iter()
            .cloned()
            .collect(),
        ..installed.clone()
    };
    one.validate(policy.admission)
        .map_err(|e| held(e.to_string()))?;
    one.validate_readiness(policy.runtime.handover_timeout_ms)
        .map_err(|e| {
            Held::new(
                format!(
                    "{id} waits longer for an answer than Kyubi waits for it to be ready: shorten its wait on the output's set-up page"
                ),
                format!("output {id}: {e}"),
            )
        })?;
    let launch = kyubi_config::installed_sources::resolve_all(
        state,
        &one,
        policy.packages,
        policy.packages.executable_bytes,
    )
    .map_err(held)?
    .pop()
    .ok_or_else(|| held("its package did not resolve".into()))?;
    // Settings saved under names this version no longer takes: held with why, never read
    // under the old names (start carries them first: `workspace::carry_settings`).
    let manifest = &launch.package.manifest;
    match manifest
        .compatibility
        .carry(&manifest.setup, &connection.settings)
    {
        Ok(None) => {}
        Ok(Some(_)) => {
            return Err(Held::new(
                "it was set up by an earlier version and its settings are not carried yet: start Kyubi again to carry them",
                format!("output {id}: its saved settings are not carried into this version yet"),
            ));
        }
        Err(why) => {
            return Err(Held::new(
                "it was set up by an earlier version whose settings this version cannot take: set it up again",
                format!("output {id}: its saved settings do not carry: {why}"),
            ));
        }
    }
    kyubi_integration::sources::validate(
        &one,
        std::slice::from_ref(&launch.package),
        policy.admission,
    )
    .map_err(held)?;
    Ok(launch)
}

/// Whether an earlier one of `outputs` (a host's, in configuration order) has the name of the
/// `n`th: that one is held, the first keeps its name. The host and the screens ask the same.
#[must_use]
pub fn repeated(outputs: &[InstalledConnection], n: usize) -> bool {
    outputs
        .get(n)
        .is_some_and(|this| outputs.iter().take(n).any(|c| c.id == this.id))
}

/// The launch of the one configured, enabled output `id`, as its host would start it.
///
/// # Errors
/// No such output is configured, or it cannot start (its reason, in plain words).
pub fn launch(config: &Path, id: &str) -> anyhow::Result<Launch> {
    let channels = crate::workspace::load(config)?;
    let policy = crate::settings::effective(config)?;
    let outputs: Vec<_> = channels
        .installed
        .connections
        .iter()
        .filter(|c| c.enabled && c.resource == ResourceKind::Sink)
        .cloned()
        .collect();
    // The first output with this name is the one its host runs; a later one is held there.
    let n = outputs
        .iter()
        .position(|c| c.id == id)
        .ok_or_else(|| anyhow::anyhow!("no output named {id} is configured here"))?;
    output(
        &crate::state::dir(config),
        &channels.installed,
        &outputs[n],
        repeated(&outputs, n),
        &policy,
    )
    .map_err(|held| {
        tracing::info!("{}", held.details);
        anyhow::anyhow!("{}", held.reason)
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn connection(id: &str, resource: ResourceKind) -> InstalledConnection {
        let policy =
            kyubi_config::input::parse_toml(kyubi_config::installed_sources::DEFAULTS).unwrap();
        InstalledConnection {
            resource,
            id: id.into(),
            adapter: "fixture".into(),
            version: "1.0.0".into(),
            digest: kyubi_core::Hash32::from_bytes([7; 32]).to_string(),
            runtime: None,
            enabled: true,
            settings: kyubi_adapter_contract::connection_setup::SetupDraft {
                adapter: "fixture".into(),
                values: Default::default(),
            },
            channels: vec![],
            policy,
        }
    }
    fn sources(connections: Vec<InstalledConnection>) -> InstalledSources {
        InstalledSources {
            runtimes: vec![],
            connections,
            submitted: String::new(),
        }
    }

    /// Admitting a change checks reading and the outputs it changes; an unchanged output
    /// (held or not) is not checked again unless its name clashes or it is the one tested.
    #[test]
    fn admitting_a_change_checks_only_the_outputs_it_changes() {
        let plc = connection("plc", ResourceKind::Signals);
        let lake = connection("lake", ResourceKind::Sink);
        let current = sources(vec![plc.clone(), lake.clone()]);
        let mut edited = plc.clone();
        edited.enabled = false;
        let candidate = sources(vec![edited.clone(), lake.clone()]);
        let ids = |s: InstalledSources| s.connections.into_iter().map(|c| c.id).collect::<Vec<_>>();
        assert_eq!(ids(admitted(&candidate, Some(&current), None)), ["plc"]);
        assert_eq!(
            ids(admitted(&candidate, Some(&current), Some("lake"))),
            ["plc", "lake"]
        );
        assert_eq!(ids(admitted(&candidate, None, None)), ["plc", "lake"]);
        let mut changed = lake.clone();
        changed.version = "2.0.0".into();
        assert_eq!(
            ids(admitted(
                &sources(vec![plc.clone(), changed]),
                Some(&current),
                None
            )),
            ["plc", "lake"]
        );
        let clash = connection("lake", ResourceKind::Signals);
        assert_eq!(
            ids(admitted(&sources(vec![clash, lake]), Some(&current), None)),
            ["lake", "lake"]
        );
    }

    fn runtime(id: &str) -> RuntimeProfile {
        RuntimeProfile {
            id: id.into(),
            executable: "/usr/bin/python3".into(),
            sha256: kyubi_core::Hash32::from_bytes([1; 32]).to_string(),
            arguments: vec!["{artifact}".into()],
        }
    }
    fn using(id: &str, runtime: &str) -> InstalledConnection {
        InstalledConnection {
            runtime: Some(runtime.into()),
            ..connection(id, ResourceKind::Sink)
        }
    }

    /// A change that removes or edits a runtime an unchanged output uses changes that output:
    /// admitting it checks the output, and removing the runtime is refused.
    #[test]
    fn removing_a_runtime_an_output_uses_is_refused() {
        let admission = crate::settings::bootstrap().admission;
        let plc = connection("plc", ResourceKind::Signals);
        let lake = using("lake", "r");
        let current = InstalledSources {
            runtimes: vec![runtime("r")],
            ..sources(vec![plc.clone(), lake.clone()])
        };
        current.validate(admission).unwrap();
        let removed = sources(vec![plc.clone(), lake.clone()]);
        let checked = admitted(&removed, Some(&current), None);
        assert!(checked.connections.contains(&lake));
        assert!(matches!(
            checked.validate(admission),
            Err(kyubi_adapter_contract::installed_sources::SourceConfigError::MissingRuntime)
        ));
        let mut edited = runtime("r");
        edited.arguments = vec!["-I".into(), "{artifact}".into()];
        let edited = InstalledSources {
            runtimes: vec![edited],
            ..sources(vec![plc, lake.clone()])
        };
        assert!(
            admitted(&edited, Some(&current), None)
                .connections
                .contains(&lake)
        );
        assert!(
            !admitted(&current, Some(&current), None)
                .connections
                .contains(&lake)
        );
    }

    /// The host and the screens hold the same one of two outputs with one name: the later.
    #[test]
    fn the_later_of_two_outputs_with_one_name_is_held() {
        let outputs = vec![
            connection("lake", ResourceKind::Sink),
            connection("sea", ResourceKind::Sink),
            connection("lake", ResourceKind::Sink),
        ];
        let held: Vec<_> = (0..outputs.len()).map(|n| repeated(&outputs, n)).collect();
        assert_eq!(held, [false, false, true]);
    }

    /// A runtime only outputs use is not reading's: one that is not valid holds those outputs
    /// alone, and reading (and loading the revision for it) goes on.
    #[test]
    fn a_runtime_only_outputs_use_holds_them_not_reading() {
        let dir = tempfile::tempdir().unwrap();
        let admission = crate::settings::bootstrap().admission;
        let mut broken = runtime("out");
        broken.arguments = vec![];
        let reader = InstalledConnection {
            runtime: Some("shared".into()),
            ..connection("plc", ResourceKind::Signals)
        };
        let lake = using("lake", "out");
        let installed = InstalledSources {
            runtimes: vec![runtime("shared"), broken, runtime("spare")],
            ..sources(vec![reader, lake.clone(), using("sea", "shared")])
        };
        let part = reading(&installed);
        let ids: Vec<_> = part.runtimes.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["shared", "spare"]);
        part.validate(admission).unwrap();
        let Err(why) = super::output(
            dir.path(),
            &installed,
            &lake,
            false,
            &crate::settings::bootstrap(),
        ) else {
            panic!("an output whose runtime is not valid is held");
        };
        assert!(why.details.starts_with("output lake:"), "{why:?}");
    }

    /// An output with the name of a source is held with why; the source is untouched.
    #[test]
    fn an_output_named_like_a_source_is_held_alone() {
        let dir = tempfile::tempdir().unwrap();
        let plc = connection("plc", ResourceKind::Signals);
        let output = connection("plc", ResourceKind::Sink);
        let installed = sources(vec![plc, output.clone()]);
        let Err(why) = super::output(
            dir.path(),
            &installed,
            &output,
            false,
            &crate::settings::bootstrap(),
        ) else {
            panic!("an output named like a source is held");
        };
        assert_eq!(
            why.reason,
            "plc has the same name as another connection: rename one of them"
        );
        assert_eq!(reading(&installed).connections.len(), 1);
    }
}
