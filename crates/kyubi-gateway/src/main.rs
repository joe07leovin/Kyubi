//! Opt-in local simulator command gateway. The read process remains read-only.
mod config;
mod observation;
mod runtime;
mod wire;
use clap::Parser;
use kyubi_core::{Alarm, AlarmSink, TimestampMs};
#[derive(Parser)]
struct Args {
    #[arg(long)]
    config: std::path::PathBuf,
    /// Print policy and targets without opening the write log or any device.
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
        eprintln!("audit alarm: {alarm:?}");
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
            use kyubi_core::configuration::ConfigurationRepository as _;
            kyubi_config::Database::read(&path)?.snapshot()?.policy
        }
        None => kyubi_config::bootstrap_policy()?,
    };
    let credentials = kyubi_security::credentials::Resolver::environment();
    let mut config = config::Config::load(&args.config, &policy)?;
    use kyubi_core::credentials::CredentialProvider as _;
    credentials.validate(&config.username)?;
    credentials.validate(&config.password)?;
    if let (Some(configuration), Some(store)) = (
        args.workspace_config.as_deref(),
        args.workspace_store.as_deref(),
    ) {
        config.select_workspace(configuration, store, &policy)?;
    }
    if args.describe {
        let mut description = serde_json::json!({"policyDigest": config.digest()?.to_string(),
            "targets": config.points.iter().map(|p| &p.alias).collect::<Vec<_>>()});
        if let Some(resolved) = &config.resolved_operating {
            description["operatingPolicy"] = serde_json::to_value(resolved)?;
        }
        println!("{description}");
        return Ok(());
    }
    runtime::run(config, policy, &credentials).await
}

#[cfg(test)]
#[path = "../../../testdata/credential_provider.rs"]
mod credential_tests;
