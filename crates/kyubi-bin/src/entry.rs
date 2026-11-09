// Shared composition entry for the CLI and web companion. No policy is
// duplicated between launchers; all module paths stay in this directory.

mod adapter_settings;
mod browse;
mod business_preview;
mod cert;
mod channels;
mod cli;
mod demo_plant;
mod demo_reset;
mod equipment_templates;
mod inspect;
mod log_view;
mod mapping_bundle;
mod mapping_commit;
mod mapping_export;
mod mapping_history;
mod mapping_import;
mod mapping_review;
mod mapping_view;
mod model_show;
mod ontology;
mod ontology_proposals;
mod ontology_show;
mod operations;
mod ops_metrics;
mod parquet_export;
mod run;
mod run_alarms;
mod run_backfill;
mod run_business;
mod run_reload;
mod run_sources;
mod run_weft;
mod settings;
mod state;
mod style;
mod web;
mod weft_config;
mod workspace;
mod workspace_context;

use std::process::ExitCode;
use std::time::Duration;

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

/// An error for a person: the message and its causes on one line, without the operating system's
/// "(os error N)" tail.
fn plain_error(error: &anyhow::Error) -> String {
    let text = format!("{error:#}");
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
    if env!("CARGO_BIN_NAME") == "kyubi-web" && cli.command.is_none() {
        cli.command = Some(Command::Web {
            no_browser: false,
            policy: None,
            by: None,
        });
    }
    if workspace_context::handle(&cli)? {
        return Ok(());
    }
    if !explicit_config
        && cli.command.is_some()
        && !matches!(cli.command, Some(Command::ExportParquet { .. }))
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
        .with_max_level(tracing::Level::WARN)
        .with_ansi(style::enabled(style::Stream::Err))
        .init();
    if let Some(dir) = &cli.state {
        state::set_override(dir.clone());
    }
    // Only commands that open OPC UA sessions leave those folders, and only they clean up: a
    // read-only command removes nothing.
    if matches!(
        cli.command,
        Some(
            Command::Open { .. }
                | Command::Browse(_)
                | Command::Run(_)
                | Command::Mapping(MappingCommand::Export(_))
                | Command::Workspace(cli::WorkspaceCommand::Open { .. })
        )
    ) {
        let policy = settings::load(&cli.config)?.policy.presentation;
        remove_stale_insecure_folders(Duration::from_millis(policy.stale_temp_ms.get()));
    }
    match &cli.command {
        Some(Command::Web {
            policy,
            by,
            no_browser,
        }) => web::open(&cli.config, policy.as_deref(), by.clone(), !no_browser),
        Some(Command::Settings(args)) => settings::command(&cli.config, args),
        Some(Command::AdapterSettings(args)) => adapter_settings::command(&cli.config, args),
        Some(Command::Status { json }) => operations::status(&cli.config, *json),
        Some(Command::Open { by, setup_draft }) => {
            workspace::ui::open_with_setup(&cli.config, by.clone(), setup_draft.as_deref())
        }
        Some(Command::Export { file }) => workspace::ui::export_book(&cli.config, file),
        Some(Command::ExportParquet {
            log,
            from,
            batch_rows,
            file,
        }) => parquet_export::export(log, kyubi_core::SeqId::new(from.get())?, *batch_rows, file),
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
            workspace::ui::open(&cli.config, by.clone())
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
        Some(Command::Workspace(cli::WorkspaceCommand::AddConnection {
            proposal,
            confirm_base,
        })) => workspace::ui::add_first_connection(&cli.config, proposal, confirm_base.as_deref()),
        Some(Command::Browse(args)) => browse::run(&cli.config, args),
        Some(Command::Run(args)) => run::run(&cli.config, args),
        Some(Command::Read(args)) => log_view::read(&cli.config, args),
        Some(Command::Verify(args)) => log_view::verify(&cli.config, args),
        Some(Command::Cert(CertCommand::Create(args))) => cert::create(&cli.config, args),
        Some(Command::Mapping(MappingCommand::Export(args))) => {
            mapping_export::run(&cli.config, args)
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

fn remove_stale_insecure_folders(max_age: Duration) {
    let done = kyubi_connectors::opcua::remove_stale_insecure_folders(max_age);
    for path in &done.removed {
        tracing::info!(
            "removed a stale OPC UA certificate folder: {}",
            path.display()
        );
    }
    for (path, error) in &done.failed {
        tracing::warn!(
            "cannot remove a stale OPC UA certificate folder {}: {error}",
            path.display()
        );
    }
}
