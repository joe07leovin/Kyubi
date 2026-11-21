//! Native package discovery; names and protocol metadata stay in the adapter.
use async_trait::async_trait;
use kyubi_adapter_contract::adapter_capabilities::{
    Browse, BrowseIssue, BrowsePage, DiscoveredChannel, DiscoveryHints,
};
use kyubi_adapter_contract::adapter_source::{SourceResult, WireChannel, WireProtocol};
use kyubi_core::{EdgeId, SourceError};
use kyubi_source_process::server::{ReplyBudget, RequestContext};
use std::{collections::BTreeMap, num::NonZeroUsize};

use super::{OpcUaDevice, browse, owned_session::OwnedSession, read_properties};

/// A discovery process owns this session and its bounded snapshot. It never
/// borrows the collection process's source or maps source folders into assets.
pub struct PackageBrowse {
    session: Option<OwnedSession>,
    device: OpcUaDevice,
    rows: Vec<DiscoveredChannel>,
    issues: Vec<BrowseIssue>,
    issue_position: usize,
    position: usize,
    sequence: u64,
    token: Option<String>,
    complete: bool,
    page_values: NonZeroUsize,
    response_bytes: NonZeroUsize,
}
impl PackageBrowse {
    /// Open an independent session with explicit page and frame budgets.
    pub async fn connect(
        device: OpcUaDevice,
        edge: &EdgeId,
        page_values: NonZeroUsize,
        response_bytes: NonZeroUsize,
    ) -> Result<Self, SourceError> {
        let session = OwnedSession::connect(&device, edge)
            .await
            .map_err(|error| SourceError::Connect(error.into()))?;
        Ok(Self {
            session: Some(session),
            device,
            rows: Vec::new(),
            issues: Vec::new(),
            issue_position: 0,
            position: 0,
            sequence: 0,
            token: None,
            complete: false,
            page_values,
            response_bytes,
        })
    }

    async fn snapshot(&mut self) -> Result<(), SourceError> {
        self.rows.clear();
        self.issues.clear();
        self.issue_position = 0;
        self.position = 0;
        self.token = None;
        self.complete = false;
        let session = self.session.as_ref().ok_or_else(closed)?;
        let epoch = session.epoch().ok_or_else(closed)?;
        let options = self.device.read_limits.browse_options();
        let report = browse(&session.session, &self.device.browse, options)
            .await
            .map_err(|error| SourceError::Browse(error.into()))?;
        let nodes = report
            .variables
            .iter()
            .map(|variable| variable.node.clone())
            .collect::<Vec<_>>();
        let mut properties = read_properties(&session.session, &nodes, options)
            .await
            .map_err(|error| SourceError::Browse(error.into()))?;
        if session.epoch() != Some(epoch) {
            return Err(SourceError::Browse(
                "Source session changed during discovery; restart traversal".into(),
            ));
        }
        let rows = report
            .variables
            .into_iter()
            .map(|variable| {
                let address = variable.node.to_string();
                let mut hints = DiscoveryHints {
                    names: Some(kyubi_adapter_contract::adapter_capabilities::SourceNames {
                        comment: variable.comment.clone(),
                        data_type: Some(variable.data_type.clone()),
                        origin: variable.path.split_last().map(|(_, p)| p.join("/")),
                        ..Default::default()
                    }),
                    parent_type: variable.parent_type.clone(),
                    ..Default::default()
                };
                let mut labels = BTreeMap::from([
                    ("Data type".into(), variable.data_type),
                    ("Value rank".into(), variable.value_rank.0.to_string()),
                ]);
                if let Some(class) = variable.parent_type {
                    labels.insert("Parent type".into(), class);
                }
                if let Some(properties) = properties.remove(&variable.node) {
                    if let Some(unit) = properties.unit {
                        hints.unit = Some(unit.to_string());
                        if let Some(names) = &mut hints.names {
                            names.unit = Some(unit.to_string());
                        }
                        labels.insert("Engineering unit".into(), unit.to_string());
                    }
                    if let Some(range) = properties.range {
                        hints.range = Some([range.min(), range.max()]);
                        labels.insert("Minimum".into(), range.min().to_string());
                        labels.insert("Maximum".into(), range.max().to_string());
                    }
                }
                DiscoveredChannel {
                    name: super::tag_name(&address).into(),
                    display_name: variable
                        .path
                        .last()
                        .cloned()
                        .unwrap_or_else(|| address.clone()),
                    path: variable.path,
                    properties: labels,
                    hints,
                    channel: WireChannel {
                        settings: super::SourceReadSettings {
                            sampling_interval_ms: None,
                            queue_size: None,
                        }
                        .values(),
                        protocol: WireProtocol {
                            namespace: "opcua".into(),
                        },
                        address,
                        encoding: variable.suggested.name().into(),
                    },
                }
            })
            .collect();
        self.rows = rows;
        self.issues = report
            .skipped
            .iter()
            .map(|skipped| BrowseIssue {
                resource: skipped.node.clone(),
                address: matches!(skipped.reason, super::SkipReason::AttributesUnreadable(_))
                    .then(|| skipped.node.parse::<super::NodeAddress>().ok())
                    .flatten()
                    .map(|address| address.to_string()),
                reason: skipped.reason.to_string(),
            })
            .collect();
        self.issues
            .extend(report.limits_reached.iter().map(|limit| BrowseIssue {
                resource: report.root.to_string(),
                address: None,
                reason: format!("Discovery limit reached: {limit:?}"),
            }));
        self.position = 0;
        self.token = None;
        self.complete = report.limits_reached.is_empty() && report.skipped.is_empty();
        Ok(())
    }
}

#[async_trait]
impl Browse for PackageBrowse {
    async fn page(&mut self, cursor: Option<String>) -> Result<BrowsePage, SourceError> {
        if cursor.is_none() {
            self.snapshot().await?;
        } else if cursor != self.token || self.session.is_none() {
            return Err(SourceError::Configuration(
                "Discovery cursor does not belong to the current traversal".into(),
            ));
        }
        let sequence = self.sequence.checked_add(1).ok_or_else(closed)?;
        let next = sequence.to_string();
        // Reserve the largest possible correlation and this page's possible
        // continuation. Actual RPC envelopes cannot exceed that reservation.
        let mut budget = ReplyBudget::new(
            RequestContext {
                request_id: u64::MAX,
                reply_bytes: self.response_bytes,
            },
            SourceResult::Browsed {
                channels: Vec::new(),
                names: Vec::new(),
                issues: Vec::new(),
                next: Some(next.clone()),
                complete: false,
            },
        )
        .map_err(|_| {
            SourceError::Configuration(
                "Discovery envelope exceeds its reviewed response budget".into(),
            )
        })?;
        let mut channels = Vec::new();
        while channels.len() < self.page_values.get() && self.position < self.rows.len() {
            let named = &self.rows[self.position];
            if !budget.admit_pair(&named.channel, named) {
                break;
            }
            let channel = named.channel.source_channel(&self.device.id).map_err(|_| {
                SourceError::Configuration("Invalid adapter discovery identity".into())
            })?;
            channels.push((channel, named.clone()));
            self.position += 1;
        }
        let mut issues = Vec::new();
        while self.position == self.rows.len()
            && channels.len() + issues.len() < self.page_values.get()
            && self.issue_position < self.issues.len()
        {
            let issue = &self.issues[self.issue_position];
            if !budget.admit(issue) {
                break;
            }
            issues.push(issue.clone());
            self.issue_position += 1;
        }
        if channels.is_empty()
            && issues.is_empty()
            && (self.position < self.rows.len() || self.issue_position < self.issues.len())
        {
            return Err(SourceError::Configuration(
                "A discovered entry exceeds the reviewed response budget".into(),
            ));
        }
        self.sequence = sequence;
        self.token = (self.position < self.rows.len() || self.issue_position < self.issues.len())
            .then_some(next);
        Ok(BrowsePage {
            channels,
            issues,
            next: self.token.clone(),
            complete: self.token.is_none() && self.complete,
        })
    }

    async fn close(&mut self) -> Result<(), SourceError> {
        self.rows.clear();
        self.issues.clear();
        self.token = None;
        self.session
            .take()
            .ok_or_else(closed)?
            .close()
            .await
            .map_err(|error| SourceError::Browse(error.into()))
    }
}
fn closed() -> SourceError {
    SourceError::Configuration(
        "Discovery session is closed or its cursor space is exhausted".into(),
    )
}
