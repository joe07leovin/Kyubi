//! Development-only independent broker consumer; never installed in a package.
use rdkafka::{
    ClientConfig, Message,
    consumer::{Consumer, StreamConsumer},
};
use std::io::Write;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let consumer: StreamConsumer = ClientConfig::new()
        .set("bootstrap.servers", &args[0])
        .set("group.id", &args[1])
        .set("auto.offset.reset", "earliest")
        .set("enable.auto.commit", "false")
        .create()?;
    consumer.subscribe(&["evidence"])?;
    let mut file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&args[2])?;
    println!("READY");
    std::io::stdout().flush()?;
    loop {
        let message = consumer.recv().await?;
        let bytes = message.payload().ok_or("message has no evidence")?;
        let envelope = kyubi_core::Envelope::decode(bytes)?;
        writeln!(
            file,
            "{}",
            serde_json::json!({"sequence": envelope.id().get(), "evidence": envelope.hash().to_string()})
        )?;
        file.flush()?;
    }
}
