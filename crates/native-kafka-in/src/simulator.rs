//! Loopback Kafka broker subset for tests and the smoke run: one node, one partition per
//! topic, Metadata v4, ListOffsets v1 and Fetch v4 with record batch v2, fetch long poll.
//! It speaks the same wire codec the client uses, so the client is exercised unchanged.
use crate::wire::{self, ByTopic, FetchPartition, Reader};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::watch,
    time::Instant,
};

#[derive(Default)]
struct Log {
    start: i64,
    end: i64,
    batches: VecDeque<(i64, i64, Vec<u8>)>,
}

/// Shared simulated broker state. Clones share the same topics.
#[derive(Clone)]
pub struct Simulator {
    logs: Arc<Mutex<BTreeMap<String, Log>>>,
    changed: Arc<watch::Sender<u64>>,
    cut: Arc<watch::Sender<u64>>,
    retained: usize,
}
fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0)
}
impl Simulator {
    /// Serve these topics, keeping at most `retained` batches each.
    pub fn new(topics: &[String], retained: usize) -> Self {
        Self {
            logs: Arc::new(Mutex::new(
                topics.iter().map(|t| (t.clone(), Log::default())).collect(),
            )),
            changed: Arc::new(watch::channel(0).0),
            cut: Arc::new(watch::channel(0).0),
            retained,
        }
    }
    fn with<T>(&self, topic: &str, f: impl FnOnce(&mut Log) -> T) -> Option<T> {
        let mut logs = self.logs.lock().ok()?;
        let out = logs.get_mut(topic).map(f);
        drop(logs);
        self.changed.send_modify(|v| *v = v.wrapping_add(1));
        out
    }
    /// Append one record with a CreateTime timestamp of now; returns its offset.
    pub fn append(&self, topic: &str, value: Option<&[u8]>) -> Option<i64> {
        self.append_batch(topic, 0, &[value])
    }
    /// Append one record with a key and headers; returns its offset.
    pub fn append_record(
        &self,
        topic: &str,
        key: Option<&[u8]>,
        value: Option<&[u8]>,
        headers: &[(&[u8], Option<&[u8]>)],
    ) -> Option<i64> {
        self.append_records(
            topic,
            0,
            &[wire::Produced {
                key,
                value,
                headers,
                ..wire::Produced::default()
            }],
        )
    }
    /// Append one batch with the given attributes (for example a compression flag, which
    /// this simulator does not apply); returns the first offset.
    pub fn append_batch(
        &self,
        topic: &str,
        attributes: i16,
        values: &[Option<&[u8]>],
    ) -> Option<i64> {
        let records: Vec<_> = values
            .iter()
            .map(|value| wire::Produced {
                value: *value,
                ..wire::Produced::default()
            })
            .collect();
        self.append_records(topic, attributes, &records)
    }
    fn append_records(
        &self,
        topic: &str,
        attributes: i16,
        records: &[wire::Produced<'_>],
    ) -> Option<i64> {
        let retained = self.retained;
        self.with(topic, |log| {
            let base = log.end;
            let records: Vec<_> = records
                .iter()
                .zip(0..)
                .map(|(record, delta)| wire::Produced {
                    offset_delta: delta,
                    ..*record
                })
                .collect();
            let bytes = wire::encode_records(base, attributes, now_ms(), &records);
            log.end += i64::try_from(records.len().max(1)).unwrap_or(1);
            log.batches.push_back((base, log.end, bytes));
            while log.batches.len() > retained {
                log.batches.pop_front();
                log.start = log.batches.front().map_or(log.end, |b| b.0);
            }
            base
        })
    }
    /// Advance the offset without a record, as compaction leaves a hole.
    pub fn skip(&self, topic: &str, offsets: i64) {
        self.with(topic, |log| log.end += offsets);
    }
    /// Delete every batch before `offset`, as retention does.
    pub fn delete_before(&self, topic: &str, offset: i64) {
        self.with(topic, |log| {
            while log.batches.front().is_some_and(|b| b.1 <= offset) {
                log.batches.pop_front();
            }
            log.start = offset.min(log.end);
        });
    }
    /// Close every open client connection (the listener keeps accepting).
    pub fn disconnect_all(&self) {
        self.cut.send_modify(|v| *v = v.wrapping_add(1));
    }
    /// Append a decimal counter record, keyed by its topic name, to every topic each period.
    pub fn spawn_counter(&self, period: Duration) -> tokio::task::JoinHandle<()> {
        let simulator = self.clone();
        tokio::spawn(async move {
            let mut value = 0u64;
            let mut tick = tokio::time::interval(period);
            loop {
                tick.tick().await;
                value = value.wrapping_add(1);
                let topics: Vec<String> = match simulator.logs.lock() {
                    Ok(logs) => logs.keys().cloned().collect(),
                    Err(_) => return,
                };
                for topic in topics {
                    simulator.append_record(
                        &topic,
                        Some(topic.as_bytes()),
                        Some(value.to_string().as_bytes()),
                        &[],
                    );
                }
            }
        })
    }
    /// Accept loopback connections until the task is aborted.
    pub async fn serve(&self, listener: TcpListener, frame_bytes: usize) -> Result<(), String> {
        let local = listener.local_addr().map_err(|e| e.to_string())?;
        if !local.ip().is_loopback() {
            return Err("Kafka simulator requires a loopback address".into());
        }
        loop {
            let (socket, _) = listener.accept().await.map_err(|e| e.to_string())?;
            let simulator = self.clone();
            tokio::spawn(async move {
                let _ = simulator.session(socket, local.port(), frame_bytes).await;
            });
        }
    }
    async fn session(&self, socket: TcpStream, port: u16, limit: usize) -> Option<()> {
        let mut cut = self.cut.subscribe();
        cut.borrow_and_update();
        tokio::select! {
            out = self.exchange(socket, port, limit) => out,
            _ = cut.changed() => None,
        }
    }
    async fn exchange(&self, mut socket: TcpStream, port: u16, limit: usize) -> Option<()> {
        loop {
            let mut size = [0u8; 4];
            socket.read_exact(&mut size).await.ok()?;
            let size = usize::try_from(i32::from_be_bytes(size)).ok()?;
            if size > limit {
                return None;
            }
            let mut frame = vec![0u8; size];
            socket.read_exact(&mut frame).await.ok()?;
            let (header, mut body) = wire::request_header(&frame).ok()?;
            let reply = match (header.api, header.version) {
                (wire::METADATA, wire::METADATA_VERSION) => self.metadata(&mut body, port)?,
                (wire::LIST_OFFSETS, wire::LIST_OFFSETS_VERSION) => self.offsets(&mut body)?,
                (wire::FETCH, wire::FETCH_VERSION) => self.fetch(&mut body).await?,
                _ => return None, // Like an old broker: unknown API/version closes.
            };
            let mut out = Vec::with_capacity(reply.len() + 8);
            out.extend_from_slice(&i32::try_from(reply.len() + 4).ok()?.to_be_bytes());
            out.extend_from_slice(&header.correlation.to_be_bytes());
            out.extend_from_slice(&reply);
            socket.write_all(&out).await.ok()?;
        }
    }
    fn metadata(&self, body: &mut Reader<'_>, port: u16) -> Option<Vec<u8>> {
        let requested = wire::decode_metadata_request(body).ok()?;
        let logs = self.logs.lock().ok()?;
        let names: Vec<String> = requested.unwrap_or_else(|| logs.keys().cloned().collect());
        let topics = names
            .into_iter()
            .map(|name| {
                let known = logs.contains_key(&name);
                wire::TopicMeta {
                    error: if known {
                        wire::NONE
                    } else {
                        wire::UNKNOWN_TOPIC_OR_PARTITION
                    },
                    name,
                    internal: false,
                    partitions: if known {
                        vec![wire::PartitionMeta {
                            error: wire::NONE,
                            partition: 0,
                            leader: 0,
                        }]
                    } else {
                        vec![]
                    },
                }
            })
            .collect();
        Some(wire::encode_metadata(&wire::Metadata {
            brokers: vec![wire::Broker {
                node: 0,
                host: "127.0.0.1".into(),
                port: i32::from(port),
            }],
            topics,
        }))
    }
    fn offsets(&self, body: &mut Reader<'_>) -> Option<Vec<u8>> {
        let request = wire::decode_list_offsets_request(body).ok()?;
        let logs = self.logs.lock().ok()?;
        let answer: ByTopic<wire::PartitionOffset> = request
            .into_iter()
            .map(|(topic, parts)| {
                let log = logs.get(&topic);
                let parts = parts
                    .into_iter()
                    .map(|(partition, at)| match log.filter(|_| partition == 0) {
                        Some(log) => wire::PartitionOffset {
                            partition,
                            error: wire::NONE,
                            offset: if at == wire::EARLIEST {
                                log.start
                            } else {
                                log.end
                            },
                        },
                        None => wire::PartitionOffset {
                            partition,
                            error: wire::UNKNOWN_TOPIC_OR_PARTITION,
                            offset: -1,
                        },
                    })
                    .collect();
                (topic, parts)
            })
            .collect();
        Some(wire::encode_list_offsets(&answer))
    }
    fn answer(&self, request: &wire::FetchRequest) -> Option<(bool, ByTopic<FetchPartition>)> {
        let logs = self.logs.lock().ok()?;
        let mut ready = false;
        let mut budget = usize::try_from(request.max_bytes).ok()?;
        let topics = request
            .topics
            .iter()
            .map(|(topic, parts)| {
                let parts = parts
                    .iter()
                    .map(|(partition, offset, max)| {
                        let mut out = FetchPartition {
                            partition: *partition,
                            error: wire::NONE,
                            high_watermark: -1,
                            records: vec![],
                        };
                        let Some(log) = logs.get(topic).filter(|_| *partition == 0) else {
                            out.error = wire::UNKNOWN_TOPIC_OR_PARTITION;
                            ready = true;
                            return out;
                        };
                        out.high_watermark = log.end;
                        if *offset < log.start || *offset > log.end {
                            out.error = wire::OFFSET_OUT_OF_RANGE;
                            ready = true;
                            return out;
                        }
                        let max = usize::try_from(*max).unwrap_or(0);
                        for (_, _, bytes) in log.batches.iter().filter(|b| b.1 > *offset) {
                            if !out.records.is_empty()
                                && (out.records.len() + bytes.len() > max || bytes.len() > budget)
                            {
                                break;
                            }
                            budget = budget.saturating_sub(bytes.len());
                            out.records.extend_from_slice(bytes);
                            ready = true;
                        }
                        out
                    })
                    .collect();
                (topic.clone(), parts)
            })
            .collect();
        Some((ready, topics))
    }
    async fn fetch(&self, body: &mut Reader<'_>) -> Option<Vec<u8>> {
        let request = wire::decode_fetch_request(body).ok()?;
        let deadline =
            Instant::now() + Duration::from_millis(u64::try_from(request.max_wait_ms.max(0)).ok()?);
        let mut changes = self.changed.subscribe();
        loop {
            changes.borrow_and_update();
            let (ready, topics) = self.answer(&request)?;
            if ready || Instant::now() >= deadline {
                return Some(wire::encode_fetch(&topics));
            }
            let _ = tokio::time::timeout_at(deadline, changes.changed()).await;
        }
    }
}

/// Serve `topics` on `listener` with the policy's counter period and retention.
pub async fn simulate(listener: TcpListener, topics: Vec<String>) -> Result<(), String> {
    let policy = crate::policy()?;
    let simulator = Simulator::new(&topics, policy.simulator_retained.get());
    let _counter = simulator.spawn_counter(Duration::from_millis(policy.simulator_period_ms.get()));
    simulator.serve(listener, policy.frame_bytes.get()).await
}
