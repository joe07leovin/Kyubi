//! Test support: librdkafka's own mock cluster as a loopback broker, and an independent reader
//! of what landed on a topic. Never in an installed package (feature `test-support`).
#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]
use rdkafka::{
    ClientConfig, Message, Offset, TopicPartitionList,
    consumer::{BaseConsumer, Consumer},
    error::KafkaError,
    message::Headers,
};
use std::{collections::BTreeMap, sync::mpsc, time::Duration};

enum Control {
    Available(bool, mpsc::Sender<()>),
    Stop,
}

/// A one-broker loopback cluster with the topics an operator made, on a thread of its own so
/// it can be taken down and brought back while a producer works.
pub struct Loopback {
    control: mpsc::Sender<Control>,
    thread: Option<std::thread::JoinHandle<()>>,
    brokers: String,
}

impl Loopback {
    /// A cluster holding `topics`, one partition each.
    #[must_use]
    pub fn new(topics: &[&str]) -> Self {
        let topics: Vec<String> = topics.iter().map(|t| (*t).to_owned()).collect();
        let (control, commands) = mpsc::channel();
        let (ready, endpoint) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            let cluster = rdkafka::mocking::MockCluster::new(1).unwrap();
            for topic in &topics {
                cluster.create_topic(topic, 1, 1).unwrap();
            }
            ready.send(cluster.bootstrap_servers()).unwrap();
            while let Ok(command) = commands.recv() {
                match command {
                    Control::Available(up, done) => {
                        if up {
                            cluster.broker_up(1).unwrap();
                        } else {
                            cluster.broker_down(1).unwrap();
                        }
                        done.send(()).unwrap();
                    }
                    Control::Stop => break,
                }
            }
        });
        Self {
            control,
            thread: Some(thread),
            brokers: endpoint.recv().unwrap(),
        }
    }

    /// Its bootstrap servers (the `brokers` setting).
    #[must_use]
    pub fn brokers(&self) -> &str {
        &self.brokers
    }

    /// Take the broker down or bring it back.
    pub fn available(&self, up: bool) {
        let (done, finished) = mpsc::channel();
        self.control.send(Control::Available(up, done)).unwrap();
        finished.recv().unwrap();
    }

    /// Every message on `topic`, from its first offset to its end, read by an independent
    /// consumer; panics when the end is not reached within `within`.
    #[must_use]
    pub fn read(&self, topic: &str, within: Duration) -> Vec<Landed> {
        read(&self.brokers, topic, within)
    }
}

/// Every message on `topic` of the cluster at `brokers`, from its first offset to its end, read
/// by an independent consumer; panics when the end is not reached within `within`.
#[must_use]
pub fn read(brokers: &str, topic: &str, within: Duration) -> Vec<Landed> {
    let consumer: BaseConsumer = ClientConfig::new()
        .set("bootstrap.servers", brokers)
        .set("group.id", "loopback-readback")
        .set("enable.auto.commit", "false")
        .set("enable.partition.eof", "true")
        .create()
        .unwrap();
    let mut partitions = TopicPartitionList::new();
    partitions
        .add_partition_offset(topic, 0, Offset::Beginning)
        .unwrap();
    consumer.assign(&partitions).unwrap();
    let until = std::time::Instant::now() + within;
    let mut landed = Vec::new();
    loop {
        assert!(
            std::time::Instant::now() < until,
            "the readback of {topic} did not reach its end"
        );
        match consumer.poll(Duration::from_millis(50)) {
            Some(Err(KafkaError::PartitionEOF(_))) => return landed,
            Some(message) => {
                let message = message.unwrap();
                let headers = message
                    .headers()
                    .map(|headers| {
                        headers
                            .iter()
                            .map(|h| {
                                (
                                    h.key.to_owned(),
                                    String::from_utf8_lossy(h.value.unwrap_or_default())
                                        .into_owned(),
                                )
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                landed.push(Landed {
                    key: message.key().unwrap_or_default().to_vec(),
                    headers,
                    body: message.payload().unwrap_or_default().to_vec(),
                });
            }
            None => {}
        }
    }
}

impl Drop for Loopback {
    fn drop(&mut self) {
        let _ = self.control.send(Control::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// One message as it landed on the broker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Landed {
    pub key: Vec<u8>,
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
}
