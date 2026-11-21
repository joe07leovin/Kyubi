//! Per-tag history detection (ADR 0015, "What is recoverable"): a tag has
//! recoverable history when its `Historizing` attribute is true and its
//! `AccessLevel` has the `HistoryRead` bit. Both are read once per session
//! and cached; a tag not read yet, or whose read failed, is `Unknown`.
//!
//! Uses only `Read`; never `HistoryRead`.

use std::collections::HashMap;
use std::time::Duration;

use kyubi_core::ChannelId;
use kyubi_history_contract::HistorySupport;
use opcua::types::{AttributeId, DataValue, NodeId, ReadValueId, TimestampsToReturn, Variant};

use super::session::{ReadOnlySession, SessionError};

/// The `HistoryRead` bit of `AccessLevel` (OPC UA Part 3, `AccessLevelType`).
const HISTORY_READ_BIT: u8 = 0x04;

/// What the two attributes say. `None` for an attribute means it could not
/// be read (Bad status or an unexpected type).
pub fn classify(access_level: Option<u8>, historizing: Option<bool>) -> HistorySupport {
    match (access_level, historizing) {
        (Some(level), Some(historizing)) => {
            if level & HISTORY_READ_BIT != 0 && historizing {
                HistorySupport::Supported
            } else {
                HistorySupport::Unsupported
            }
        }
        // One attribute already rules history out; the other is not needed.
        (Some(level), None) if level & HISTORY_READ_BIT == 0 => HistorySupport::Unsupported,
        (None, Some(false)) => HistorySupport::Unsupported,
        _ => HistorySupport::Unknown,
    }
}

fn byte_of(value: &DataValue) -> Option<u8> {
    if value.status.is_some_and(|s| s.is_bad()) {
        return None;
    }
    match value.value {
        Some(Variant::Byte(b)) => Some(b),
        _ => None,
    }
}

fn bool_of(value: &DataValue) -> Option<bool> {
    if value.status.is_some_and(|s| s.is_bad()) {
        return None;
    }
    match value.value {
        Some(Variant::Boolean(b)) => Some(b),
        _ => None,
    }
}

/// History support per channel for one session.
#[derive(Debug, Default)]
pub struct HistoryCapabilities {
    known: HashMap<ChannelId, HistorySupport>,
}

impl HistoryCapabilities {
    /// The support detected for `channel`; `Unknown` until read.
    pub fn get(&self, channel: &ChannelId) -> HistorySupport {
        self.known
            .get(channel)
            .copied()
            .unwrap_or(HistorySupport::Unknown)
    }

    /// Forgets everything: a new session reads again.
    pub fn clear(&mut self) {
        self.known.clear();
    }

    /// Reads `AccessLevel` and `Historizing` of every tag not yet read this
    /// session, and caches the answers. A tag whose read failed stays
    /// `Unknown` (and is read again next time).
    pub async fn detect(
        &mut self,
        session: &ReadOnlySession,
        tags: &[(ChannelId, NodeId)],
    ) -> Result<(), SessionError> {
        self.detect_with_limit(
            session,
            tags,
            super::ReadLimits::default().history_tags_per_read,
        )
        .await
    }

    /// Read the same attributes with a captured positive per-call tag budget.
    pub async fn detect_with_limit(
        &mut self,
        session: &ReadOnlySession,
        tags: &[(ChannelId, NodeId)],
        tags_per_read: std::num::NonZeroUsize,
    ) -> Result<(), SessionError> {
        let unread: Vec<&(ChannelId, NodeId)> = tags
            .iter()
            .filter(
                |(id, _)| !matches!(self.known.get(id), Some(s) if *s != HistorySupport::Unknown),
            )
            .collect();
        for batch in unread.chunks(tags_per_read.get()) {
            let request: Vec<ReadValueId> = batch
                .iter()
                .flat_map(|(_, node)| {
                    [AttributeId::AccessLevel, AttributeId::Historizing].map(|attribute| {
                        ReadValueId {
                            node_id: node.clone(),
                            attribute_id: attribute as u32,
                            ..Default::default()
                        }
                    })
                })
                .collect();
            let values = session
                .read(&request, TimestampsToReturn::Neither, Duration::ZERO)
                .await?;
            for ((id, _), pair) in batch.iter().zip(values.chunks(2)) {
                let support = match pair {
                    [level, historizing] => classify(byte_of(level), bool_of(historizing)),
                    _ => HistorySupport::Unknown,
                };
                self.known.insert(*id, support);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use kyubi_core::{ChannelAddress, DeviceId, PayloadEncoding, SourceChannel};

    use super::*;

    #[test]
    fn needs_both_the_bit_and_historizing() {
        assert_eq!(classify(Some(0x05), Some(true)), HistorySupport::Supported);
        assert_eq!(classify(Some(0x07), Some(true)), HistorySupport::Supported);
        assert_eq!(
            classify(Some(0x04), Some(false)),
            HistorySupport::Unsupported
        );
        assert_eq!(
            classify(Some(0x03), Some(true)),
            HistorySupport::Unsupported
        );
        // opc-plc StepUp: CurrentRead + CurrentWrite, not historizing.
        assert_eq!(
            classify(Some(0x03), Some(false)),
            HistorySupport::Unsupported
        );
    }

    #[test]
    fn only_the_history_read_bit_counts() {
        for level in 0..=u8::MAX {
            let expected = if level & 0x04 != 0 {
                HistorySupport::Supported
            } else {
                HistorySupport::Unsupported
            };
            assert_eq!(classify(Some(level), Some(true)), expected, "{level:#04x}");
        }
    }

    #[test]
    fn one_missing_attribute_is_unknown_unless_the_other_rules_history_out() {
        assert_eq!(classify(None, None), HistorySupport::Unknown);
        assert_eq!(classify(Some(0x05), None), HistorySupport::Unknown);
        assert_eq!(classify(None, Some(true)), HistorySupport::Unknown);
        assert_eq!(classify(Some(0x03), None), HistorySupport::Unsupported);
        assert_eq!(classify(None, Some(false)), HistorySupport::Unsupported);
    }

    #[test]
    fn unread_tags_are_unknown() {
        let caps = HistoryCapabilities::default();
        let id = SourceChannel {
            device: DeviceId::new("plc").unwrap(),
            adapter: "opcua".into(),
            address: ChannelAddress::new("nsu=urn:plc;s=Level").unwrap(),
            encoding: PayloadEncoding::Json,
        }
        .id();
        assert_eq!(caps.get(&id), HistorySupport::Unknown);
    }
}
