//! Disposable smoke observer: emit original sealed bytes from the durable copy, not HTTP receipts.
use std::{io::Write, path::PathBuf, sync::Arc};
#[derive(Debug, thiserror::Error)]
enum Error {
    #[error("Expected central-settings box first-sequence")]
    Arguments,
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Settings(#[from] toml::de::Error),
    #[error(transparent)]
    Value(#[from] kyubi_core::ValueError),
    #[error(transparent)]
    Number(#[from] std::num::ParseIntError),
    #[error(transparent)]
    Config(#[from] kyubi_wal::ConfigError),
    #[error(transparent)]
    Open(#[from] kyubi_wal::OpenError),
    #[error(transparent)]
    Read(#[from] kyubi_core::ReadError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}
struct Alarms;
impl kyubi_core::AlarmSink for Alarms {
    fn raise(&self, alarm: kyubi_core::Alarm) {
        eprintln!("{alarm:?}");
    }
}
#[derive(serde::Deserialize)]
struct Settings {
    engine: kyubi_nexo::settings::Settings,
}
fn run() -> Result<(), Error> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.len() != 3 {
        return Err(Error::Arguments);
    }
    let settings: Settings = toml::from_str(&std::fs::read_to_string(&args[0])?)?;
    let log = kyubi_core::LogId::raw(kyubi_core::EdgeId::new(&args[1])?);
    let directory: PathBuf = settings
        .engine
        .directory
        .join("copies")
        .join(log.edge.as_str())
        .join("raw");
    if !directory.exists() {
        return Ok(());
    }
    let reader = kyubi_wal::WalReader::open_replica(
        kyubi_wal::WalConfig::builder(
            directory,
            log.clone(),
            kyubi_wal::LogMode::Import,
            Arc::new(Alarms),
        )
        .policy(settings.engine.storage)
        .plaintext("test fixture")
        .build()?,
    )?;
    let first: u64 = args[2].parse()?;
    let since = if first > 1 {
        Some(kyubi_core::SeqId::new(first - 1)?)
    } else {
        None
    };
    let mut output = std::io::stdout().lock();
    let mut failure = None;
    reader.visit_since_blocking(since, |row| {
        let result = (|| -> Result<(), Error> {
            serde_json::to_writer(&mut output, &serde_json::json!({"key":log.to_string(),"sequence":row.id().get(),"evidence":row.to_bytes()}))?;
            writeln!(output)?;
            Ok(())
        })();
        if let Err(error) = result { failure = Some(error); false } else { true }
    })?;
    if let Some(error) = failure {
        return Err(error);
    }
    Ok(())
}
fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            std::process::ExitCode::FAILURE
        }
    }
}
