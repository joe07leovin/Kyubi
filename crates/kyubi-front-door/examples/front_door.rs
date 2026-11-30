//! Disposable fake-engine entrance. It never attaches to the collector or gateway.
//!
//! Beside the door it listens on a second loopback port (printed as `CONTROL <address>`) for one
//! word per connection: `reset` puts the fake engine back as it started, so each browser spec
//! starts from a known engine whatever ran before it. The door itself has no such call.
use kyubi_front_door::{
    Server,
    fake::{FakeEngine, FakeSettings},
    settings::Settings,
};
use std::io::Write;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

/// The longest control word read; anything longer is not a word this port knows.
const CONTROL_LINE: u64 = 64;

async fn control(engine: std::sync::Arc<FakeEngine>, listener: tokio::net::TcpListener) {
    while let Ok((stream, _)) = listener.accept().await {
        let engine = engine.clone();
        tokio::spawn(async move {
            let (read, mut write) = stream.into_split();
            let mut line = String::new();
            let read = BufReader::new(read.take(CONTROL_LINE))
                .read_line(&mut line)
                .await;
            let answer = match read {
                Ok(_) if line.trim() == "reset" => match engine.reset() {
                    Ok(()) => "ok\n",
                    Err(_) => "failed\n",
                },
                _ => "unknown\n",
            };
            let _ = write.write_all(answer.as_bytes()).await;
        });
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut settings = Settings::bundled()?;
    if let Some(address) = std::env::args().nth(1) {
        settings.bind = address.parse()?;
    }
    let engine = FakeEngine::new(FakeSettings::bundled()?)?;
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?;
    println!("CONTROL {}", listener.local_addr()?);
    tokio::spawn(control(engine.clone(), listener));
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
