//! The installed output selected for a generator set: what a generated screen reads from it,
//! answered by the output's own package from the same signed map, settings and mapped rows as
//! delivery, without opening a connection (docs/designs/output-map-gate.md, "Screens from every
//! output"). The answer is sealed in the site's definitions log; a host without the package
//! (another site, the cloud copy) generates from the sealed answer, refused when it is stale.
use anyhow::{Context, Result, anyhow, ensure};
use kyubi_adapter_contract::adapter::ResourceKind;
use kyubi_adapter_contract::adapter_sink::ScreenAnswer;
use kyubi_collector::output_contracts;
use kyubi_collector::output_records::{self, MadeFrom};
use std::path::Path;

/// What a screen reads from the selected output and what that answer was made from.
pub(super) struct Answered {
    pub answer: ScreenAnswer,
    pub made_from: MadeFrom,
    pub language: Option<String>,
}

pub(super) fn roles(
    config: &Path,
    mut installed: kyubi_adapter_contract::installed_sources::InstalledSources,
    output: &str,
    signals: &[kyubi_generator::views::Signal],
) -> Result<Answered> {
    let (library, settings) = output_contracts::library()?;
    // Only the map the site sealed: a contract file that differs from its record is refused.
    let contract = output_contracts::verified(config, output, &settings)?
        .with_context(|| format!("output {output} has no signed map"))?;
    ensure!(
        contract.output == output && contract.direction.is_out() && contract.version > 0,
        "invalid signed map for {output}"
    );
    let (id, _) = contract
        .base
        .rsplit_once('@')
        .context("signed map has no schema version")?;
    let schema = library
        .get(id)
        .context("signed map's edge schema is unavailable")?;
    ensure!(
        schema.cite() == contract.base,
        "signed map's edge schema version changed"
    );
    let folder = output_contracts::folder(config);
    installed
        .connections
        .retain(|c| c.enabled && c.id == output && c.resource == ResourceKind::Sink);
    ensure!(
        installed.connections.len() <= 1,
        "more than one enabled output named {output}"
    );
    let connection = installed.connections.first().cloned();
    let mappings = kyubi_collector::run_kokonoe::delivery_mappings(config).ok();
    let runtime = connection.as_ref().and_then(|c| c.runtime.clone());
    installed
        .runtimes
        .retain(|r| Some(&r.id) == runtime.as_ref());
    let policy = kyubi_collector::settings::effective(config)?;
    let launch = if connection.is_some() {
        kyubi_config::installed_sources::resolve_all(
            &kyubi_collector::state::dir(config),
            &installed,
            policy.packages,
            policy.packages.executable_bytes,
        )
        .ok()
        .and_then(|mut all| all.pop())
    } else {
        None
    };
    let Some(launch) = launch else {
        // The package is not installed here: the sealed answer, if it still holds.
        let (made_from, answer) =
            output_records::verified_answer(config, &folder, output, settings.max_bytes)?
                .ok_or_else(|| {
                    anyhow!(
                        "output {output} is not installed here and no screen answer is sealed for it: generate once where it is installed"
                    )
                })?;
        let now = MadeFrom {
            map: contract.digest(),
            settings: match &connection {
                Some(c) => output_records::digest_of(&c.settings)?,
                None => made_from.settings.clone(),
            },
            mapping: match &mappings {
                Some(rows) => output_records::digest_of(rows)?,
                None => made_from.mapping.clone(),
            },
            // Not installed here: the package it was made with is the one the site runs.
            package: made_from.package.clone(),
        };
        if let Some(why) = made_from.stale(&now) {
            anyhow::bail!(
                "the sealed screen answer of {output} was {why}: generate again where it is installed"
            );
        }
        return Ok(Answered {
            answer,
            made_from,
            language: contract.language,
        });
    };
    let mappings = mappings.context("the site's mapping cannot be read")?;
    let made_from = output_records::made_from(
        &contract.digest(),
        &launch.connection.settings,
        &mappings,
        &launch.package,
    )?;
    let identities = signals
        .iter()
        .map(|s| kyubi_adapter_contract::adapter_sink::SignalIdentity {
            device: s.device.clone(),
            address: s.address.clone(),
        })
        .collect();
    let answer = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(kyubi_collector::run_kokonoe::query_roles(
            config,
            launch,
            output_contracts::mapped_lines(&contract, schema),
            identities,
            mappings,
        ))
        .with_context(|| format!("output {output} cannot tell a generated screen what to read"))?;
    let sealed = output_records::make(output, made_from.clone(), &answer, settings.max_bytes)?;
    let kept = output_records::answer_record(config, output)?;
    if kept.is_none_or(|k| k.made_from != sealed.made_from || k.answer != sealed.answer) {
        let log = kyubi_collector::definitions_log::Writing::definitions(config);
        output_records::seal_answer(&log, &folder, &sealed)?;
    }
    Ok(Answered {
        answer,
        made_from,
        language: contract.language,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// A host without the output's package (another site, the cloud copy) generates from the
    /// sealed answer while it still holds; once the map is signed again it is refused as made
    /// from an older map, never used.
    #[test]
    fn a_host_without_the_package_generates_from_the_sealed_answer_until_it_is_stale() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("channels.toml");
        std::fs::write(
            &config,
            format!(
                "[edge]\nid = \"edge-test\"\nstate_dir = {:?}\n",
                dir.path().join("state")
            ),
        )
        .unwrap();
        let central = kyubi_output_mapping::Central::shipped().unwrap();
        let (library, settings) = output_contracts::library().unwrap();
        let schema = library.get("sql-context").unwrap();
        let mut contract = kyubi_output_mapping::Contract::propose("db", schema, &central, None);
        contract.version = 1;
        let folder = output_contracts::folder(&config);
        std::fs::create_dir_all(&folder).unwrap();
        let log = kyubi_collector::definitions_log::Writing::definitions(&config);
        let sign = |c: &kyubi_output_mapping::Contract| {
            output_records::seal_signed(&log, c, "anna").unwrap();
            kyubi_fs::save(&folder.join("db.json"), &serde_json::to_vec(c).unwrap()).unwrap();
        };
        sign(&contract);
        // No package here and nothing sealed: refused with what to do.
        let why = format!(
            "{:#}",
            roles(&config, Default::default(), "db", &[]).err().unwrap()
        );
        assert!(why.contains("no screen answer is sealed"), "{why}");
        let mapping = kyubi_collector::run_kokonoe::delivery_mappings(&config)
            .map(|rows| output_records::digest_of(&rows).unwrap())
            .unwrap_or_else(|_| "made where it is installed".into());
        let made_from = MadeFrom {
            map: contract.digest(),
            settings: "settings at the site".into(),
            mapping,
            package: "package at the site".into(),
        };
        let answer = ScreenAnswer {
            names: [("table".to_owned(), "readings".to_owned())].into(),
            ..Default::default()
        };
        let sealed =
            output_records::make("db", made_from.clone(), &answer, settings.max_bytes).unwrap();
        output_records::seal_answer(&log, &folder, &sealed).unwrap();
        let answered = roles(&config, Default::default(), "db", &[]).unwrap();
        assert_eq!((answered.answer, answered.made_from), (answer, made_from));
        // The map is signed again: the sealed answer is stale and refused.
        contract.version = 2;
        contract.line.pop();
        sign(&contract);
        let why = format!(
            "{:#}",
            roles(&config, Default::default(), "db", &[]).err().unwrap()
        );
        assert!(why.contains("made from an older map"), "{why}");
    }
}
