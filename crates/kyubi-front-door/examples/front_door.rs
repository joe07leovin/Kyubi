//! Disposable fake-engine entrance. It never attaches to the collector or gateway.
use kyubi_front_door::{
    Server,
    fake::{FakeEngine, FakeSettings},
    settings::Settings,
};
use std::io::Write;
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut settings = Settings::bundled()?;
    if let Some(address) = std::env::args().nth(1) {
        settings.bind = address.parse()?;
    }
    let engine = FakeEngine::new(FakeSettings::bundled()?)?;
    let server = Server::bind(
        settings,
        engine.ports(),
        std::sync::Arc::new(kyubi_security::credentials::Resolver::environment()),
    )
    .await?;
    println!(
        "READY {} (simulator only; no real engine)",
        server.local_addr()?
    );
    std::io::stdout().flush()?;
    server
        .serve(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
