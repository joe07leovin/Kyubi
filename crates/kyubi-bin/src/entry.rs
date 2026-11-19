// CLI composition entry; shared application services remain in their modules.

mod adapter_names;
mod adapter_settings;
mod site_settings;
mod adapters;
mod behaviour;
mod browse;
mod business_preview;
mod cert;
mod channels;
mod cli;
mod connections;
#[path = "../tests/fixtures/demo_plant.rs"]
mod demo_plant;
mod demo_reset;
mod equipment_templates;
mod front_door;
mod inspect;
mod kokonoe_config;
mod log_view;
mod mapping_bundle;
mod mapping_commit;
mod mapping_export;
mod mapping_history;
mod mapping_import;
mod mapping_review;
mod mapping_view;
mod model_show;
mod names;
mod nexo;
mod ontology;
mod ontology_proposals;
mod ontology_show;
mod operations;
mod ops_metrics;
mod parquet_export;
mod replica;
mod rules_ask;
mod run;
mod run_alarms;
mod run_backfill;
mod run_business;
mod run_history;
mod run_kokonoe;
mod run_recovery;
mod run_reload;
mod run_sources;
mod settings;
mod state;
mod style;
mod workspace;
mod workspace_context;

use std::process::ExitCode;

use clap::{CommandFactory as _, FromArgMatches};
use cli::{
    CertCommand, Cli, Command, DemoCommand, MappingCommand, ModelCommand, OntologyCommand,
    StateCommand,
};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!(
                "{}: {}",
                env!("CARGO_BIN_NAME"),
                style::bad(style::Stream::Err, plain_error(&error))
            );
            ExitCode::FAILURE
        }
    }
}

// Only composition constructs the concrete package host. Application workers
// receive the segregated factory port and own their mutable source sessions.
fn package_factory(
    config: &std::path::Path,
    edge: kyubi_core::EdgeId,
    policy: kyubi_core::configuration::ConfigurationPolicy,
    credentials: std::sync::Arc<dyn kyubi_core::credentials::CredentialProvider>,
) -> anyhow::Result<std::sync::Arc<kyubi_source_process::Factory>> {
    use kyubi_core::{SourceError, adapter_source::*};
    use std::{ffi::OsString, sync::Arc};
    let state = std::path::absolute(state::dir(config))?;
    let admission = Arc::new(kyubi_process::Admission::new(
        policy.runtime.max_source_workers,
    )?);
    Ok(Arc::new(kyubi_source_process::Factory::new(
        move |instance, draft, purpose| {
            let prepare = || -> anyhow::Result<kyubi_source_process::Host> {
                let id = kyubi_core::DeviceId::new(&instance.id)?;
                let launch = kyubi_config::installed_sources::resolve_instance(
                    &state,
                    instance,
                    policy.packages,
                    policy.packages.executable_bytes,
                )
                .map_err(anyhow::Error::msg)?;
                let directory = state
                    .join("adapter-data")
                    .join(&launch.package.manifest.id)
                    .join(id.as_str());
                let mut environment =
                    kyubi_config::installed_sources::environment(&directory.join("temporary"))
                        .map_err(std::io::Error::other)?;
                environment.extend(launch.data_environment);
                environment.insert(COLLECTOR_ID_ENV.into(), OsString::from(edge.as_str()));
                environment.insert(SOURCE_ID_ENV.into(), OsString::from(id.as_str()));
                environment.insert(
                    DATA_DIRECTORY_ENV.into(),
                    directory.canonicalize()?.into_os_string(),
                );
                environment.insert(
                    SECURITY_POLICY_ENV.into(),
                    serde_json::to_string(&instance.security)?.into(),
                );
                environment.insert(
                    MANIFEST_BYTES_ENV.into(),
                    policy.packages.document_bytes.to_string().into(),
                );
                let p = &instance.policy;
                let credentials = if purpose == kyubi_source_process::InvocationPurpose::Setup {
                    None
                } else {
                    Some(kyubi_security::credentials::capture(
                        &launch.package.manifest.credentials,
                        draft.ok_or_else(|| {
                            anyhow::anyhow!("Package operation requires captured settings")
                        })?,
                        credentials.as_ref(),
                        p.request_bytes,
                    )?)
                };
                let host = kyubi_source_process::Host::new(
                    kyubi_process::ProcessSpec {
                        executable: launch.executable,
                        arguments: launch.arguments,
                        environment,
                    },
                    launch.package,
                    kyubi_source_process::Limits {
                        request_timeout_ms: p.request_timeout_ms,
                        close_timeout_ms: p.close_timeout_ms,
                        request_bytes: p.request_bytes,
                        response_bytes: p.response_bytes,
                        io_buffer_bytes: p.io_buffer_bytes,
                        channels: p.channels,
                        values: p.values,
                        payload_bytes: p.payload_bytes,
                        cursor_bytes: p.cursor_bytes,
                    },
                    admission.clone(),
                )?;
                Ok(match credentials {
                    Some(values) => host.with_credentials(values),
                    None => host,
                })
            };
            // Do not propagate executable paths, endpoint strings or credential
            // provider diagnostics through a shared source-error message.
            prepare().map_err(|error| {
                if let Some(error) =
                    error.downcast_ref::<kyubi_core::credentials::CredentialError>()
                {
                    return SourceError::Configuration(error.to_string().into());
                }
                if error.downcast_ref::<std::io::Error>().is_some() {
                    return SourceError::Configuration(
                        format!("{error:#}").replace(['\r', '\n'], " ").into(),
                    );
                }
                SourceError::Configuration(
                    "Package preparation failed; review the pinned runtime, package and settings"
                        .into(),
                )
            })
        },
    ).with_fault_controls(policy.fault_controls)))
}

/// An error for a person: the message and its causes on one line, without the operating system's
/// "(os error N)" tail.
fn plain_error(error: &anyhow::Error) -> String {
    let text = format!("{error:#}");
    if error.chain().any(|cause| {
        cause.is::<std::io::Error>()
            || cause.is::<kyubi_sink_process::Error>()
            || cause.is::<kyubi_source_process::Error>()
    }) {
        return text.replace(['\r', '\n'], " ");
    }
    match text.rfind(" (os error ") {
        Some(at) if text.ends_with(')') => text[..at].to_owned(),
        _ => text,
    }
}

fn run() -> anyhow::Result<()> {
    let matches = Cli::command().get_matches();
    let explicit_config =
        matches.value_source("config") == Some(clap::parser::ValueSource::CommandLine);
    let mut cli = Cli::from_arg_matches(&matches)?;
    if workspace_context::handle(&cli)? {
        return Ok(());
    }
    if !explicit_config
        && cli.command.is_some()
        && !matches!(
            cli.command,
            Some(Command::ExportParquet { .. } | Command::Replica(_) | Command::Nexo { .. })
        )
    {
        workspace_context::resolve(&mut cli)?;
    }
    if !explicit_config
        && cli.state.is_none()
        && matches!(cli.command, Some(Command::Open { .. }))
        && !cli.config.try_exists()?
        && !workspace_context::bootstrap(&mut cli)?
    {
        return Ok(());
    }
    style::init(cli.color);
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_max_level(if matches!(cli.command, Some(Command::Rules(_))) {
            tracing::Level::INFO
        } else {
            tracing::Level::WARN
        })
        .with_ansi(style::enabled(style::Stream::Err))
        .init();
    if let Some(dir) = &cli.state {
        state::set_override(dir.clone());
    }
    if !matches!(cli.command, Some(Command::State(StateCommand::Migrate) | Command::Nexo { .. })) {
        state::refuse_old_layout(&cli.config)?;
    }
    let credentials: std::sync::Arc<dyn kyubi_core::credentials::CredentialProvider> =
        std::sync::Arc::new(kyubi_security::credentials::Resolver::environment());
    match &cli.command {
        Some(Command::Rules(cli::RulesCommand::Draft { sentence })) => {
            rules_ask::run(&cli.config, sentence, credentials.as_ref())
        }
        Some(Command::Nexo { settings }) => nexo::run(settings, credentials.clone()).map_err(Into::into),
        Some(Command::Sites) => nexo::plant_sites(&cli.config).map_err(Into::into),
        Some(Command::Names(args)) => names::command(&cli.config, args, |edge, policy| {
            package_factory(&cli.config, edge, policy, credentials.clone()).map(|factory| {
                factory as std::sync::Arc<dyn kyubi_core::adapter_capabilities::BrowseFactory>
            })
        }),
        Some(Command::Replica(cli::ReplicaCommand::Import { from, to })) => {
            replica::import_command(&cli.config, from, to)
        }
        Some(Command::Kokonoe(cli::KokonoeCommand::Run { replica })) => {
            replica::run_command(&cli.config, replica, credentials.clone())
        }
        Some(Command::Kokonoe(cli::KokonoeCommand::Bookmark { destination, from })) => {
            run_kokonoe::bookmark_command(&cli.config, destination, from)
        }
        Some(Command::Kokonoe(cli::KokonoeCommand::Resend { destination })) => {
            run_kokonoe::resend_command(&cli.config, destination, credentials.clone())
        }
        Some(Command::Connections(args)) => connections::command(
            &cli.config,
            args,
            credentials.as_ref(),
            |config, edge, policy| {
                let factory = package_factory(config, edge, policy, credentials.clone())?;
                Ok(connections::ProbeServices {
                    source: factory.clone(),
                    browse: factory.clone(),
                    setup: factory,
                })
            },
        ),
        Some(Command::Adapters(args)) => adapters::command(&cli.config, args),
        Some(Command::Settings(args)) => settings::command(&cli.config, args),
        Some(Command::AdapterSettings(args)) => adapter_settings::command(&cli.config, args),
        Some(Command::Status { json }) => operations::status(&cli.config, *json),
        Some(Command::Open { by, setup_draft }) => workspace::ui::open_with_setup(
            &cli.config,
            by.clone(),
            setup_draft.as_deref(),
            |edge, policy| {
                package_factory(&cli.config, edge, policy, credentials.clone()).map(|factory| {
                    workspace::ui::Services {
                        credentials: credentials.clone(),
                        browse: factory.clone(),
                        setup: factory,
                    }
                })
            },
        ),
        Some(Command::Export { file }) => workspace::ui::export_book(&cli.config, file),
        Some(Command::ExportParquet {
            log,
            from,
            batch_rows,
            file,
        }) => parquet_export::export(&cli.config,log, kyubi_core::SeqId::new(from.get())?, *batch_rows, file),
        Some(Command::Import(args)) => workspace::ui::import_book(&cli.config, args),
        Some(Command::Check { file }) => {
            let file = match file {
                Some(file) => file.clone(),
                None => mapping_bundle::current(&state::store(&cli.config))?.mapping,
            };
            mapping_import::check(
                &cli.config,
                &cli::MappingCheckArgs {
                    file,
                    into: None,
                    demo_plant: false,
                },
            )
        }
        Some(Command::Workspace(
            cli::WorkspaceCommand::Use { .. }
            | cli::WorkspaceCommand::Current
            | cli::WorkspaceCommand::Forget,
        )) => anyhow::bail!("workspace context command was not handled"),
        Some(Command::Workspace(cli::WorkspaceCommand::ExportBook { out })) => {
            workspace::ui::export_book(&cli.config, out)
        }
        Some(Command::Workspace(cli::WorkspaceCommand::ImportBook(args))) => {
            workspace::ui::import_book(&cli.config, args)
        }
        Some(Command::Workspace(cli::WorkspaceCommand::Open { by })) => {
            workspace::ui::open(&cli.config, by.clone(), |edge, policy| {
                package_factory(&cli.config, edge, policy, credentials.clone()).map(|factory| {
                    workspace::ui::Services {
                        credentials: credentials.clone(),
                        browse: factory.clone(),
                        setup: factory,
                    }
                })
            })
        }
        Some(Command::Workspace(cli::WorkspaceCommand::Export { out })) => {
            workspace::export(&cli.config, out)
        }
        Some(Command::Workspace(cli::WorkspaceCommand::Apply(args))) => {
            workspace::apply(&cli.config, args)
        }
        Some(Command::Workspace(cli::WorkspaceCommand::Settings(command))) => {
            workspace::component_settings_command(&cli.config, command)
        }
        Some(Command::Browse(args)) => browse::run(&cli.config, args, |edge, policy| {
            package_factory(&cli.config, edge, policy, credentials.clone()).map(|factory| {
                factory as std::sync::Arc<dyn kyubi_core::adapter_capabilities::BrowseFactory>
            })
        }),
        Some(Command::Run(args)) => run::run(
            &cli.config,
            args,
            credentials.clone(),
            |config, edge, policy| {
                package_factory(config, edge, policy, credentials.clone()).map(|factory| {
                    run::ReadServices {
                        source: factory.clone(),
                        browse: factory.clone(),
                        history: factory,
                    }
                })
            },
        ),
        Some(Command::Read(args)) => log_view::read(&cli.config, args),
        Some(Command::Verify(args)) => log_view::verify(&cli.config, args),
        Some(Command::Cert(CertCommand::Create(args))) => {
            cert::create(&cli.config, args, |edge, policy| {
                package_factory(&cli.config, edge, policy, credentials.clone()).map(|factory| {
                    factory as std::sync::Arc<dyn kyubi_core::adapter_capabilities::SetupFactory>
                })
            })
        }
        Some(Command::Mapping(MappingCommand::Export(args))) => {
            mapping_export::run(&cli.config, args, |edge, policy| {
                package_factory(&cli.config, edge, policy, credentials.clone()).map(|factory| {
                    factory as std::sync::Arc<dyn kyubi_core::adapter_capabilities::BrowseFactory>
                })
            })
        }
        Some(Command::Mapping(MappingCommand::Check(args))) => {
            mapping_import::check(&cli.config, args)
        }
        Some(Command::Mapping(MappingCommand::Import(args))) => {
            mapping_import::run(&cli.config, args)
        }
        Some(Command::Mapping(MappingCommand::Review(args))) => {
            mapping_review::run(&cli.config, args)
        }
        Some(Command::Ontology(OntologyCommand::Proposals(args))) => {
            ontology_proposals::run(&cli.config, args)
        }
        Some(Command::Ontology(OntologyCommand::RuleProposals(args))) => {
            ontology_proposals::run_rule_proposals(&cli.config, args)
        }
        Some(Command::Ontology(OntologyCommand::Show(args))) => {
            ontology_show::run(&cli.config, args)
        }
        Some(Command::Model(ModelCommand::Show(args))) => model_show::run(&cli.config, args),
        Some(Command::Demo(DemoCommand::Reset)) => {
            demo_reset::run(&cli.config, cli.state.as_deref())
        }
        Some(Command::State(StateCommand::Migrate)) => state::migrate_command(&cli.config),
        // Starting the pipeline by accident is not harmless: say what there is to do.
        None => {
            eprintln!("{}", Cli::command().render_help());
            std::process::exit(2);
        }
    }
}

#[cfg(test)]
#[path = "../../../testdata/credential_provider.rs"]
mod credential_tests;

#[cfg(test)]
#[path = "../tests/support/context_fixture.rs"]
mod context_fixture;

#[cfg(test)]
#[path = "../../kyubi-context/tests/support/schema.rs"]
mod schema_fixture;
