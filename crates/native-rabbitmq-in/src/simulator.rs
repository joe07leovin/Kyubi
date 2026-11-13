//! Loopback RabbitMQ queue broker for tests and the smoke run. The shared
//! simulator core speaks the connection frames; this file adds queues that a
//! counter fills, passive queue.declare, basic.qos prefetch, basic.consume with
//! explicit acknowledgements, redelivery (flagged) of whatever a closed
//! connection left unacknowledged, header tables passed through exactly as
//! published (a shovel's extra headers included), broker-side basic.cancel
//! when a queue is deleted, and a check that a client only acknowledges tags it
//! was given.
use crate::amqp::{self, Close, Method, Properties, Wire};
use async_trait::async_trait;
use kyubi_amqp_common::simulator::{Broker, Server, require_loopback, serve};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::net::TcpListener;

/// One queued message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// Body bytes.
    pub body: Vec<u8>,
    /// message-id property.
    pub id: Option<String>,
    /// timestamp property, seconds.
    pub timestamp: Option<u64>,
    /// Exact header field table (without its length prefix), as a shovel or any
    /// other publisher left it; sent as is.
    pub headers: Option<Vec<u8>>,
    /// Delivered before and not acknowledged.
    pub redelivered: bool,
}

/// What the simulated broker observed, for tests.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stats {
    /// Deliveries sent to clients, redeliveries included.
    pub delivered: u64,
    /// Deliveries acknowledged by clients.
    pub acked: u64,
    /// Deliveries sent and not yet acknowledged, over all open connections.
    pub unacked: usize,
    /// Messages requeued because their connection ended unacknowledged.
    pub requeued: u64,
    /// Acknowledgements of tags never given on that channel; must stay empty.
    pub violations: Vec<String>,
}

#[derive(Default)]
struct State {
    queues: BTreeMap<String, VecDeque<Message>>,
    counters: BTreeMap<String, u64>,
    /// Unacknowledged deliveries per connection, by delivery tag.
    outstanding: BTreeMap<u64, BTreeMap<u64, (String, Message)>>,
    stats: Stats,
    connections: u64,
    /// Bumped to cut every open connection.
    cut: u64,
}

/// Shared simulated broker; clones share the same queues.
#[derive(Clone)]
pub struct Simulator {
    state: Arc<Mutex<State>>,
    retained: usize,
}

fn now_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl Simulator {
    /// Existing queues, each keeping at most `retained` ready messages.
    pub fn new(queues: &[String], retained: usize) -> Self {
        let state = State {
            queues: queues
                .iter()
                .map(|q| (q.clone(), VecDeque::new()))
                .collect(),
            ..State::default()
        };
        Self {
            state: Arc::new(Mutex::new(state)),
            retained: retained.max(1),
        }
    }
    fn lock(&self) -> MutexGuard<'_, State> {
        // A panicked test thread must not hide the broker state from the others.
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    /// Enqueue one message; false when the queue does not exist.
    pub fn publish(&self, queue: &str, message: Message) -> bool {
        let retained = self.retained;
        let mut state = self.lock();
        let Some(ready) = state.queues.get_mut(queue) else {
            return false;
        };
        if ready.len() >= retained {
            ready.pop_front();
        }
        ready.push_back(message);
        true
    }
    /// Append the next counter value (as text, with message-id and timestamp) to every queue.
    pub fn count(&self) {
        let names: Vec<String> = self.lock().queues.keys().cloned().collect();
        for queue in names {
            let value = {
                let mut state = self.lock();
                let counter = state.counters.entry(queue.clone()).or_insert(0);
                *counter += 1;
                *counter
            };
            self.publish(
                &queue,
                Message {
                    body: value.to_string().into_bytes(),
                    id: Some(format!("{queue}:{value}")),
                    timestamp: Some(now_seconds()),
                    headers: None,
                    redelivered: false,
                },
            );
        }
    }
    /// Keep every queue filled, one counter value per `period`.
    pub fn spawn_counter(&self, period: Duration) -> tokio::task::JoinHandle<()> {
        let simulator = self.clone();
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(period);
            loop {
                ticker.tick().await;
                simulator.count();
            }
        })
    }
    /// Delete a queue; its consumers get basic.cancel.
    pub fn delete_queue(&self, queue: &str) {
        self.lock().queues.remove(queue);
    }
    /// Cut every open connection, as a network failure would.
    pub fn disconnect_all(&self) {
        self.lock().cut += 1;
    }
    /// Observations so far.
    pub fn stats(&self) -> Stats {
        let state = self.lock();
        let mut stats = state.stats.clone();
        stats.unacked = state.outstanding.values().map(BTreeMap::len).sum();
        stats
    }
    /// Serve clients on a loopback `listener`, announcing `version`.
    pub async fn serve(
        self,
        listener: TcpListener,
        version: String,
        frame: usize,
        tick: Duration,
    ) -> Result<(), String> {
        require_loopback(&listener)?;
        let server = Arc::new(Server { version, frame });
        loop {
            let (socket, _) = listener.accept().await.map_err(|e| e.to_string())?;
            let (id, cut) = {
                let mut state = self.lock();
                state.connections += 1;
                let id = state.connections;
                state.outstanding.insert(id, BTreeMap::new());
                (id, state.cut)
            };
            let mut consumer = Consumer {
                simulator: self.clone(),
                id,
                cut,
                tick,
                frame: server.frame,
                prefetch: 0,
                consumers: Vec::new(),
                next_tag: 1,
                turn: 0,
            };
            let server = server.clone();
            tokio::spawn(async move {
                let mut wire = Wire::new(socket, server.frame);
                // A failed or closed client connection ends only its own task.
                let _ = serve(&mut wire, &server, &mut consumer).await;
                consumer.release();
            });
        }
    }
}

/// One client connection: its consumers and delivery tags (channel 1 only).
struct Consumer {
    simulator: Simulator,
    id: u64,
    cut: u64,
    tick: Duration,
    frame: usize,
    prefetch: u16,
    /// (channel, consumer tag, queue)
    consumers: Vec<(u16, String, String)>,
    next_tag: u64,
    turn: usize,
}

/// Most deliveries one tick sends, so an unlimited prefetch stays bounded.
const PER_TICK: usize = 1024;

fn not_found(queue: &str, class: u16, method: u16) -> Method {
    Method::ChannelClose(Close {
        code: 404,
        text: format!("NOT_FOUND - no queue '{queue}' in vhost '/'"),
        class,
        method,
    })
}

impl Consumer {
    /// Requeue, at the front and flagged redelivered, what this connection left unacknowledged.
    fn release(&self) {
        let mut state = self.simulator.lock();
        let left = state.outstanding.remove(&self.id).unwrap_or_default();
        for (_, (queue, mut message)) in left.into_iter().rev() {
            if let Some(ready) = state.queues.get_mut(&queue) {
                message.redelivered = true;
                ready.push_front(message);
                state.stats.requeued += 1;
            }
        }
    }
    fn ack(&self, delivery_tag: u64, multiple: bool) -> Option<Method> {
        let mut state = self.simulator.lock();
        let State {
            outstanding, stats, ..
        } = &mut *state;
        let mine = outstanding.entry(self.id).or_default();
        let tags: Vec<u64> = if multiple {
            mine.range(..=delivery_tag).map(|(tag, _)| *tag).collect()
        } else {
            vec![delivery_tag]
        };
        let known = (delivery_tag != 0 && mine.contains_key(&delivery_tag))
            || (multiple && delivery_tag == 0);
        if !known {
            stats
                .violations
                .push(format!("unknown delivery tag {delivery_tag}"));
            return Some(Method::ChannelClose(Close {
                code: 406,
                text: format!("PRECONDITION_FAILED - unknown delivery tag {delivery_tag}"),
                class: 60,
                method: 80,
            }));
        }
        let tags = if multiple && delivery_tag == 0 {
            mine.keys().copied().collect()
        } else {
            tags
        };
        for tag in tags {
            if mine.remove(&tag).is_some() {
                stats.acked += 1;
            }
        }
        None
    }
}

#[async_trait]
impl Broker for Consumer {
    async fn method(
        &mut self,
        _wire: &mut Wire,
        channel: u16,
        method: Method,
    ) -> Result<Option<Method>, String> {
        Ok(Some(match method {
            Method::QueueDeclare { queue, passive, .. } => {
                let mut state = self.simulator.lock();
                if !state.queues.contains_key(&queue) {
                    if passive {
                        return Ok(Some(not_found(&queue, 50, 10)));
                    }
                    state.queues.insert(queue.clone(), VecDeque::new());
                }
                let messages = state.queues.get(&queue).map_or(0, VecDeque::len);
                Method::QueueDeclareOk {
                    messages: u32::try_from(messages).unwrap_or(u32::MAX),
                    consumers: 0,
                    queue,
                }
            }
            Method::BasicQos { prefetch_count } => {
                self.prefetch = prefetch_count;
                Method::BasicQosOk
            }
            Method::BasicConsume { queue, tag } => {
                if !self.simulator.lock().queues.contains_key(&queue) {
                    return Ok(Some(not_found(&queue, 60, 20)));
                }
                let tag = if tag.is_empty() {
                    format!("amq.ctag-{}-{}", self.id, self.consumers.len())
                } else {
                    tag
                };
                self.consumers.push((channel, tag.clone(), queue));
                Method::BasicConsumeOk { tag }
            }
            Method::BasicCancel { tag } => {
                self.consumers.retain(|(_, t, _)| *t != tag);
                Method::BasicCancelOk { tag }
            }
            Method::BasicAck {
                delivery_tag,
                multiple,
            } => return Ok(self.ack(delivery_tag, multiple)),
            other => return Err(format!("simulator does not support {other:?}")),
        }))
    }
    fn period(&self) -> Option<Duration> {
        Some(self.tick)
    }
    async fn tick(&mut self, wire: &mut Wire) -> Result<(), String> {
        let mut out = Vec::new();
        {
            let mut state = self.simulator.lock();
            if state.cut != self.cut {
                return Err("connection cut by the fixture".into());
            }
            // A deleted queue cancels its consumers, as RabbitMQ does.
            let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.consumers)
                .into_iter()
                .partition(|(_, _, queue)| !state.queues.contains_key(queue));
            self.consumers = kept;
            for (channel, tag, _) in gone {
                amqp::method_frame(&mut out, channel, &Method::BasicCancel { tag })?;
            }
            let State {
                queues,
                outstanding,
                stats,
                ..
            } = &mut *state;
            let mine = outstanding.entry(self.id).or_default();
            let mut idle = 0;
            let mut sent = 0;
            while !self.consumers.is_empty()
                && idle < self.consumers.len()
                && sent < PER_TICK
                && (self.prefetch == 0 || mine.len() < usize::from(self.prefetch))
            {
                self.turn = (self.turn + 1) % self.consumers.len();
                let (channel, tag, queue) = &self.consumers[self.turn];
                let Some(message) = queues.get_mut(queue).and_then(VecDeque::pop_front) else {
                    idle += 1;
                    continue;
                };
                idle = 0;
                let delivery_tag = self.next_tag;
                self.next_tag += 1;
                amqp::content_frames(
                    &mut out,
                    *channel,
                    &Method::BasicDeliver {
                        tag: tag.clone(),
                        delivery_tag,
                        redelivered: message.redelivered,
                        exchange: String::new(),
                        routing_key: queue.clone(),
                    },
                    &Properties {
                        content_type: Some("text/plain".into()),
                        headers: None,
                        raw_headers: message.headers.clone(),
                        delivery_mode: Some(2),
                        message_id: message.id.clone(),
                        timestamp: message.timestamp,
                    },
                    &message.body,
                    self.frame,
                )?;
                stats.delivered += 1;
                sent += 1;
                mine.insert(delivery_tag, (queue.clone(), message));
            }
        }
        if !out.is_empty() {
            wire.send(&out).await?;
        }
        Ok(())
    }
}
