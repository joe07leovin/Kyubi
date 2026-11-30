//! One subscription per device, one monitored item per channel, report by
//! exception (ADR 0008, "Session, reconnect and subscriptions").
//!
//! The server reports a channel only when its status or value changes
//! (trigger `StatusValue`, no deadband), plus its current value when the
//! item is created. Each report goes from the library's callback through
//! the bounded delivery queue (`queue.rs`) to [`DeviceSubscription::next`],
//! which maps it to a reading. A full queue drops values and becomes an
//! `Overflow` gap; the server's own overflow bit does too.

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use kyubi_core::{ChannelId, DataGap, GapCause, RunId, SourceChannel, SourceEvent, TimestampMs};
use opcua::client::{MonitoredItem, OnSubscriptionNotification};
use opcua::sync::RwLock;
use opcua::types::{
    AttributeId, ContextOwned, DataChangeFilter, DataChangeTrigger, DataValue, DeadbandType,
    ExtensionObject, MonitoredItemCreateRequest, MonitoredItemCreateResult, MonitoringMode,
    MonitoringParameters, NodeId, ReadValueId, StatusChangeNotification, StatusCode,
    TimestampsToReturn,
};

use super::config::{
    DeliveryQueueSize, OpcUaChannel, OpcUaDevice, QueueSizeOrigin, queue_size_for_limit,
    values_per_publish,
};
use super::mapping::{Received, map_data_value};
use super::node::{NodeAddress, UnknownNamespace};
use super::queue::{self, ChannelIndex, Delivery, Inbox, Outbox, OverflowCounters};

use super::session::{ReadOnlySession, SessionError, SubscriptionId, SubscriptionSettings};
use crate::clock::Clock;

/// A channel the server would not monitor, and why. The other channels go
/// on (ADR 0008, "Addresses").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RejectedChannel {
    /// The configured node.
    pub node: NodeAddress,
    /// Why.
    pub reason: Rejection,
}

/// Why a channel is not monitored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rejection {
    /// The server does not list the channel's namespace.
    UnknownNamespace(UnknownNamespace),
    /// The server refused the monitored item, for example
    /// `BadNodeIdUnknown`.
    Refused(StatusCode),
}

impl fmt::Display for Rejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownNamespace(e) => write!(f, "{e}"),
            Self::Refused(status) => write!(f, "the server refused to monitor it: {status}"),
        }
    }
}

/// One device's subscription and the events it produces.
pub struct DeviceSubscription {
    id: SubscriptionId,
    revised: SubscriptionSettings,
    /// The device's channels, by [`ChannelIndex`].
    channels: Vec<Channel>,
    rejected: Vec<RejectedChannel>,
    outbox: Outbox,
    counters: Arc<OverflowCounters>,
    encoding: Arc<RwLock<ContextOwned>>,
    /// Events mapped from one delivery and not yet handed over.
    pending: VecDeque<SourceEvent>,
    type_mismatches: u64,
}

impl fmt::Debug for DeviceSubscription {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeviceSubscription")
            .field("id", &self.id)
            .field("channels", &self.channels.len())
            .field("rejected", &self.rejected)
            .finish_non_exhaustive()
    }
}

struct Channel {
    source: SourceChannel,
    id: ChannelId,
    /// Receive time of its last reading handed over, or when the
    /// subscription was created.
    last_seen: TimestampMs,
    /// A type mismatch was logged for it.
    mismatch_logged: bool,
    /// The server accepted its monitored item.
    monitored: bool,
}

impl DeviceSubscription {
    /// Creates the device's subscription on `session`, with the device's
    /// publishing interval, and a monitored item per channel.
    ///
    /// Channels are resolved against the server's `NamespaceArray`, read
    /// now. A channel that cannot be resolved or that the server refuses is
    /// listed in [`rejected`](Self::rejected); the others are monitored.
    /// Values are stamped with `clock` and `run` when the library hands them
    /// over. The session's events must be polled for values to arrive.
    ///
    /// `last_seen` gives the receive time of each channel's last reading
    /// before this subscription, for example through an earlier session;
    /// gaps of a channel start there. A channel without one starts now.
    pub async fn create(
        session: &ReadOnlySession,
        device: &OpcUaDevice,
        run: RunId,
        clock: Arc<dyn Clock>,
        last_seen: &HashMap<ChannelId, TimestampMs>,
    ) -> Result<Self, SessionError> {
        let namespaces = service_call(
            device.timeouts.connect,
            "NamespaceArray",
            session.namespaces(),
        )
        .await?;
        let started = clock.wall();
        let mut channels: Vec<Channel> = device
            .channels
            .iter()
            .map(|c| {
                let source = c.source_channel(&device.id);
                let id = source.id();
                Channel {
                    id,
                    source,
                    last_seen: last_seen.get(&id).copied().unwrap_or(started),
                    mismatch_logged: false,
                    monitored: false,
                }
            })
            .collect();
        let resume: Vec<TimestampMs> = channels.iter().map(|c| c.last_seen).collect();
        let (inbox, outbox) =
            queue::bounded(device.initial_delivery_queue_size(), started, &resume);
        outbox.set_byte_cap(device.delivery_queue_max_bytes);
        let counters = outbox.counters();

        let mut rejected = Vec::new();
        let mut items = Vec::new();
        for (index, channel) in device.channels.iter().enumerate() {
            match namespaces.node_id(&channel.node) {
                Ok(node) => items.push((index, node)),
                Err(e) => rejected.push(RejectedChannel {
                    node: channel.node.clone(),
                    reason: Rejection::UnknownNamespace(e),
                }),
            }
        }

        let requested = SubscriptionSettings {
            publishing_interval: device.publishing_interval,
            max_keep_alive_count: device.read_limits.subscription_keep_alive_count.get(),
            lifetime_count: device.subscription_lifetime_count,
        };
        let id = service_call(
            device.timeouts.connect,
            "CreateSubscription",
            session.create_subscription(requested, Notifications { inbox, clock, run }),
        )
        .await?;
        let revised = session.revised_subscription(id).unwrap_or(requested);
        if revised == requested {
            tracing::debug!(device = %device.id, ?revised, "subscription created");
        } else {
            tracing::info!(
                device = %device.id,
                ?requested,
                ?revised,
                "subscription created; the server revised its settings"
            );
        }
        if !items.is_empty() {
            let requests: Vec<MonitoredItemCreateRequest> = items
                .iter()
                .map(|(index, node)| monitored_item(*index, node.clone(), device))
                .collect();
            // In batches: servers limit the items per call (OPC UA
            // MaxMonitoredItemsPerCall), and one call for thousands of items
            // failed against `opc-plc` (ADR 0013, step 9).
            let mut results = Vec::with_capacity(requests.len());
            for batch in requests.chunks(device.read_limits.monitored_items_per_call.get()) {
                match service_call(
                    device.timeouts.connect,
                    "CreateMonitoredItems",
                    session.create_monitored_items(id, TimestampsToReturn::Source, batch.to_vec()),
                )
                .await
                {
                    Ok(created) => results.extend(created),
                    Err(e) => {
                        // Do not leave a subscription behind on the server.
                        let _ = session.delete_subscriptions(&[id]).await;
                        return Err(e);
                    }
                }
            }
            let publishing = revised.publishing_interval;
            let revised = items
                .iter()
                .zip(&results)
                .filter(|(_, result)| !result.status_code.is_bad())
                .map(|(_, result)| revised_item(result));
            size_queue(device, &outbox, values_per_publish(publishing, revised));
            for ((index, _), result) in items.iter().zip(results) {
                tracing::debug!(
                    node = %device.channels[*index].node,
                    status = %result.status_code,
                    revised_sampling_interval_ms = result.revised_sampling_interval,
                    revised_queue_size = result.revised_queue_size,
                    "monitored item created"
                );
                if result.status_code.is_bad() {
                    rejected.push(RejectedChannel {
                        node: device.channels[*index].node.clone(),
                        reason: Rejection::Refused(result.status_code),
                    });
                } else {
                    warn_short_queue(device, &device.channels[*index], &result);
                    if let Some(channel) = channels.get_mut(*index) {
                        channel.monitored = true;
                    }
                }
            }
        }
        for rejection in &rejected {
            tracing::warn!(
                device = %device.id,
                node = %rejection.node,
                "channel not monitored: {}",
                rejection.reason
            );
        }

        Ok(Self {
            id,
            revised,
            channels,
            rejected,
            outbox,
            counters,
            encoding: session.encoding_context(),
            pending: VecDeque::new(),
            type_mismatches: 0,
        })
    }

    /// The channels that are not monitored, and why.
    pub fn rejected(&self) -> &[RejectedChannel] {
        &self.rejected
    }
    /// Settings accepted by the server, for liveness and diagnostics.
    pub fn revised_settings(&self) -> SubscriptionSettings {
        self.revised
    }

    /// The channels the server monitors for this subscription.
    pub fn monitored(&self) -> impl Iterator<Item = ChannelId> + '_ {
        self.channels.iter().filter(|c| c.monitored).map(|c| c.id)
    }

    /// Values dropped because the delivery queue was full, and the gaps
    /// recorded for them.
    pub fn overflow(&self) -> &OverflowCounters {
        &self.counters
    }

    /// How many values the delivery queue holds: as configured, or sized
    /// from the server's revised rates.
    pub fn delivery_queue_capacity(&self) -> usize {
        self.outbox.capacity().get()
    }

    /// Values whose type did not fit the channel's encoding, stored as
    /// `Bytes` (ADR 0008, "Mapping").
    pub fn type_mismatches(&self) -> u64 {
        self.type_mismatches
    }

    /// The next event, waiting for one. `None` once the subscription is
    /// gone and everything received has been handed over.
    pub async fn next(&mut self) -> Option<SourceEvent> {
        loop {
            if let Some(event) = self.pending.pop_front() {
                return Some(event);
            }
            let delivery = self.outbox.next().await?;
            self.take(delivery);
        }
    }

    /// Every event already received, without waiting: for shutdown, and
    /// before a subscription is replaced.
    pub fn ready(&mut self) -> Vec<SourceEvent> {
        while let Some(Some(delivery)) = self.outbox.try_next() {
            self.take(delivery);
        }
        self.pending.drain(..).collect()
    }

    /// Turns one delivery into its events, in `pending`.
    fn take(&mut self, delivery: Delivery) {
        match delivery {
            Delivery::Value {
                channel,
                value,
                received,
            } => self.map(channel, &value, received),
            Delivery::Overflow {
                channel,
                last_seen,
                until,
                dropped,
            } => {
                let Some(c) = self.channels.get(channel.0) else {
                    return;
                };
                tracing::warn!(
                    channel = %c.source.address.as_str(),
                    dropped,
                    "values dropped because the delivery queue was full; recorded as an Overflow gap"
                );
                self.pending
                    .push_back(gap(c.id, GapCause::Overflow, last_seen, until));
            }
        }
    }

    /// Deletes the subscription on the server. Values already received are
    /// still handed over by [`next`](Self::next), which then ends.
    pub async fn delete(&self, session: &ReadOnlySession) -> Result<(), SessionError> {
        let statuses = session.delete_subscriptions(&[self.id]).await?;
        match statuses.first() {
            Some(status) if status.is_bad() => Err(SessionError::Unexpected {
                service: "DeleteSubscriptions",
                got: status.to_string(),
            }),
            _ => Ok(()),
        }
    }

    /// Maps one value to its events: an `Overflow` gap first if the server
    /// discarded values, then the reading, or an `EncodeFailure` gap if
    /// the value cannot be stored.
    fn map(&mut self, index: ChannelIndex, value: &DataValue, received: Received) {
        let Some(channel) = self.channels.get_mut(index.0) else {
            tracing::warn!(
                index = index.0,
                "a value for a channel this subscription does not have"
            );
            return;
        };
        let mapped = {
            let encoding = self.encoding.read();
            map_data_value(value, &channel.source, received, &encoding.context())
        };
        match mapped {
            Ok(mapped) => {
                if mapped.server_overflow {
                    tracing::warn!(
                        channel = %channel.source.address.as_str(),
                        "the server discarded values of this channel; recorded as an Overflow gap"
                    );
                    self.pending.push_back(gap(
                        channel.id,
                        GapCause::Overflow,
                        channel.last_seen,
                        received.t_wall,
                    ));
                }
                if let Some(found) = mapped.type_mismatch {
                    self.type_mismatches += 1;
                    if !channel.mismatch_logged {
                        channel.mismatch_logged = true;
                        tracing::warn!(
                            channel = %channel.source.address.as_str(),
                            expected = channel.source.encoding.name(),
                            found,
                            "a value does not fit the configured encoding; stored in its actual neutral encoding"
                        );
                    }
                }
                channel.last_seen = received.t_wall;
                self.pending.push_back(SourceEvent::Reading(mapped.reading));
            }
            Err(e) => {
                tracing::error!(
                    channel = %channel.source.address.as_str(),
                    error = %e,
                    "a value could not be stored; recorded as an EncodeFailure gap"
                );
                self.pending.push_back(gap(
                    channel.id,
                    GapCause::EncodeFailure,
                    channel.last_seen,
                    received.t_wall,
                ));
            }
        }
    }
}

/// The configured service budget applies once per exchange, not once to an
/// arbitrarily large selection. The host still owns the whole readiness deadline.
async fn service_call<T>(
    budget: Duration,
    step: &'static str,
    call: impl std::future::Future<Output = Result<T, SessionError>>,
) -> Result<T, SessionError> {
    tokio::time::timeout(budget, call)
        .await
        .map_err(|_| SessionError::TimedOut {
            step,
            after: budget,
        })?
}

fn gap(
    channel: ChannelId,
    cause: GapCause,
    last_seen: TimestampMs,
    detected_at: TimestampMs,
) -> SourceEvent {
    SourceEvent::Gap(DataGap {
        channel,
        cause,
        last_seen,
        detected_at,
        lost: None,
    })
}

/// The monitored item for the device's channel at `index`: its client
/// handle is `index + 1` (0 would let the library pick one).
fn monitored_item(index: usize, node: NodeId, device: &OpcUaDevice) -> MonitoredItemCreateRequest {
    let channel = &device.channels[index];
    MonitoredItemCreateRequest {
        item_to_monitor: ReadValueId {
            node_id: node,
            attribute_id: AttributeId::Value as u32,
            ..Default::default()
        },
        monitoring_mode: MonitoringMode::Reporting,
        requested_parameters: MonitoringParameters {
            client_handle: u32::try_from(index + 1).unwrap_or(u32::MAX),
            sampling_interval: millis(channel.sampling_interval),
            // Report when the status or the value changes, every change.
            filter: ExtensionObject::from_message(DataChangeFilter {
                trigger: DataChangeTrigger::StatusValue,
                deadband_type: DeadbandType::None as u32,
                deadband_value: 0.0,
            }),
            queue_size: channel.queue_size.get(),
            discard_oldest: true,
        },
    }
}

fn millis(d: Duration) -> f64 {
    d.as_secs_f64() * 1_000.0
}

/// Warns when the server keeps a smaller queue than asked, or, for a queue
/// sized to the dead-session bound, one too small for that bound at the
/// sampling interval it revised to: a server answering late, but within the
/// bound, then discards values (`Overflow` gaps).
fn warn_short_queue(
    device: &OpcUaDevice,
    channel: &OpcUaChannel,
    result: &MonitoredItemCreateResult,
) {
    let (sampling, kept) = revised_item(result);
    let asked = channel.queue_size.get();
    let needed = queue_size_for_limit(
        device.timeouts.dead_session,
        sampling,
        device.read_limits.channel_queue_cap,
    )
    .get();
    if kept < asked {
        tracing::warn!(
            device = %device.id,
            node = %channel.node,
            asked,
            kept,
            "the server keeps a smaller queue than asked; values may be discarded when it answers late"
        );
    } else if channel.queue_size_origin == QueueSizeOrigin::DeadSession && kept < needed {
        tracing::warn!(
            device = %device.id,
            node = %channel.node,
            kept,
            needed,
            revised_sampling = ?sampling,
            "at the sampling interval the server revised to, the queue holds less than timeouts.dead_session_ms"
        );
    }
}

/// A created item's revised sampling interval and queue size. A negative
/// or not finite interval counts as 0, the server's fastest.
fn revised_item(result: &MonitoredItemCreateResult) -> (Duration, u32) {
    let ms = result.revised_sampling_interval;
    let sampling = if ms.is_finite() && ms > 0.0 {
        Duration::from_secs_f64(ms / 1_000.0)
    } else {
        Duration::ZERO
    };
    (sampling, result.revised_queue_size)
}

/// Sizes the delivery queue once the server's revised rates are known: a
/// default queue gets the minimum for them; a configured one stays, with a
/// warning if it is below that minimum.
fn size_queue(device: &OpcUaDevice, outbox: &Outbox, per_publish: usize) {
    let minimum = device.delivery_queue_policy.minimum(per_publish);
    match device.delivery_queue_size {
        DeliveryQueueSize::FromServer => {
            tracing::debug!(
                device = %device.id,
                per_publish,
                size = minimum.get(),
                "delivery queue sized from the server's revised rates"
            );
            outbox.set_capacity(minimum);
        }
        DeliveryQueueSize::Configured(size) if size < minimum => tracing::warn!(
            device = %device.id,
            configured = size.get(),
            minimum = minimum.get(),
            per_publish,
            "the configured delivery_queue_size is below the minimum for the server's revised rates; values may be dropped as Overflow gaps"
        ),
        DeliveryQueueSize::Configured(_) => {}
    }
}

/// The library's callback: stamps each value and queues it. Runs inside
/// the session's event loop, so it never waits.
struct Notifications {
    inbox: Inbox,
    clock: Arc<dyn Clock>,
    run: RunId,
}

impl OnSubscriptionNotification for Notifications {
    fn on_data_value(&mut self, value: DataValue, item: &MonitoredItem) {
        let Some(index) = (item.client_handle() as usize).checked_sub(1) else {
            tracing::warn!("a value for monitored item {} without a channel", item.id());
            return;
        };
        let received = Received {
            run: self.run,
            t_wall: self.clock.wall(),
            t_mono: self.clock.mono(),
        };
        self.inbox.push(ChannelIndex(index), value, received);
    }

    /// A bad status means the server ended the subscription, typically
    /// `BadTimeout`: no publish request reached it for its lifetime
    /// (`subscription_lifetime_s`), as in an outage longer than that. Closing the
    /// queue ends [`DeviceSubscription::next`], and the connector replaces
    /// the subscription at once instead of waiting for the watchdog.
    fn on_subscription_status_change(&mut self, notification: StatusChangeNotification) {
        if notification.status.is_bad() {
            tracing::warn!(
                status = %notification.status,
                "the server ended the subscription; it is replaced"
            );
            self.inbox.close();
        } else {
            tracing::info!(status = %notification.status, "the server changed the subscription's status");
        }
    }
}

#[cfg(test)]
mod tests {
    use kyubi_core::PayloadEncoding;

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn service_budget_is_per_exchange_not_the_whole_selection() {
        let budget = Duration::from_millis(10);
        for _ in 0..3 {
            assert!(
                service_call(budget, "CreateMonitoredItems", async {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                    Ok(())
                })
                .await
                .is_ok()
            );
        }
        assert!(matches!(
            service_call(
                budget,
                "CreateMonitoredItems",
                std::future::pending::<Result<(), SessionError>>()
            )
            .await,
            Err(SessionError::TimedOut {
                step: "CreateMonitoredItems",
                ..
            })
        ));
        assert!(
            service_call(budget, "CreateMonitoredItems", async { Ok(()) })
                .await
                .is_ok()
        );
    }

    #[test]
    fn revised_delivery_sizing_uses_captured_policy_and_preserves_explicit_counts() {
        let device = OpcUaDevice::builder("fixture", "opc.tcp://localhost:4840")
            .delivery_queue_min_values(96)
            .delivery_queue_publish_margin(6)
            .build()
            .unwrap();
        let (_inbox, outbox) = queue::bounded(
            device.initial_delivery_queue_size(),
            TimestampMs::new(0),
            &[],
        );
        assert_eq!(outbox.capacity().get(), 96);
        size_queue(&device, &outbox, 40);
        assert_eq!(outbox.capacity().get(), 240);
        let explicit = OpcUaDevice::builder("fixture", "opc.tcp://localhost:4840")
            .delivery_queue_min_values(96)
            .delivery_queue_publish_margin(6)
            .delivery_queue_size(128)
            .build()
            .unwrap();
        let (_inbox, outbox) = queue::bounded(
            explicit.initial_delivery_queue_size(),
            TimestampMs::new(0),
            &[],
        );
        size_queue(&explicit, &outbox, 40);
        assert_eq!(outbox.capacity().get(), 128);
    }

    #[test]
    fn monitored_items_report_every_change_of_status_or_value() {
        let device = OpcUaDevice::builder("plc-1", "opc.tcp://localhost:4840")
            .channel("i=2258", PayloadEncoding::Bytes)
            .channel("i=2259", PayloadEncoding::I32Be)
            .build()
            .unwrap();
        let item = monitored_item(1, NodeId::new(0, 2259u32), &device);
        assert_eq!(item.monitoring_mode, MonitoringMode::Reporting);
        let p = &item.requested_parameters;
        assert_eq!(p.client_handle, 2);
        assert_eq!(p.sampling_interval, 1_000.0);
        // The dead-session bound (15 s) at the 1 s default sampling.
        assert_eq!(p.queue_size, 15);
        assert!(p.discard_oldest);
        let filter = p.filter.inner_as::<DataChangeFilter>().unwrap();
        assert_eq!(filter.trigger, DataChangeTrigger::StatusValue);
        assert_eq!(filter.deadband_type, DeadbandType::None as u32);
    }

    #[test]
    fn revised_rates_are_read_from_the_result() {
        let result = |ms: f64, queue: u32| MonitoredItemCreateResult {
            revised_sampling_interval: ms,
            revised_queue_size: queue,
            ..Default::default()
        };
        assert_eq!(
            revised_item(&result(250.0, 10)),
            (Duration::from_millis(250), 10)
        );
        // 0, negative or not finite: the server's fastest.
        for ms in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(revised_item(&result(ms, 5)), (Duration::ZERO, 5), "{ms}");
        }
    }
}
