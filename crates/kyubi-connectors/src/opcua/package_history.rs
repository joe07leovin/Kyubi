//! Independent, read-only historical capability used by the native package.
use async_trait::async_trait;
use kyubi_adapter_contract::adapter_capabilities::{
    History, HistoryEligibility, HistoryPage, HistoryQuery,
};
use kyubi_adapter_contract::adapter_source::{SourceResult, WireChannel, WireSample};
use kyubi_core::{EdgeId, MonoNs, RunId, SourceError, TimestampMs};
use kyubi_history_contract::HistorySupport;
use kyubi_source_process::server::{ReplyBudget, RequestContext};
use std::{collections::VecDeque, num::NonZeroUsize, time::Duration};
use tokio_util::sync::CancellationToken;

use super::{
    HistoryCapabilities, NodeAddress, OpcUaDevice, RawHistoryQuery, Received, map_data_value,
};
use super::{history_pages::Pages, owned_session::OwnedSession};

struct Pending {
    request: HistoryQuery,
    token: String,
    epoch: u64,
    pages: Pages,
    complete: bool,
    ended: bool,
    buffered: VecDeque<WireSample>,
}

/// One package-owned session. It never receives a WAL handle, live session,
/// retry scheduler or command capability from the collector.
pub struct PackageHistory {
    session: Option<OwnedSession>,
    device: OpcUaDevice,
    selected: Vec<WireChannel>,
    page_values: NonZeroUsize,
    response_bytes: NonZeroUsize,
    pending: Option<Pending>,
    sequence: u64,
}
impl PackageHistory {
    /// Open an independent session using the existing adapter's security and
    /// request policy. The supplied selection is the exact reviewed wire selection.
    pub async fn connect(
        device: OpcUaDevice,
        edge: &EdgeId,
        selected: Vec<WireChannel>,
        page_values: NonZeroUsize,
        response_bytes: NonZeroUsize,
    ) -> Result<Self, SourceError> {
        for wire in &selected {
            if wire.protocol.namespace != "opcua" {
                return Err(configuration());
            }
            wire.source_channel(&device.id)
                .map_err(|_| configuration())?;
            wire.address
                .parse::<NodeAddress>()
                .map_err(|_| configuration())?;
        }
        let session = OwnedSession::connect(&device, edge)
            .await
            .map_err(|error| SourceError::Connect(error.into()))?;
        Ok(Self {
            session: Some(session),
            device,
            selected,
            page_values,
            response_bytes,
            pending: None,
            sequence: 0,
        })
    }

    async fn abandon(&mut self) {
        if let Some(mut pending) = self.pending.take()
            && let Some(session) = &self.session
        {
            pending.pages.close(&session.session.history_handle()).await;
        }
    }

    async fn begin(&mut self, query: HistoryQuery) -> Result<Option<HistoryPage>, SourceError> {
        self.abandon().await;
        let session = self.session.as_ref().ok_or_else(configuration)?;
        let epoch = session.epoch().ok_or_else(disconnected)?;
        let target = query
            .channel
            .source_channel(&self.device.id)
            .map_err(|_| configuration())?;
        let address: NodeAddress = query.channel.address.parse().map_err(|_| configuration())?;
        let namespaces = session
            .session
            .namespaces()
            .await
            .map_err(|error| SourceError::Receive(error.into()))?;
        let node = namespaces.node_id(&address).map_err(|_| configuration())?;
        let mut support = HistoryCapabilities::default();
        support
            .detect_with_limit(
                &session.session,
                &[(target.id(), node.clone())],
                self.device.read_limits.history_tags_per_read,
            )
            .await
            .map_err(|error| SourceError::Receive(error.into()))?;
        if session.epoch() != Some(epoch) {
            return Err(disconnected());
        }
        let eligibility = match support.get(&target.id()) {
            HistorySupport::Supported => HistoryEligibility::Supported,
            HistorySupport::Unsupported => HistoryEligibility::Unsupported,
            HistorySupport::Unknown => HistoryEligibility::Unknown,
        };
        if eligibility != HistoryEligibility::Supported {
            return Ok(Some(HistoryPage {
                eligibility,
                samples: Vec::new(),
                next: None,
                complete: false,
            }));
        }
        let policy = self.device.history;
        let chunk_values = policy.chunk_values.min(
            std::num::NonZeroU32::new(u32::try_from(self.page_values.get()).unwrap_or(u32::MAX))
                .ok_or_else(configuration)?,
        );
        let pages = Pages::new(RawHistoryQuery {
            node,
            start: TimestampMs::new(query.start_ms),
            end: TimestampMs::new(query.end_ms),
            chunk_values,
            max_values: policy.max_values_per_chunk,
            request_timeout: Duration::from_millis(policy.request_timeout_ms.get()),
            overall_timeout: Duration::from_millis(policy.overall_timeout_ms.get()),
            min_interval: Duration::from_secs(1) / policy.max_requests_per_s.get(),
            stop: CancellationToken::new(),
        })
        .map_err(|error| SourceError::Receive(error.into()))?;
        self.pending = Some(Pending {
            request: query,
            token: String::new(),
            epoch,
            pages,
            complete: true,
            ended: false,
            buffered: VecDeque::new(),
        });
        Ok(None)
    }
}

impl PackageHistory {
    async fn read_page(&mut self, query: HistoryQuery) -> Result<HistoryPage, SourceError> {
        if query.start_ms >= query.end_ms || !self.selected.contains(&query.channel) {
            return Err(configuration());
        }
        if let Some(cursor) = &query.cursor {
            let pending = self.pending.as_ref().ok_or_else(configuration)?;
            if cursor != &pending.token
                || query.channel != pending.request.channel
                || query.start_ms != pending.request.start_ms
                || query.end_ms != pending.request.end_ms
            {
                return Err(configuration());
            }
        } else if let Some(page) = self.begin(query.clone()).await? {
            return Ok(page);
        }
        let session = self.session.as_ref().ok_or_else(configuration)?;
        let pending = self.pending.as_mut().ok_or_else(configuration)?;
        if session.epoch() != Some(pending.epoch) {
            self.abandon().await;
            return Err(disconnected());
        }
        if pending.buffered.is_empty() && !pending.ended {
            let page = pending
                .pages
                .page(&session.session.history_handle())
                .await
                .map_err(|error| SourceError::Receive(error.into()))?;
            if session.epoch() != Some(pending.epoch) {
                self.abandon().await;
                return Err(disconnected());
            }
            pending.ended = page.ended;
            if page.ended {
                pending.complete &= page.complete;
            }
            let channel = query
                .channel
                .source_channel(&self.device.id)
                .map_err(|_| configuration())?;
            let context = session.session.encoding_context();
            let context = context.read();
            for value in &page.values {
                // These receive/run fields are discarded at the package boundary;
                // only the engine stamps the eventual stored observation.
                let mapped = map_data_value(
                    value,
                    &channel,
                    Received {
                        run: RunId::new(0),
                        t_wall: TimestampMs::new(0),
                        t_mono: MonoNs::new(0),
                    },
                    &context.context(),
                )
                .map_err(|error| SourceError::Receive(error.into()))?;
                let reading = mapped.reading;
                pending.complete &= !mapped.server_overflow && reading.t_origin.is_some();
                if let Some(at) = reading.t_origin {
                    // Native raw-history end bounds are inclusive; the neutral
                    // request is half-open. Do not publish the end-bound sample.
                    if at.get() == query.end_ms {
                        continue;
                    }
                    if at.get() < query.start_ms || at.get() > query.end_ms {
                        pending.complete = false;
                        continue;
                    }
                }
                let mut wire = query.channel.clone();
                wire.encoding = reading.channel.encoding.name().into();
                pending.buffered.push_back(WireSample {
                    channel: wire,
                    payload: reading.payload.into_vec(),
                    source_time_ms: reading.t_origin.map(TimestampMs::get),
                    quality: reading
                        .source_quality
                        .as_ref()
                        .map(|quality| quality.class.code()),
                    status: reading.source_quality.and_then(|quality| quality.native),
                });
            }
        }
        let sequence = self.sequence.checked_add(1).ok_or_else(configuration)?;
        let token = sequence.to_string();
        let mut budget = ReplyBudget::new(
            RequestContext {
                request_id: u64::MAX,
                reply_bytes: self.response_bytes,
            },
            SourceResult::History {
                page: HistoryPage {
                    eligibility: HistoryEligibility::Supported,
                    samples: Vec::new(),
                    next: Some(token.clone()),
                    complete: false,
                },
            },
        )
        .map_err(|_| configuration())?;
        let mut samples = Vec::new();
        while samples.len() < self.page_values.get() {
            let Some(sample) = pending.buffered.front() else {
                break;
            };
            if !budget.admit(sample) {
                break;
            }
            if let Some(sample) = pending.buffered.pop_front() {
                samples.push(sample);
            }
        }
        if samples.is_empty() && !pending.buffered.is_empty() {
            return Err(SourceError::Configuration(
                "Historical value exceeds the reviewed response budget".into(),
            ));
        }
        let ended = pending.ended && pending.buffered.is_empty();
        let complete = ended && pending.complete;
        self.sequence = sequence;
        let next = if ended {
            self.pending = None;
            None
        } else {
            pending.token = token.clone();
            Some(token)
        };
        Ok(HistoryPage {
            eligibility: HistoryEligibility::Supported,
            samples,
            next,
            complete,
        })
    }

    async fn close_session(&mut self) -> Result<(), SourceError> {
        self.abandon().await;
        let session = self.session.take().ok_or_else(configuration)?;
        session
            .close()
            .await
            .map_err(|error| SourceError::Receive(error.into()))
    }
}

#[async_trait]
impl History for PackageHistory {
    async fn read(&mut self, query: HistoryQuery) -> Result<HistoryPage, SourceError> {
        let result = self.read_page(query).await;
        if result.is_err() {
            // A failed page must not leave a reusable cursor positioned after
            // values that were never handed to the engine.
            self.abandon().await;
        }
        result
    }
    async fn close(&mut self) -> Result<(), SourceError> {
        self.close_session().await
    }
}

fn configuration() -> SourceError {
    SourceError::Configuration(
        "Historical request does not match its selected channel, span or continuation".into(),
    )
}
fn disconnected() -> SourceError {
    SourceError::Receive(
        "Historical continuation belongs to an ended or replaced source session".into(),
    )
}
