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
    let mut file = std::io::BufWriter::new(
        std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&args[2])?,
    );
    println!("READY");
    std::io::stdout().flush()?;
    // The loopback broker keeps only about 5 MB per partition (librdkafka mock: max_size
    // 5 MiB, max_cnt 100,000) and trims the oldest. An observer that syncs every line falls
    // behind a fast catch-up and loses trimmed offsets, which the count then reports as
    // silent loss. So write through a buffer, flushed whenever no message is waiting.
    let idle = std::time::Duration::from_millis(50);
    loop {
        let message = match tokio::time::timeout(idle, consumer.recv()).await {
            Ok(Ok(message)) => message,
            // A paused or restarting broker is the outage under test: librdkafka reports it
            // as a consumption event and reconnects by itself. Keep observing.
            Ok(Err(rdkafka::error::KafkaError::MessageConsumption(code))) => {
                eprintln!("observer: broker event {code:?}; still observing");
                file.flush()?;
                continue;
            }
            Ok(Err(error)) => return Err(error.into()),
            Err(_) => {
                file.flush()?;
                continue;
            }
        };
        let bytes = message.payload().ok_or("message has no evidence")?;
        let envelope = kyubi_core::Envelope::decode(bytes)?;
        writeln!(
            file,
            "{}",
            serde_json::json!({"sequence": envelope.id().get(), "evidence": envelope.hash().to_string(), "offset": message.offset()})
        )?;
    }
}
