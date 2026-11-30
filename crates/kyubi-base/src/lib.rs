//! The base program: collection, the log, settings, connections, adapters, browse, mapping (CSV),
//! the model and ontology, and certificates. Optional roles join through [`role`]; the program
//! crate hands them in with [`main`]. The base names no role.

mod adapters;
mod browse;
mod business_preview;
mod cert;
/// Command handlers apart from the engine library (refactor R1).
pub mod commands;
/// `kyubi run`: the roles' services composed around the engine.
pub mod launch;
pub mod output;
pub mod scan;
/// `kyubi status` (a command over the engine's state folder).
mod status;
// Clap turns doc comments into help text, so documenting every field would change the help.
#[allow(missing_docs)]
pub mod cli;
pub mod connections;
#[path = "../tests/fixtures/demo_plant.rs"]
mod demo_plant;
mod demo_reset;
mod equipment_templates;
mod inspect;
pub mod mapping_export;
pub mod mapping_import;
mod mapping_review;
pub mod mapping_view;
pub mod model_show;
mod ontology_proposals;
mod ontology_show;
pub mod role;
pub mod secrets;
mod style;
pub mod workspace_context;

use std::process::ExitCode;

use clap::{CommandFactory as _, FromArgMatches};
use cli::{
    CertCommand, Cli, Command, DemoCommand, MappingCommand, ModelCommand, OntologyCommand,
    StateCommand,
};
use std::io::Write as _;

/// Run the program with the roles this build carries; the exit status is the command's.
pub fn main(program: role::Program) -> ExitCode {
    match run(program) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            // Not `eprintln!`: on a full disk under the output it would panic at the very end.
            let _ = writeln!(
                std::io::stderr(),
                "{}: {}",
                NAME,
                style::bad(style::Stream::Err, plain_error(&error))
            );
            ExitCode::FAILURE
        }
    }
}

/// The program's name, as people type it.
const NAME: &str = "kyubi";

/// The package host for this configuration and edge, as the only browse/probe factory.
// Only composition constructs the concrete package host. Application workers
// receive the segregated factory port and own their mutable source sessions.
pub fn package_factory(
    config: &std::path::Path,
    edge: kyubi_core::EdgeId,
    policy: kyubi_adapter_contract::configuration::ConfigurationPolicy,
    credentials: std::sync::Arc<dyn kyubi_credentials::CredentialProvider>,
) -> anyhow::Result<std::sync::Arc<kyubi_source_process::Factory>> {
    use kyubi_adapter_contract::adapter_source::*;
    use kyubi_core::SourceError;
    use std::{ffi::OsString, sync::Arc};
    let state = std::path::absolute(kyubi_collector::state::dir(config))?;
    let admission = Arc::new(kyubi_process::Admission::new(
        policy.runtime.max_source_workers,
    )?);
    // What a package says when it stops is kept and shown, never discarded (source-host.toml).
    let site = state.join(kyubi_config::installed_sources::SOURCE_HOST_FILE);
    let site = match std::fs::read_to_string(&site) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(anyhow::anyhow!("{}: {error}", site.display())),
    };
    let hosting = kyubi_config::installed_sources::source_host(site.as_deref())
        .map_err(|error| anyhow::anyhow!("source-host.toml: {error}"))?;
    Ok(Arc::new(
        kyubi_source_process::Factory::new(move |instance, draft, purpose| {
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
                )?
                .keeping(hosting.kept_output_bytes);
                Ok(match credentials {
                    Some(values) => host.with_credentials(values),
                    None => host,
                })
            };
            // Do not propagate executable paths, endpoint strings or credential
            // provider diagnostics through a shared source-error message.
            prepare().map_err(|error| {
                if let Some(error) = error.downcast_ref::<kyubi_credentials::CredentialError>() {
                    return SourceError::Configuration(error.to_string().into());
                }
                if error.downcast_ref::<std::io::Error>().is_some() {
                    return SourceError::Configuration(
                        format!("{error:#}").replace(['\r', '\n'], " ").into(),
                    );
                }
                // The full cause (it may name paths) goes to the program's log only.
                tracing::warn!(
                    "source {}: the adapter could not be prepared: {}",
                    instance.id,
                    format!("{error:#}").replace(['\r', '\n'], " ")
                );
                SourceError::Configuration(
                    "The adapter could not be prepared; the reason is in Kyubi's log".into(),
                )
            })
        })
        .with_fault_controls(policy.fault_controls),
    ))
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

fn run(program: role::Program) -> anyhow::Result<()> {
    let owners = program.owners.clone();
    let clock = program.clock.clone();
    let logs = program.logs.clone();
    let registry = role::Registry::new(program)?;
    let role_ports = registry.ports();
    let ports = &*role_ports;
    let matches = registry.command(Cli::command()).get_matches();
    let target = registry.target(&matches);
    if let Some(role::Target::Missing(answer)) = &target {
        eprintln!("{NAME}: {answer}");
        std::process::exit(2);
    }
    let behaviour = target
        .as_ref()
        .map(role::Target::behaviour)
        .unwrap_or_default();
    let explicit_config =
        matches.value_source("config") == Some(clap::parser::ValueSource::CommandLine);
    let mut cli = match target {
        Some(_) => cli::Cli::globals(&matches),
        None => Cli::from_arg_matches(&matches)?,
    };
    if workspace_context::handle(&cli)? {
        return Ok(());
    }
    if !explicit_config && (cli.command.is_some() || target.is_some()) && behaviour.workspace {
        workspace_context::resolve(&mut cli)?;
    }
    if !explicit_config
        && cli.state.is_none()
        && matches!(cli.command, Some(Command::Open { .. }))
        && !cli.config.try_exists()?
        && !workspace_context::bootstrap(ports, &mut cli)?
    {
        return Ok(());
    }
    style::init(cli.color);
    // The output never fails and never panics, whatever the disk under it (hole 57); its
    // bounds are the shipped settings, as the program starts before any store is open.
    output::install(
        output::Output::new(
            output::Sink::stderr(),
            &kyubi_adapter_contract::configuration::LoggingPolicy::default(),
        ),
        behaviour.info_log,
        style::enabled(style::Stream::Err),
    );
    if let Some(dir) = &cli.state {
        kyubi_collector::state::set_override(dir.clone());
    }
    if behaviour.layout && !matches!(cli.command, Some(Command::State(StateCommand::Migrate))) {
        kyubi_collector::state::refuse_old_layout(&cli.config)?;
    }
    // Encryption at rest: the site's cipher for every log this process opens. `kyubi keys`
    // works on the keys themselves (a restore runs before the keys open).
    // Bundled adapters are package files and their registry, never a log: the installer's
    // Modify runs this as an administrator, who cannot (and need not) open the service's keys.
    if !matches!(
        cli.command,
        Some(Command::Keys(_) | Command::Adapters(cli::AdaptersCommand::Bundled { .. }))
    ) {
        kyubi_collector::at_rest::install(&cli.config, kyubi_collector::log_view::now().get())?;
    }
    let credentials: std::sync::Arc<dyn kyubi_credentials::CredentialProvider> =
        secrets::resolver(&cli.config);
    if let Some(role::Target::Role {
        commands, matches, ..
    }) = &target
    {
        let context = role::Context {
            config: cli.config.clone(),
            state: cli.state.clone(),
            credentials,
            owners,
            ports: role_ports.clone(),
            definitions: std::sync::Arc::new(
                kyubi_collector::definitions_log::Writing::definitions(&cli.config),
            ),
            learning: std::sync::Arc::new(kyubi_collector::learning_log::writing(&cli.config)),
        };
        return commands.run(&context, matches);
    }
    match &cli.command {
        Some(Command::Names(args)) => {
            commands::names::command(ports, &cli.config, args, &owners, |edge, policy| {
                package_factory(&cli.config, edge, policy, credentials.clone()).map(|factory| {
                    factory
                        as std::sync::Arc<
                            dyn kyubi_adapter_contract::adapter_capabilities::BrowseFactory,
                        >
                })
            })
        }
        Some(Command::Kokonoe(cli::KokonoeCommand::Bookmark { destination, from })) => {
            commands::kokonoe::bookmark(&cli.config, destination, from, &owners)
        }
        Some(Command::Kokonoe(cli::KokonoeCommand::Resend { destination })) => {
            commands::kokonoe::resend(&cli.config, destination, credentials.clone(), &owners)
        }
        Some(Command::Connections(args)) => connections::command(
            &cli.config,
            args,
            credentials.as_ref(),
            &owners,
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
        Some(Command::Settings(args)) => commands::settings::command(&cli.config, args),
        Some(Command::AdapterSettings(args)) => {
            commands::adapter_settings::command(&cli.config, args)
        }
        Some(Command::Status { json }) => status::status(&cli.config, *json, &registry, &clock),
        Some(Command::Open { by, setup_draft }) => commands::workspace_ui::open_with_setup(
            ports,
            &cli.config,
            by.clone(),
            setup_draft.as_deref(),
            &owners,
            |edge, policy| {
                package_factory(&cli.config, edge, policy, credentials.clone()).map(|factory| {
                    commands::workspace_ui::Services {
                        credentials: credentials.clone(),
                        browse: factory.clone(),
                        setup: factory,
                    }
                })
            },
        ),
        Some(Command::Export { file }) => {
            commands::workspace_ui::export_book(ports, &cli.config, file)
        }
        Some(Command::Import(args)) => {
            commands::workspace_ui::import_book(ports, &cli.config, args)
        }
        Some(Command::Check { file }) => {
            let file = match file {
                Some(file) => file.clone(),
                None => {
                    kyubi_collector::mapping_bundle::current(&kyubi_collector::state::store(
                        &cli.config,
                    ))?
                    .mapping
                }
            };
            commands::mapping_import::check(
                ports,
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
            commands::workspace_ui::export_book(ports, &cli.config, out)
        }
        Some(Command::Workspace(cli::WorkspaceCommand::ImportBook(args))) => {
            commands::workspace_ui::import_book(ports, &cli.config, args)
        }
        Some(Command::Workspace(cli::WorkspaceCommand::Open { by })) => {
            commands::workspace_ui::open(ports, &cli.config, by.clone(), &owners, |edge, policy| {
                package_factory(&cli.config, edge, policy, credentials.clone()).map(|factory| {
                    commands::workspace_ui::Services {
                        credentials: credentials.clone(),
                        browse: factory.clone(),
                        setup: factory,
                    }
                })
            })
        }
        Some(Command::Workspace(cli::WorkspaceCommand::Export { out })) => {
            commands::workspace::export(&cli.config, out)
        }
        Some(Command::Workspace(cli::WorkspaceCommand::Apply(args))) => {
            commands::workspace::apply(&cli.config, args)
        }
        Some(Command::Workspace(cli::WorkspaceCommand::Settings(command))) => {
            commands::workspace::component_settings_command(&cli.config, command)
        }
        Some(Command::Browse(args)) => browse::run(&cli.config, args, |edge, policy| {
            package_factory(&cli.config, edge, policy, credentials.clone()).map(|factory| {
                factory
                    as std::sync::Arc<
                        dyn kyubi_adapter_contract::adapter_capabilities::BrowseFactory,
                    >
            })
        }),
        Some(Command::Run(args)) => launch::run(
            &cli.config,
            args,
            &kyubi_collector::engine_ports::Ports {
                credentials: credentials.clone(),
                owners: owners.clone(),
                clock: clock.clone(),
                logs: logs.clone(),
            },
            &registry,
            |config, edge, policy| {
                package_factory(config, edge, policy, credentials.clone()).map(|factory| {
                    kyubi_collector::run::ReadServices {
                        source: factory.clone(),
                        browse: factory.clone(),
                        history: factory,
                    }
                })
            },
        ),
        Some(Command::Read(args)) => commands::log_view::read(&cli.config, args, &owners),
        Some(Command::Verify(args)) => commands::log_view::verify(&cli.config, args, &owners),
        Some(Command::Cert(CertCommand::Create(args))) => {
            cert::create(&cli.config, args, |edge, policy| {
                package_factory(&cli.config, edge, policy, credentials.clone()).map(|factory| {
                    factory
                        as std::sync::Arc<
                            dyn kyubi_adapter_contract::adapter_capabilities::SetupFactory,
                        >
                })
            })
        }
        Some(Command::Mapping(MappingCommand::Export(args))) => {
            commands::mapping_export::run(ports, &cli.config, args, |edge, policy| {
                package_factory(&cli.config, edge, policy, credentials.clone()).map(|factory| {
                    factory
                        as std::sync::Arc<
                            dyn kyubi_adapter_contract::adapter_capabilities::BrowseFactory,
                        >
                })
            })
        }
        Some(Command::Mapping(MappingCommand::Check(args))) => {
            commands::mapping_import::check(ports, &cli.config, args)
        }
        Some(Command::Mapping(MappingCommand::Import(args))) => {
            commands::mapping_import::run(ports, &cli.config, args)
        }
        Some(Command::Mapping(MappingCommand::Review(args))) => {
            commands::mapping_review::run(ports, &cli.config, args)
        }
        Some(Command::Ontology(OntologyCommand::Proposals(args))) => {
            commands::ontology_proposals::run(&cli.config, args)
        }
        Some(Command::Ontology(OntologyCommand::RuleProposals(args))) => {
            commands::ontology_proposals::run_rule_proposals(&cli.config, args)
        }
        Some(Command::Ontology(OntologyCommand::Show(args))) => {
            ontology_show::run(&cli.config, args)
        }
        Some(Command::Model(ModelCommand::Show(args))) => model_show::run(&cli.config, args),
        Some(Command::Demo(DemoCommand::Reset)) => {
            demo_reset::run(&cli.config, cli.state.as_deref())
        }
        Some(Command::State(StateCommand::Migrate)) => {
            kyubi_collector::state::migrate_command(&cli.config)
        }
        Some(Command::Keys(command)) => {
            commands::keys::command(&cli.config, command, &owners, &mut std::io::stdout())
        }
        // Starting the pipeline by accident is not harmless: say what there is to do.
        None => {
            eprintln!("{}", registry.command(Cli::command()).render_help());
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
