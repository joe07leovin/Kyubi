//! `kyubi-broker --config broker.toml`: Kyubi's broker on the site's third machine, keeping the
//! writer lease. Credential references (`env:NAME`) are resolved from this process's
//! environment; nothing secret is in the settings file.
use std::num::NonZeroUsize;

use kyubi_credentials::CredentialProvider as _;

#[tokio::main]
async fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let config = match (args.next().as_deref(), args.next()) {
        (Some("--config"), Some(path)) => path,
        _ => return Err("usage: kyubi-broker --config broker.toml".into()),
    };
    let text = std::fs::read_to_string(&config).map_err(|e| format!("{config}: {e}"))?;
    let settings: kyubi_broker::Settings =
        toml::from_str(&text).map_err(|e| format!("{config}: {e}"))?;
    let credentials = kyubi_security::credentials::Resolver::environment();
    let limit = NonZeroUsize::new(64 * 1024).unwrap_or(NonZeroUsize::MIN);
    let resolve = |reference: &str| -> Result<String, String> {
        credentials.validate(reference).map_err(|e| e.to_string())?;
        credentials
            .resolve(reference, limit)
            .map(|v| v.expose().to_owned())
            .map_err(|e| e.to_string())
    };
    let broker = kyubi_broker::Broker::start(settings, &resolve).await?;
    println!("READY kyubi-broker on {}", broker.address());
    tokio::signal::ctrl_c().await.map_err(|e| e.to_string())?;
    broker.stop().await;
    Ok(())
}
