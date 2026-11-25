//! `kyubi-broker --config broker.toml`: Kyubi's broker on the site's third machine, keeping the
//! writer lease. Credential references (`env:NAME`) are read from this process's environment.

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
    let broker = kyubi_broker::Broker::start(settings, &kyubi_broker::from_environment).await?;
    println!("READY kyubi-broker on {}", broker.address());
    tokio::signal::ctrl_c().await.map_err(|e| e.to_string())?;
    broker.stop().await;
    Ok(())
}
