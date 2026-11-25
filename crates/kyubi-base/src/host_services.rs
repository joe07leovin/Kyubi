//! Implementations of the host capabilities injected into optional roles.
use std::{future::Future, path::Path, pin::Pin};
use tokio_util::sync::CancellationToken;

/// Production host services wired into the program.
pub struct Host;

impl kyubi_role_interface::Launch for Host {
    fn check_filesystem(&self, path: &Path) -> anyhow::Result<String> {
        crate::workspace_context::check_wal_filesystem(path)
    }
    fn stop_on_signal(&self, stop: CancellationToken) -> Pin<Box<dyn Future<Output = ()> + Send>> {
        Box::pin(crate::launch::stop_on_signal(stop))
    }
}
impl kyubi_role_interface::ConnectionExport for Host {
    fn exported(
        &self,
        config: &Path,
    ) -> anyhow::Result<kyubi_adapter_contract::installed_sources::SourceCandidate> {
        crate::connections::exported(config)
    }
}

impl kyubi_role_interface::CapturedMapping for Host {
    fn captured_rows(
        &self,
        path: &Path,
        schema: &kyubi_context::mapping_schema::MappingSchema,
        limit: std::num::NonZeroUsize,
    ) -> anyhow::Result<Vec<kyubi_context::mapping_rules::RawMappingRow>> {
        Ok(crate::mapping_view::load_captured(path, schema, limit)?.rows)
    }
}

use kyubi_adapter_contract::{
    adapter_capabilities::DiscoveredChannel, installed_sources::SourceCandidate,
};
use kyubi_context::{
    mapping_rules::RawMappingRow, mapping_schema::MappingSchema, mapping_workbook::RuleLine,
    schema_pack::Engine,
};
use kyubi_core::{KindOwners, SourceChannel, TimestampMs};

use kyubi_role_interface::RolePorts;

fn services(
    credentials: std::sync::Arc<dyn kyubi_credentials::CredentialProvider>,
) -> impl FnOnce(
    &std::path::Path,
    kyubi_core::EdgeId,
    kyubi_adapter_contract::configuration::ConfigurationPolicy,
) -> anyhow::Result<crate::connections::ProbeServices> {
    move |config, edge, policy| {
        let factory = crate::package_factory(config, edge, policy, credentials)?;
        Ok(crate::connections::ProbeServices {
            source: factory.clone(),
            browse: factory.clone(),
            setup: factory,
        })
    }
}

impl kyubi_role_interface::Mapping for Host {
    fn demo_channels(&self) -> anyhow::Result<Vec<SourceChannel>> {
        crate::mapping_import::demo_channels()
    }
    fn stored_rules(&self, schema: &MappingSchema, path: &Path) -> anyhow::Result<Vec<RuleLine>> {
        crate::mapping_export::read_stored_rules(schema, path)
    }
    fn model(
        &self,
        rows: Vec<RawMappingRow>,
        configured: &[SourceChannel],
        engine: &Engine,
    ) -> anyhow::Result<kyubi_role_interface::Model> {
        crate::model_show::build(
            &crate::mapping_view::Stored { rows },
            configured,
            None,
            engine,
        )
    }
    fn check(
        &self,
        ports: &RolePorts,
        config: &Path,
        file: &Path,
        demo: bool,
        problems: &mut dyn std::io::Write,
    ) -> anyhow::Result<()> {
        crate::commands::mapping_import::check_with(
            ports,
            config,
            &crate::cli::MappingCheckArgs {
                file: file.into(),
                into: None,
                demo_plant: demo,
            },
            &mut std::io::sink(),
            problems,
        )
        .map(|_| ())
    }
    fn apply_mapping(
        &self,
        ports: &RolePorts,
        config: &Path,
        file: &Path,
        demo: bool,
        by: Option<String>,
        now: fn() -> TimestampMs,
    ) -> anyhow::Result<()> {
        crate::commands::mapping_import::run_with_clock(
            ports,
            config,
            &crate::cli::MappingImportArgs {
                allow_unprotected: false,
                file: file.into(),
                yes: true,
                into: None,
                demo_plant: demo,
                by,
                edge: None,
            },
            &mut std::io::empty(),
            &mut std::io::sink(),
            &mut std::io::sink(),
            now,
        )
        .map(|_| ())
    }
}

impl kyubi_role_interface::Setup for Host {
    fn add_connection(
        &self,
        config: &Path,
        candidate: &mut SourceCandidate,
        adapter: &str,
        version: &str,
        id: &str,
    ) -> anyhow::Result<()> {
        crate::connections::add_connection(config, candidate, adapter, version, id, None)
    }
    fn apply_candidate(
        &self,
        config: &Path,
        candidate: SourceCandidate,
        text: String,
        owners: &KindOwners,
        by: &str,
    ) -> anyhow::Result<String> {
        let credentials = crate::secrets::resolver(config);
        crate::connections::apply_candidate(
            config,
            candidate,
            text,
            None,
            false,
            credentials.as_ref(),
            owners,
            &mut |_| true,
            services(credentials.clone()),
            Some(by),
        )
    }
    fn probe(
        &self,
        config: &Path,
        candidate: SourceCandidate,
        text: String,
        owners: &KindOwners,
        request: kyubi_role_interface::Probe<'_>,
        on_found: &mut (dyn FnMut(&DiscoveredChannel) -> bool + Send),
    ) -> anyhow::Result<Vec<kyubi_engine_api::SeenReading>> {
        let credentials = crate::secrets::resolver(config);
        let (_, mut launches, _) =
            crate::connections::review_candidate(config, candidate, text, credentials.as_ref())?;
        launches.retain(|l| l.connection.id == request.id);
        let preview = crate::connections::Preview::new(request.keep);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(crate::connections::probe(
            config,
            launches,
            false,
            crate::connections::ProbeContext {
                credentials: credentials.as_ref(),
                owners,
                preview: Some(&preview),
            },
            request.browse.then_some((request.id, None)),
            on_found,
            services(credentials.clone()),
        ))?;
        Ok(preview
            .newest()
            .into_iter()
            .map(|s| kyubi_engine_api::SeenReading {
                address: s.address,
                value: s.value,
                at_ms: s.at_ms,
            })
            .collect())
    }
    fn retained_guard(&self, config: &Path, store: &Path) -> anyhow::Result<Option<String>> {
        crate::connections::retained_connection_guard(config, store)
    }
    fn check_secrets(&self, config: &Path) -> anyhow::Result<()> {
        crate::secrets::store(config)?;
        Ok(())
    }
    fn change_secret(&self, config: &Path, name: &str, value: Option<&str>) -> anyhow::Result<()> {
        let store = crate::secrets::store(config)?;
        match value {
            Some(value) => store.put(name, value)?,
            None => store.remove(name)?,
        }
        Ok(())
    }
}

impl kyubi_role_interface::ScreenHost for Host {
    fn command(&self) -> clap::Command {
        use clap::CommandFactory as _;
        crate::cli::Cli::command()
    }
}
