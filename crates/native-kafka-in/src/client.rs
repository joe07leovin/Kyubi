//! Plaintext Kafka connections: one to a bootstrap broker for metadata and one per
//! partition leader for offsets and fetches. Read-only: no produce, group or commit API.
use crate::wire::{self, ByTopic, FetchPartition, FetchRequest, Metadata, PartitionOffset};
use std::{collections::BTreeMap, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::timeout,
};

/// Why a broker exchange did not complete.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fault {
    /// No broker could be reached, or a connection broke or timed out.
    Unreachable,
    /// The broker sent a frame this package cannot accept.
    Malformed(&'static str),
    /// A selected topic does not exist on the cluster.
    MissingTopic(String),
    /// The broker refused a request with this Kafka error code.
    Broker(i16),
    /// The stored read position could not be read: never a silent restart elsewhere.
    Position,
}
impl From<wire::Malformed> for Fault {
    fn from(m: wire::Malformed) -> Self {
        Self::Malformed(m.0)
    }
}

/// Exchange budgets shared by every connection.
#[derive(Clone)]
pub struct Budgets {
    /// Client id sent in every request header.
    pub client: String,
    /// Largest accepted response frame.
    pub frame_bytes: usize,
    /// Connect and request deadline, excluding a fetch wait.
    pub timeout: Duration,
}

/// One broker connection with strictly sequential request/response correlation.
pub struct Connection {
    stream: TcpStream,
    correlation: i32,
}
impl Connection {
    async fn open(address: &str, budgets: &Budgets) -> Result<Self, Fault> {
        let stream = timeout(budgets.timeout, TcpStream::connect(address))
            .await
            .map_err(|_| Fault::Unreachable)?
            .map_err(|_| Fault::Unreachable)?;
        let _ = stream.set_nodelay(true);
        Ok(Self {
            stream,
            correlation: 0,
        })
    }
    async fn call(
        &mut self,
        budgets: &Budgets,
        api: i16,
        version: i16,
        body: &[u8],
        wait: Duration,
    ) -> Result<Vec<u8>, Fault> {
        self.correlation = self.correlation.wrapping_add(1);
        let frame = wire::request(api, version, self.correlation, &budgets.client, body);
        let size = i32::try_from(frame.len()).map_err(|_| Fault::Malformed("request size"))?;
        let exchange = async {
            self.stream.write_all(&size.to_be_bytes()).await?;
            self.stream.write_all(&frame).await?;
            let mut size = [0u8; 4];
            self.stream.read_exact(&mut size).await?;
            Ok::<_, std::io::Error>(i32::from_be_bytes(size))
        };
        let size = timeout(budgets.timeout + wait, exchange)
            .await
            .map_err(|_| Fault::Unreachable)?
            .map_err(|_| Fault::Unreachable)?;
        let size = usize::try_from(size).map_err(|_| Fault::Malformed("response size"))?;
        if !(4..=budgets.frame_bytes).contains(&size) {
            return Err(Fault::Malformed("response exceeds frame budget"));
        }
        let mut response = vec![0u8; size];
        timeout(budgets.timeout, self.stream.read_exact(&mut response))
            .await
            .map_err(|_| Fault::Unreachable)?
            .map_err(|_| Fault::Unreachable)?;
        if response[..4] != self.correlation.to_be_bytes() {
            return Err(Fault::Malformed("response correlation"));
        }
        response.drain(..4);
        Ok(response)
    }
}

/// Bootstrap list, known brokers and open leader connections.
pub struct Cluster {
    bootstrap: Vec<String>,
    budgets: Budgets,
    brokers: BTreeMap<i32, String>,
    meta: Option<Connection>,
    links: BTreeMap<i32, Connection>,
}
impl Cluster {
    /// Nothing is connected until the first request.
    pub fn new(bootstrap: Vec<String>, budgets: Budgets) -> Self {
        Self {
            bootstrap,
            budgets,
            brokers: BTreeMap::new(),
            meta: None,
            links: BTreeMap::new(),
        }
    }
    /// Drop every connection, for example after a loss.
    pub fn disconnect(&mut self) {
        self.meta = None;
        self.links.clear();
    }
    /// Metadata for the named topics (None: all topics). Never creates a topic.
    pub async fn metadata(&mut self, topics: Option<&[String]>) -> Result<Metadata, Fault> {
        let body = wire::metadata_request(topics);
        if let Some(meta) = self.meta.as_mut() {
            match meta
                .call(
                    &self.budgets,
                    wire::METADATA,
                    wire::METADATA_VERSION,
                    &body,
                    Duration::ZERO,
                )
                .await
            {
                Ok(bytes) => return self.remember(&bytes),
                Err(_) => self.meta = None,
            }
        }
        let known: Vec<String> = self.brokers.values().cloned().collect();
        let mut last = Fault::Unreachable;
        for address in self.bootstrap.clone().into_iter().chain(known) {
            let attempt = async {
                let mut connection = Connection::open(&address, &self.budgets).await?;
                let bytes = connection
                    .call(
                        &self.budgets,
                        wire::METADATA,
                        wire::METADATA_VERSION,
                        &body,
                        Duration::ZERO,
                    )
                    .await?;
                Ok::<_, Fault>((connection, bytes))
            }
            .await;
            match attempt {
                Ok((connection, bytes)) => {
                    self.meta = Some(connection);
                    return self.remember(&bytes);
                }
                Err(fault) => last = fault,
            }
        }
        Err(last)
    }
    fn remember(&mut self, bytes: &[u8]) -> Result<Metadata, Fault> {
        let metadata = wire::decode_metadata(bytes)?;
        for broker in &metadata.brokers {
            let address = format!("{}:{}", broker.host, broker.port);
            if self.brokers.get(&broker.node) != Some(&address) {
                self.links.remove(&broker.node);
                self.brokers.insert(broker.node, address);
            }
        }
        Ok(metadata)
    }
    async fn call(
        &mut self,
        node: i32,
        api: i16,
        version: i16,
        body: &[u8],
        wait: Duration,
    ) -> Result<Vec<u8>, Fault> {
        if !self.links.contains_key(&node) {
            let address = self.brokers.get(&node).ok_or(Fault::Unreachable)?;
            let connection = Connection::open(address, &self.budgets).await?;
            self.links.insert(node, connection);
        }
        let connection = self.links.get_mut(&node).ok_or(Fault::Unreachable)?;
        let result = connection
            .call(&self.budgets, api, version, body, wait)
            .await;
        if result.is_err() {
            self.links.remove(&node);
        }
        result
    }
    /// ListOffsets on one leader for (partition, timestamp) entries.
    pub async fn list_offsets(
        &mut self,
        node: i32,
        request: &ByTopic<(i32, i64)>,
    ) -> Result<ByTopic<PartitionOffset>, Fault> {
        let body = wire::list_offsets_request(request);
        let bytes = self
            .call(
                node,
                wire::LIST_OFFSETS,
                wire::LIST_OFFSETS_VERSION,
                &body,
                Duration::ZERO,
            )
            .await?;
        Ok(wire::decode_list_offsets(&bytes)?)
    }
    /// One long-poll fetch from one leader.
    pub async fn fetch(
        &mut self,
        node: i32,
        request: &FetchRequest,
    ) -> Result<ByTopic<FetchPartition>, Fault> {
        let body = wire::fetch_request(request);
        let wait = Duration::from_millis(u64::try_from(request.max_wait_ms).unwrap_or(0));
        let bytes = self
            .call(node, wire::FETCH, wire::FETCH_VERSION, &body, wait)
            .await?;
        Ok(wire::decode_fetch(&bytes)?)
    }
}
