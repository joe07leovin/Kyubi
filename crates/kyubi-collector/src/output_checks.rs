//! Reading is checked as a whole; each output alone (hole 41). Every path that resolves or
//! validates connections (start, live reload, the outputs' own hosts, admitting a change, the
//! screens' Test, "Will send" and "What arrived") goes through here, so one output that cannot
//! start holds only itself and never stops reading, another output or a later change.
use kyubi_adapter_contract::{
    adapter::ResourceKind,
    configuration::ConfigurationPolicy,
    installed_sources::{InstalledConnection, InstalledSources},
};
use kyubi_config::installed_sources::Launch;
use kyubi_sink_process::Held;
use std::path::Path;

/// The reading part of `installed`: every connection but the outputs, every runtime.
#[must_use]
pub fn reading(installed: &InstalledSources) -> InstalledSources {
    InstalledSources {
        connections: installed
            .connections
            .iter()
            .filter(|c| c.resource != ResourceKind::Sink)
            .cloned()
            .collect(),
        ..installed.clone()
    }
}

/// What admitting `candidate` checks as a whole: reading, every output that is new or changed
/// from `current`, one whose name another connection also has, and `also` (the connection a
/// person is testing). An output unchanged from the running revision is not checked again: if
/// it cannot start, its host holds it alone, and it never refuses a change elsewhere.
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
                    || current.is_none_or(|current| !current.connections.contains(c))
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
        runtimes: installed
            .runtimes
            .iter()
            .filter(|runtime| connection.runtime.as_ref() == Some(&runtime.id))
            .cloned()
            .collect(),
        ..installed.clone()
    };
    one.validate(policy.admission)
        .map_err(|e| held(e.to_string()))?;
    let launch = kyubi_config::installed_sources::resolve_all(
        state,
        &one,
        policy.packages,
        policy.packages.executable_bytes,
    )
    .map_err(held)?
    .pop()
    .ok_or_else(|| held("its package did not resolve".into()))?;
    kyubi_integration::sources::validate(
        &one,
        std::slice::from_ref(&launch.package),
        policy.admission,
    )
    .map_err(held)?;
    Ok(launch)
}

/// The launch of the one configured, enabled output `id`, as its host would start it.
///
/// # Errors
/// No such output is configured, or it cannot start (its reason, in plain words).
pub fn launch(config: &Path, id: &str) -> anyhow::Result<Launch> {
    let channels = crate::workspace::load(config)?;
    let policy = crate::settings::effective(config)?;
    let mut outputs = channels
        .installed
        .connections
        .iter()
        .filter(|c| c.enabled && c.resource == ResourceKind::Sink);
    let connection = outputs
        .find(|c| c.id == id)
        .ok_or_else(|| anyhow::anyhow!("no output named {id} is configured here"))?;
    let repeated = channels
        .installed
        .connections
        .iter()
        .filter(|c| c.enabled && c.resource == ResourceKind::Sink && c.id == id)
        .count()
        > 1;
    output(
        &crate::state::dir(config),
        &channels.installed,
        connection,
        repeated,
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
