//! Kokonoe's topic tree (ADR 0018, M6 step 2): where each point is published.
//! It is broker-agnostic and holds no MQTT type, so a second transport
//! behind `KokonoeTransport` reuses it unchanged.
//!
//! Publication paths and owner grouping are resolved by the injected context engine.
//! Transport roots, metadata suffixes and collision checks belong here.
//!
//! [`TopicMap::build`] rejects two channels that land on one topic.
//! [`TopicMap::rename_clears`] lists the topics a mapping change vacates in
//! both trees; each one is cleared with an empty retained publish.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use kyubi_context::mapping_suggest::suggest_segment;
use kyubi_context_contract::context::ResolvedContext;
use kyubi_core::EdgeId;
use kyubi_core::{ChannelAddress, ChannelId, DeviceId};

/// A rejected root, point or topic map.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TopicError {
    /// A root prefix is empty, has an empty level, has a wildcard, or starts with `$`.
    #[error("invalid topic root {value:?}: no empty levels, no '+' or '#', no leading '$'")]
    InvalidRoot {
        /// The rejected root.
        value: String,
    },
    /// A device id or address with nothing left once folded to `[a-z0-9-]`.
    #[error("{kind} {value:?} has no letter or digit to build a topic level from")]
    Unfoldable {
        /// `device` or `address`.
        kind: &'static str,
        /// The rejected text.
        value: String,
    },
    /// Two channels would publish to one topic.
    #[error("channels {first} and {second} both map to topic {topic}")]
    Collision {
        /// The shared state topic.
        topic: String,
        /// The channel that claimed it first (in `ChannelId` order).
        first: ChannelId,
        /// The channel that collided with it.
        second: ChannelId,
    },
}

/// The first levels of a tree, e.g. `kokonoe` or `kokonoe-meta`. It holds no
/// empty level, no `+` or `#`, and does not start with `$`. A trailing `/`
/// is dropped.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TopicRoot(String);

impl TopicRoot {
    /// Validates a root from config.
    pub fn new(value: impl Into<String>) -> Result<Self, TopicError> {
        let value = value.into();
        let trimmed = value.strip_suffix('/').unwrap_or(&value);
        let valid = !trimmed.is_empty()
            && !trimmed.starts_with('$')
            && trimmed
                .split('/')
                .all(|level| !level.is_empty() && !level.contains(['+', '#', '\0']));
        if valid {
            Ok(Self(trimmed.to_owned()))
        } else {
            Err(TopicError::InvalidRoot { value })
        }
    }

    /// The default root of the value tree, `kokonoe`.
    pub fn values() -> Self {
        Self(crate::layout::Layout::default().topics.values)
    }

    /// The default root of the meta tree, `kokonoe-meta`.
    pub fn meta() -> Self {
        Self(crate::layout::Layout::default().topics.meta)
    }

    /// The root as text, without a trailing `/`.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A full topic to publish to.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Topic(String);

impl Topic {
    /// The topic as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Topic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Where a point sits in the tree, below the root.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PointPath {
    /// From the M3a mapping (ADR 0009). Its segments are already `[a-z0-9-]`.
    Mapped(ResolvedContext),
    /// Not mapped yet. Both levels are folded to `[a-z0-9-]`.
    Unmapped {
        /// The folded device id.
        device: String,
        /// The folded address.
        address: String,
    },
}

impl PointPath {
    /// A mapped point.
    pub fn mapped(path: impl Into<ResolvedContext>) -> Self {
        Self::Mapped(path.into())
    }

    /// An unmapped point. Its device id and its whole address are folded,
    /// so `ns=2;s=Tk201/Level` becomes `ns-2-s-tk201-level`. Fails if
    /// either one has no letter or digit.
    pub fn unmapped(device: &DeviceId, address: &ChannelAddress) -> Result<Self, TopicError> {
        let fold = |kind, text: &str| {
            suggest_segment(text).ok_or_else(|| TopicError::Unfoldable {
                kind,
                value: text.to_owned(),
            })
        };
        Ok(Self::Unmapped {
            device: fold("device", device.as_str())?,
            address: fold("address", address.as_str())?,
        })
    }

    /// Whether the point comes from the mapping.
    pub fn is_mapped(&self) -> bool {
        matches!(self, Self::Mapped(context) if matches!(context.path,kyubi_context_contract::context::Path::Levels(_)))
    }

    /// The point's levels below the root, up to and including the signal.
    fn signal_levels(&self, names: &kyubi_payload::Topics, level: &Level) -> String {
        match self {
            Self::Mapped(path) => match &path.path {
                kyubi_context_contract::context::Path::Raw(address) => format!(
                    "{}/{}/{}",
                    names.raw,
                    path.owner
                        .as_deref()
                        .map(|o| escape(level, o))
                        .unwrap_or_default(),
                    escape(level, address)
                ),
                kyubi_context_contract::context::Path::Levels(_) => path.topic.clone(),
            },
            Self::Unmapped { device, address } => format!("{}/{device}/{address}", names.unmapped),
        }
    }

    /// The equipment's levels below the root. `None` for an unmapped
    /// point, which has no equipment.
    fn equipment_levels(&self) -> Option<String> {
        match self {
            Self::Mapped(p) => p.owner.clone(),
            Self::Unmapped { .. } => None,
        }
    }
}

/// Builds topics in the value tree and the meta tree. One builder serves
/// both trees, through the root it is given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopicTree {
    layout: crate::layout::Layout,
    values: TopicRoot,
    meta: TopicRoot,
    /// This transport's topic-level rule, read once from its addressing data.
    level: Level,
}

impl Default for TopicTree {
    fn default() -> Self {
        Self::new(TopicRoot::values(), TopicRoot::meta())
    }
}

impl TopicTree {
    /// A tree with the given value and meta roots.
    pub fn new(values: TopicRoot, meta: TopicRoot) -> Self {
        Self {
            values,
            meta,
            layout: crate::layout::Layout::default(),
            level: level(),
        }
    }

    /// Build from an already selected, validated site layout.
    pub fn with_layout(layout: crate::layout::Layout) -> Result<Self, String> {
        layout.validate()?;
        Ok(Self {
            values: TopicRoot::new(&layout.topics.values).map_err(|e| e.to_string())?,
            meta: TopicRoot::new(&layout.topics.meta).map_err(|e| e.to_string())?,
            layout,
            level: level(),
        })
    }
    /// Layout used for both topic paths and payloads.
    pub fn layout(&self) -> &crate::layout::Layout {
        &self.layout
    }
    fn join(root: &TopicRoot, levels: &str, leaf: &str) -> Topic {
        Topic(kyubi_payload::join(root.as_str(), levels, leaf))
    }

    /// The point's value topic: `<values>/.../<signal>/state`.
    pub fn state(&self, point: &PointPath) -> Topic {
        Self::join(
            &self.values,
            &point.signal_levels(&self.layout.topics, &self.level),
            &self.layout.topics.state,
        )
    }

    /// The point's recovery topic in the meta tree: `<meta>/.../<signal>/_recovery`.
    pub fn recovery(&self, point: &PointPath) -> Topic {
        Self::join(
            &self.meta,
            &point.signal_levels(&self.layout.topics, &self.level),
            &self.layout.topics.recovery,
        )
    }

    /// The point's equipment `_meta` topic in the meta tree:
    /// `<meta>/.../<equipment>/_meta`. `None` for an unmapped point.
    pub fn equipment_meta(&self, point: &PointPath) -> Option<Topic> {
        point
            .equipment_levels()
            .map(|levels| Self::join(&self.meta, &levels, &self.layout.topics.equipment))
    }

    /// The edge's status topic: `<meta>/<edge>/_status`.
    pub fn status(&self, edge: &EdgeId) -> Topic {
        Self::join(&self.meta, edge.as_str(), &self.layout.topics.status)
    }

    /// Every topic the point owns, in both trees.
    fn owned(&self, point: &PointPath) -> impl Iterator<Item = Topic> {
        [
            Some(self.state(point)),
            Some(self.recovery(point)),
            self.equipment_meta(point),
        ]
        .into_iter()
        .flatten()
    }
}

/// Each channel's point under one mapping bundle. No two channels share a
/// topic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopicMap {
    tree: TopicTree,
    points: BTreeMap<ChannelId, PointPath>,
}

impl TopicMap {
    /// Builds the map. Fails on the first two channels whose state topics
    /// are equal; the check runs in `ChannelId` order, so the result is
    /// deterministic. A recovery topic mirrors its state topic, so a
    /// collision there is caught too. A channel listed twice keeps its last
    /// point.
    pub fn build(
        tree: TopicTree,
        points: impl IntoIterator<Item = (ChannelId, PointPath)>,
    ) -> Result<Self, TopicError> {
        let points: BTreeMap<ChannelId, PointPath> = points.into_iter().collect();
        let mut seen: BTreeMap<Topic, ChannelId> = BTreeMap::new();
        for (channel, point) in &points {
            for levels in [
                Some(point.signal_levels(&tree.layout.topics, &tree.level)),
                point.equipment_levels(),
            ]
            .into_iter()
            .flatten()
            {
                TopicRoot::new(levels)?;
            }
            let topic = tree.state(point);
            if let Some(first) = seen.get(&topic) {
                return Err(TopicError::Collision {
                    topic: topic.0,
                    first: *first,
                    second: *channel,
                });
            }
            seen.insert(topic, *channel);
        }
        Ok(Self { tree, points })
    }

    /// The tree the map builds topics with.
    pub fn tree(&self) -> &TopicTree {
        &self.tree
    }

    /// The channel's point, if it has one.
    pub fn point(&self, channel: &ChannelId) -> Option<&PointPath> {
        self.points.get(channel)
    }

    /// The channel's value topic, if it has a point.
    pub fn state(&self, channel: &ChannelId) -> Option<Topic> {
        self.point(channel).map(|p| self.tree.state(p))
    }

    /// Every topic owned by any point, in both trees, sorted. The set a
    /// start persists so a later start can clear what left it.
    pub fn owned_topics(&self) -> Vec<Topic> {
        self.owned().into_iter().collect()
    }

    /// Every topic owned by any point, in both trees.
    fn owned(&self) -> BTreeSet<Topic> {
        self.points
            .values()
            .flat_map(|p| self.tree.owned(p))
            .collect()
    }

    /// The topics `old` used that `new` no longer uses, in both trees,
    /// sorted. Each one is cleared with an empty retained publish. A topic
    /// that another channel now uses is not vacated: it gets overwritten.
    /// `_status` belongs to the edge, not to a point, so it is never listed.
    pub fn rename_clears(old: &Self, new: &Self) -> Vec<Topic> {
        let kept = new.owned();
        old.owned()
            .into_iter()
            .filter(|t| !kept.contains(t))
            .collect()
    }
}

/// This transport's own addressing (`connectors/native-mqtt/addressing.toml`): its topic-level
/// rule as data, applied by the CLR's one escape. Compiled in, so it cannot change under a
/// running output; a test proves it loads.
fn addressing() -> Result<kyubi_clr::writer::ShapeAddressing, String> {
    toml::from_str(include_str!(
        "../../../connectors/native-mqtt/addressing.toml"
    ))
    .map_err(|e| format!("the MQTT addressing: {e}"))
}

/// The topic-level rule, or why its data did not read.
type Level = Result<kyubi_clr::output::Escape, String>;

fn level() -> Level {
    addressing().map(|a| a.readings.escape)
}

// MQTT topic syntax is this transport's rule, as data. Raw identities are encoded reversibly,
// never slugged. The rule refuses nothing; were its data ever unreadable, every byte is
// percent-encoded (still one level, still reversible), never written raw.
fn escape(level: &Level, value: &str) -> String {
    match level.as_ref().map(|rule| rule.apply(value)) {
        Ok(Ok(level)) => level,
        _ => value.bytes().map(|b| format!("%{b:02X}")).collect(),
    }
}

#[cfg(test)]
use crate::schema_fixture;

#[cfg(test)]
mod tests {
    use super::*;

    use kyubi_core::Hash32;

    fn ch(n: u8) -> ChannelId {
        kyubi_adapter_contract::adapter_sink::MappingRow {
            channel: Hash32::from_bytes([n; 32]).to_string(),
            fields: Default::default(),
        }
        .channel_id()
        .unwrap()
    }

    fn path(equipment: &str, signal: &str) -> PointPath {
        let s = |v: &str| v.to_owned();
        PointPath::mapped(schema_fixture::resolved([
            s("gis"),
            s("pbg"),
            s("salts"),
            s("u200"),
            s(equipment),
            s(signal),
        ]))
    }

    fn unmapped(device: &str, address: &str) -> PointPath {
        PointPath::unmapped(
            &DeviceId::new(device).unwrap(),
            &ChannelAddress::new(address).unwrap(),
        )
        .unwrap()
    }

    fn topics(v: &[Topic]) -> Vec<&str> {
        v.iter().map(Topic::as_str).collect()
    }

    #[test]
    fn mapped_point_topics_in_both_trees() {
        let tree = TopicTree::default();
        let p = path("tk-201", "level");
        assert_eq!(
            tree.state(&p).as_str(),
            "kokonoe/gis/pbg/salts/u200/tk-201/level/state"
        );
        assert_eq!(
            tree.recovery(&p).as_str(),
            "kokonoe-meta/gis/pbg/salts/u200/tk-201/level/_recovery"
        );
        assert_eq!(
            tree.equipment_meta(&p).unwrap().as_str(),
            "kokonoe-meta/gis/pbg/salts/u200/tk-201/_meta"
        );
        assert!(p.is_mapped());
    }

    #[test]
    fn unmapped_point_folds_device_and_whole_address() {
        let tree = TopicTree::default();
        let p = unmapped("PLC Salts_01", "ns=2;s=Tk201/Level");
        assert_eq!(
            tree.state(&p).as_str(),
            "kokonoe/_unmapped/plc-salts-01/ns-2-s-tk201-level/state"
        );
        assert_eq!(
            tree.recovery(&p).as_str(),
            "kokonoe-meta/_unmapped/plc-salts-01/ns-2-s-tk201-level/_recovery"
        );
        assert_eq!(tree.equipment_meta(&p), None);
        assert!(!p.is_mapped());
    }

    #[test]
    fn folded_levels_hold_no_wildcard_dollar_or_separator() {
        let tree = TopicTree::default();
        let p = unmapped("$SYS/+", "a/#/+ b$");
        let t = tree.state(&p);
        assert_eq!(t.as_str(), "kokonoe/_unmapped/sys/a-b/state");
        assert!(!t.as_str().contains(['+', '#', '$']));
        assert!(t.as_str().split('/').all(|level| !level.is_empty()));
    }

    #[test]
    fn unfoldable_text_is_rejected() {
        let err = PointPath::unmapped(
            &DeviceId::new("plc").unwrap(),
            &ChannelAddress::new("/;=").unwrap(),
        )
        .unwrap_err();
        assert!(matches!(
            err,
            TopicError::Unfoldable {
                kind: "address",
                ..
            }
        ));
        let err = PointPath::unmapped(
            &DeviceId::new("++").unwrap(),
            &ChannelAddress::new("a").unwrap(),
        )
        .unwrap_err();
        assert!(matches!(err, TopicError::Unfoldable { kind: "device", .. }));
    }

    #[test]
    fn status_topic_per_edge() {
        let edge = EdgeId::new("pbg-salts-edge01").unwrap();
        assert_eq!(
            TopicTree::default().status(&edge).as_str(),
            "kokonoe-meta/pbg-salts-edge01/_status"
        );
    }

    #[test]
    fn custom_roots_are_used_and_a_trailing_slash_dropped() {
        let tree = TopicTree::new(
            TopicRoot::new("plant/kokonoe/").unwrap(),
            TopicRoot::new("plant/meta").unwrap(),
        );
        let p = path("tk-201", "level");
        assert_eq!(
            tree.state(&p).as_str(),
            "plant/kokonoe/gis/pbg/salts/u200/tk-201/level/state"
        );
        assert_eq!(
            tree.equipment_meta(&p).unwrap().as_str(),
            "plant/meta/gis/pbg/salts/u200/tk-201/_meta"
        );
    }

    #[test]
    fn root_rejects_wildcards_dollar_and_empty_levels() {
        for bad in [
            "",
            "/",
            "$SYS",
            "kokonoe/+",
            "kokonoe/#",
            "a#b",
            "a//b",
            "/kokonoe",
            "kokonoe//",
        ] {
            assert!(TopicRoot::new(bad).is_err(), "{bad:?}");
        }
        for ok in ["kokonoe", "kokonoe-meta", "plant/kokonoe", "kokonoe/"] {
            assert!(TopicRoot::new(ok).is_ok(), "{ok:?}");
        }
    }

    #[test]
    fn shipped_pack_normalization_does_not_invent_a_quarantine_prefix() {
        // `_unmapped` cannot be an enterprise: a segment has no `_`.
        let resolved = schema_fixture::resolved([
            crate::layout::Layout::default().topics.unmapped,
            "pbg".into(),
            "salts".into(),
            "u200".into(),
            "tk-201".into(),
            "level".into(),
        ]);
        assert_ne!(
            resolved.path.components()[0].segment,
            crate::layout::Layout::default().topics.unmapped
        );
    }

    #[test]
    fn build_rejects_two_channels_on_one_topic() {
        let err = TopicMap::build(
            TopicTree::default(),
            [
                (ch(2), unmapped("plc", "ns=2;s=A.B")),
                (ch(1), unmapped("plc", "ns=2;s=a_b")),
            ],
        )
        .unwrap_err();
        assert_eq!(
            err,
            TopicError::Collision {
                topic: "kokonoe/_unmapped/plc/ns-2-s-a-b/state".to_owned(),
                first: ch(1),
                second: ch(2),
            }
        );
    }

    #[test]
    fn build_accepts_distinct_points_and_looks_them_up() {
        let map = TopicMap::build(
            TopicTree::default(),
            [
                (ch(1), path("tk-201", "level")),
                (ch(2), unmapped("plc", "x")),
            ],
        )
        .unwrap();
        assert_eq!(
            map.state(&ch(1)).unwrap().as_str(),
            "kokonoe/gis/pbg/salts/u200/tk-201/level/state"
        );
        assert_eq!(
            map.state(&ch(2)).unwrap().as_str(),
            "kokonoe/_unmapped/plc/x/state"
        );
        assert_eq!(map.state(&ch(3)), None);
        assert_eq!(map.point(&ch(2)), Some(&unmapped("plc", "x")));
    }

    #[test]
    fn rename_clears_vacated_topics_in_both_trees() {
        let old = TopicMap::build(
            TopicTree::default(),
            [
                (ch(1), unmapped("plc", "lvl")),
                (ch(2), path("tk-201", "temp")),
            ],
        )
        .unwrap();
        // ch1 gets mapped onto tk-202; ch2 stays.
        let new = TopicMap::build(
            TopicTree::default(),
            [
                (ch(1), path("tk-202", "level")),
                (ch(2), path("tk-201", "temp")),
            ],
        )
        .unwrap();
        assert_eq!(
            topics(&TopicMap::rename_clears(&old, &new)),
            [
                "kokonoe-meta/_unmapped/plc/lvl/_recovery",
                "kokonoe/_unmapped/plc/lvl/state"
            ]
        );
    }

    #[test]
    fn rename_clears_an_equipment_meta_only_when_no_point_keeps_it() {
        let old = TopicMap::build(
            TopicTree::default(),
            [
                (ch(1), path("tk-201", "level")),
                (ch(2), path("tk-201", "temp")),
            ],
        )
        .unwrap();
        // ch1 moves to tk-202; ch2 keeps tk-201 alive.
        let one_moved = TopicMap::build(
            TopicTree::default(),
            [
                (ch(1), path("tk-202", "level")),
                (ch(2), path("tk-201", "temp")),
            ],
        )
        .unwrap();
        assert_eq!(
            topics(&TopicMap::rename_clears(&old, &one_moved)),
            [
                "kokonoe-meta/gis/pbg/salts/u200/tk-201/level/_recovery",
                "kokonoe/gis/pbg/salts/u200/tk-201/level/state",
            ]
        );
        // Both move: tk-201's `_meta` is vacated too.
        let both_moved = TopicMap::build(
            TopicTree::default(),
            [
                (ch(1), path("tk-202", "level")),
                (ch(2), path("tk-202", "temp")),
            ],
        )
        .unwrap();
        assert!(
            TopicMap::rename_clears(&old, &both_moved)
                .iter()
                .any(|t| t.as_str() == "kokonoe-meta/gis/pbg/salts/u200/tk-201/_meta")
        );
    }

    #[test]
    fn rename_does_not_clear_a_topic_another_channel_takes_over() {
        let old =
            TopicMap::build(TopicTree::default(), [(ch(1), path("tk-201", "level"))]).unwrap();
        // ch1 leaves; ch2 now owns the same point: overwritten, not cleared.
        let new =
            TopicMap::build(TopicTree::default(), [(ch(2), path("tk-201", "level"))]).unwrap();
        assert!(TopicMap::rename_clears(&old, &new).is_empty());
    }

    #[test]
    fn an_unchanged_mapping_clears_nothing() {
        let map = TopicMap::build(
            TopicTree::default(),
            [
                (ch(1), path("tk-201", "level")),
                (ch(2), unmapped("plc", "x")),
            ],
        )
        .unwrap();
        assert!(TopicMap::rename_clears(&map, &map).is_empty());
    }

    #[test]
    fn a_removed_channel_has_its_topics_cleared() {
        let old =
            TopicMap::build(TopicTree::default(), [(ch(1), path("tk-201", "level"))]).unwrap();
        let new = TopicMap::build(TopicTree::default(), []).unwrap();
        assert_eq!(
            topics(&TopicMap::rename_clears(&old, &new)),
            [
                "kokonoe-meta/gis/pbg/salts/u200/tk-201/_meta",
                "kokonoe-meta/gis/pbg/salts/u200/tk-201/level/_recovery",
                "kokonoe/gis/pbg/salts/u200/tk-201/level/state",
            ]
        );
    }

    /// The old rule every plant topic was written by (kept here only as the oracle): every byte
    /// outside RFC 3986's unreserved set as `%` and two upper-case hex digits.
    fn old_rule(value: &str) -> String {
        value
            .bytes()
            .map(|b| {
                if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                    char::from(b).to_string()
                } else {
                    format!("%{b:02X}")
                }
            })
            .collect()
    }

    /// The topic levels a plant writes are byte for byte what the old rule wrote: every single
    /// character (ASCII and beyond) and the hostile ones, now from the package's own data.
    #[test]
    fn topic_levels_are_byte_for_byte_the_old_rule() {
        assert!(addressing().is_ok(), "{:?}", addressing().err());
        let mut values: Vec<String> = (0u32..0x250)
            .filter_map(char::from_u32)
            .map(String::from)
            .collect();
        values.extend(
            [
                "",
                ".",
                "..",
                "tank/level",
                "a+b#c",
                "x\0y",
                " sp ace",
                "ä€😀",
                "%41",
                "../etc",
            ]
            .map(str::to_owned),
        );
        for value in &values {
            assert_eq!(escape(&level(), value), old_rule(value), "{value:?}");
        }
    }
}
