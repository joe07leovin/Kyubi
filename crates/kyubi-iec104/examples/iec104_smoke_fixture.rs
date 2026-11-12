//! Development-only simulator. Not part of an installed package.
#[path = "../tests/support/mod.rs"]
mod support;
#[tokio::main]
async fn main() -> std::io::Result<()> {
    let address = std::env::args()
        .nth(1)
        .ok_or(std::io::ErrorKind::InvalidInput)?;
    let server = support::start_at(support::Mode::UntimedLive, &address).await;
    println!("READY {}", server.address);
    use std::io::Write as _;
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(())
}
