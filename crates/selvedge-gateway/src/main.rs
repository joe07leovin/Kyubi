//! Opt-in local simulator command gateway. The read process remains read-only.
mod config;
mod observation;
mod runtime;
mod wire;
use clap::Parser;
use selvedge_core::{Alarm, AlarmSink, TimestampMs};
#[derive(Parser)]
struct Args {
    #[arg(long)]
    config: std::path::PathBuf,
    /// Print policy and targets without opening the write log or any device.
    #[arg(long)]
    describe: bool,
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
    let config = config::Config::load(&args.config)?;
    if args.describe {
        println!(
            "{}",
            serde_json::json!({"policyDigest": config.digest()?.to_string(), "targets": config.points.iter().map(|p| &p.alias).collect::<Vec<_>>() })
        );
        return Ok(());
    }
    runtime::run(config).await
}
