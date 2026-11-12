//! Development-only simulator. Not part of an installed package.
#[path = "../tests/support/mod.rs"]
mod support;
#[tokio::main]
async fn main() -> std::io::Result<()> {
    let server = support::start(support::Mode::UntimedLive).await;
    println!("READY {}", server.address);
    use std::io::Write as _;
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(())
}
