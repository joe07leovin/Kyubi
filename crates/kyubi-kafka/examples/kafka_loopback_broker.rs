//! Development-only loopback broker for the smoke cases: librdkafka's own mock cluster, so Kafka
//! delivery is tested without Docker. Never installed in a package.
//!
//! The evidence topic and the context topic are made here, as an operator makes them on a real
//! broker with automatic topic creation off.
use rdkafka::mocking::MockCluster;
use std::io::Write;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cluster = MockCluster::new(1)?;
    let context = kyubi_sink_process::context_publication::Layout::load("layout.toml")
        .map_err(|error| error.to_string())?
        .stream;
    for topic in ["evidence", context.as_str()] {
        cluster.create_topic(topic, 1, 1)?;
    }
    println!("READY {}", cluster.bootstrap_servers());
    std::io::stdout().flush()?;
    // The cluster lives until the owner stops this process.
    loop {
        std::thread::park();
    }
}
