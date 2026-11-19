//! The Sparkplug B topic namespace:
//! `spBv1.0/<group>/<type>/<edge_node>[/<device>]`, written by the output and
//! read by the source through the same two functions.

use crate::{MessageType, NAMESPACE};

/// One parsed Sparkplug topic, borrowing from the topic text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Topic<'a> {
    /// The group id.
    pub group: &'a str,
    /// The message type.
    pub kind: MessageType,
    /// The edge node id.
    pub node: &'a str,
    /// The device id: present exactly for device message types.
    pub device: Option<&'a str>,
}

impl<'a> Topic<'a> {
    /// Parses a topic; `None` for anything outside the namespace, an unknown
    /// type, an empty level, an extra level, or a device level on a node
    /// message (or none on a device message).
    pub fn parse(text: &'a str) -> Option<Self> {
        let mut parts = text.split('/');
        if parts.next()? != NAMESPACE {
            return None;
        }
        let group = parts.next()?;
        let kind = MessageType::parse(parts.next()?)?;
        let node = parts.next()?;
        let device = parts.next();
        if parts.next().is_some()
            || group.is_empty()
            || node.is_empty()
            || device.is_some_and(str::is_empty)
            || kind.is_device() != device.is_some()
        {
            return None;
        }
        Some(Self {
            group,
            kind,
            node,
            device,
        })
    }
}

/// The topic of a message. `device` is used as given (a filter may pass `+`).
pub fn format(group: &str, kind: MessageType, node: &str, device: Option<&str>) -> String {
    let base = format!("{NAMESPACE}/{group}/{}/{node}", kind.as_str());
    match device {
        Some(d) => format!("{base}/{d}"),
        None => base,
    }
}

/// Whether a subscription filter lies under the namespace (and is not the
/// bare namespace itself).
pub fn under_namespace(filter: &str) -> bool {
    filter
        .strip_prefix(NAMESPACE)
        .and_then(|rest| rest.strip_prefix('/'))
        .is_some_and(|rest| !rest.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_and_parse_are_one_round_trip() {
        for (kind, device) in [
            (MessageType::NBirth, None),
            (MessageType::NData, None),
            (MessageType::NCmd, None),
            (MessageType::DBirth, Some("pump-1")),
            (MessageType::DCmd, Some("pump-1")),
        ] {
            let text = format("plant", kind, "edge01", device);
            let topic = Topic::parse(&text).unwrap();
            assert_eq!(
                (topic.group, topic.kind, topic.node, topic.device),
                ("plant", kind, "edge01", device)
            );
        }
    }

    #[test]
    fn malformed_topics_are_none() {
        for bad in [
            "spBv1.0",
            "spBv1.0/g",
            "spBv1.0/g/NBIRTH",
            "spBv1.0//NBIRTH/n",
            "spBv1.0/g/NBIRTH/n/d",
            "spBv1.0/g/DDATA/n",
            "spBv1.0/g/DDATA/n/",
            "spBv1.0/g/DDATA/n/d/extra",
            "spBv1.0/STATE/host",
            "spAv1.0/g/NBIRTH/n",
            "other/g/NBIRTH/n",
        ] {
            assert!(Topic::parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn filters_must_be_under_the_namespace() {
        assert!(under_namespace("spBv1.0/plant/#"));
        assert!(!under_namespace("spBv1.0/"));
        assert!(!under_namespace("spBv1.0"));
        assert!(!under_namespace("#"));
        assert!(!under_namespace("spBv1.0x/plant"));
    }
}
