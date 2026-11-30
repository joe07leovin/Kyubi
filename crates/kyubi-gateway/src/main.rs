//! Opt-in local simulator command gateway. The read process remains read-only.
mod config;
mod observation;
mod ownership;
mod peer;
mod runtime;
mod trust;
mod wire;
use clap::Parser;
use kyubi_core::{Alarm, AlarmSink, TimestampMs};
#[derive(Parser)]
struct Args {
    #[arg(long)]
    config: std::path::PathBuf,
    /// Print policy and targets without opening the write log, the intake or any device
    /// (each driver package takes its settings, which opens no device session).
    #[arg(long)]
    describe: bool,
    /// Existing workspace settings.db, edited by Kyubi F1 or reviewed settings files.
    #[arg(long)]
    settings_database: Option<std::path::PathBuf>,
    /// Base collector configuration bound by the reviewed collection revision.
    #[arg(long, requires = "workspace_store")]
    workspace_config: Option<std::path::PathBuf>,
    /// Explicit existing mapping store; no location guessing or automatic recovery.
    #[arg(long, requires = "workspace_config")]
    workspace_store: Option<std::path::PathBuf>,
}
struct Alarms;
impl AlarmSink for Alarms {
    fn raise(&self, alarm: Alarm) {
        kyubi_fs::say!("audit alarm: {alarm:?}");
    }
}
fn now() -> TimestampMs {
    TimestampMs::new(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
            .unwrap_or(i64::MIN),
    )
}
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let policy = match args.settings_database {
        Some(path) => {
            use kyubi_adapter_contract::configuration::ConfigurationRepository as _;
            kyubi_config::Database::read(&path)?.snapshot()?.policy
        }
        None => kyubi_config::bootstrap_policy()?,
    };
    let credentials = kyubi_security::credentials::Resolver::environment();
    let mut config = config::Config::load(&args.config, &policy)?;
    use kyubi_credentials::CredentialProvider as _;
    credentials.validate(&config.username)?;
    credentials.validate(&config.password)?;
    // The owners of record kinds the core does not open, built once for every log reader.
    let owners: kyubi_core::KindOwners = std::sync::Arc::new(
        kyubi_business::owners()
            .into_iter()
            .chain(kyubi_command_contract::owners())
            .chain(kyubi_context_contract::owners())
            .chain(kyubi_adapter_contract::owners())
            .chain(kyubi_security::owners())
            .collect(),
    );
    let document = match (
        args.workspace_config.as_deref(),
        args.workspace_store.as_deref(),
    ) {
        (Some(configuration), Some(store)) => {
            config.workspace_document(configuration, store, &policy, &owners)?
        }
        _ => config.driver_document(&policy)?,
    };
    // Each target's driver package takes its settings now; a refusal stops here.
    let drivers = config
        .open_drivers(
            &document,
            &credentials,
            policy
                .runtime
                .runtime_input_max_bytes
                .min(std::num::NonZeroUsize::from(std::num::NonZeroU16::MAX)),
        )
        .await?;
    if args.describe {
        let mut description = serde_json::json!({"policyDigest": config.digest()?.to_string(),
            "targets": config.points.iter().map(|p| &p.alias).collect::<Vec<_>>()});
        // The signed approval policy file's digest (what a signature names); checked at the start.
        if let Ok(Ok(digest)) = config
            .approval(
                policy
                    .runtime
                    .runtime_input_max_bytes
                    .min(std::num::NonZeroUsize::from(std::num::NonZeroU16::MAX)),
            )
            .map(|signed| signed.policy.digest())
        {
            description["approvalPolicy"] = kyubi_fs::hex::encode(&digest).into();
        }
        if let Some(resolved) = &config.resolved_operating {
            description["operatingPolicy"] = serde_json::to_value(resolved)?;
        }
        println!("{description}");
        return Ok(());
    }
    config.make_driver_folders()?;
    runtime::run(config, drivers, policy, &credentials, &owners).await
}

#[cfg(test)]
#[path = "../../../testdata/credential_provider.rs"]
mod credential_tests;
