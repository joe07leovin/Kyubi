#![allow(clippy::expect_used, reason = "fixtures name their failures")]
//! One captured model shared by the measurement and equivalence cases: `points` things
//! spread over `groups` kinds, each with one `quantity` reading point on its own channel.
use kyubi_context_contract::context_rows::{Definition, Snapshot, Thing};
use kyubi_core::{ChannelAddress, Record, SourceChannel};
use kyubi_rules_contract::rules::Value;
use kyubi_rules_engine::model::{Model, Point};
use kyubi_rules_lang::pack::Pack;
use std::collections::BTreeMap;

pub struct Indexed {
    version: String,
    instances: BTreeMap<String, Vec<String>>,
    points: BTreeMap<String, Point>,
}
impl Model for Indexed {
    fn instances(&self, s: &Snapshot, kind: &str) -> Vec<String> {
        if s.version == self.version {
            self.instances.get(kind).cloned().unwrap_or_default()
        } else {
            Vec::new()
        }
    }
    fn thing(&self, s: &Snapshot, instance: &str, path: &[String]) -> Option<String> {
        (s.version == self.version && path.is_empty() && self.points.contains_key(instance))
            .then(|| instance.to_owned())
    }
    fn attribute(&self, _: &Snapshot, _: &str, _: &str, _: &Pack) -> Value {
        Value::Unknown
    }
    fn point(&self, s: &Snapshot, instance: &str, measure: &str, sort: &str) -> Option<Point> {
        if s.version == self.version && measure == "quantity" && sort == "reading" {
            self.points.get(instance).cloned()
        } else {
            None
        }
    }
}
pub struct Captured {
    pub model: Indexed,
    pub snapshot: Record,
    pub channels: Vec<SourceChannel>,
}
pub fn captured(points: usize, groups: usize) -> Captured {
    captured_as(points, groups, "measurement", 0, 0)
}
/// A captured graph version: `points` things from `valid_from`, thing `i` reading channel
/// `value-((i + shift) % points)`.
pub fn captured_as(
    points: usize,
    groups: usize,
    version: &str,
    valid_from: i64,
    shift: usize,
) -> Captured {
    let mut snapshot = Snapshot::new(version.into(), valid_from);
    let mut model = Indexed {
        version: snapshot.version.clone(),
        instances: BTreeMap::new(),
        points: BTreeMap::new(),
    };
    let mut channels = Vec::new();
    for i in 0..points {
        let kind = format!("group-{}", i % groups);
        let id = format!("member-{i}");
        let mut channel = super::support::channel();
        channel.address =
            ChannelAddress::new(format!("value-{}", (i + shift) % points)).expect("address");
        snapshot
            .schema
            .entry(kind.clone())
            .or_insert_with(|| Definition {
                attributes: [
                    ("channel".into(), "text".into()),
                    ("unit".into(), "text".into()),
                    ("measure".into(), "text".into()),
                    ("sort".into(), "text".into()),
                ]
                .into(),
                ..Definition::default()
            });
        snapshot.things.push(Thing {
            entity: kind.clone(),
            id: id.clone(),
            fields: [
                ("channel".into(), Some(channel.id().to_string())),
                ("unit".into(), Some("1".into())),
                ("measure".into(), Some("quantity".into())),
                ("sort".into(), Some("reading".into())),
            ]
            .into(),
        });
        model
            .instances
            .entry(kind.clone())
            .or_default()
            .push(id.clone());
        model.points.insert(
            id,
            Point {
                channel: channel.id().to_string(),
                unit: "1".into(),
                kind,
                measure: "quantity".into(),
            },
        );
        channels.push(channel);
    }
    snapshot.transition(None).expect("captured context");
    Captured {
        model,
        snapshot: Record::of(&snapshot).expect("snapshot seals"),
        channels,
    }
}
/// One reading of `channel` sealed at `wall` with source time `origin`.
pub fn reading(channel: &SourceChannel, wall: i64, origin: i64, value: i64) -> Record {
    let mut r = super::support::reading(wall, value);
    if let Record::RawPayload(raw) = &mut r {
        raw.channel = channel.clone();
        raw.t_origin = Some(kyubi_core::TimestampMs::new(origin));
    }
    r
}
/// Several captured versions behind one model: each snapshot is answered by its own.
pub struct Versions(pub Vec<Indexed>);
impl Versions {
    fn of(&self, s: &Snapshot) -> Option<&Indexed> {
        self.0.iter().find(|m| m.version == s.version)
    }
}
impl Model for Versions {
    fn instances(&self, s: &Snapshot, kind: &str) -> Vec<String> {
        self.of(s).map(|m| m.instances(s, kind)).unwrap_or_default()
    }
    fn thing(&self, s: &Snapshot, instance: &str, path: &[String]) -> Option<String> {
        self.of(s)?.thing(s, instance, path)
    }
    fn attribute(&self, _: &Snapshot, _: &str, _: &str, _: &Pack) -> Value {
        Value::Unknown
    }
    fn point(&self, s: &Snapshot, instance: &str, measure: &str, sort: &str) -> Option<Point> {
        self.of(s)?.point(s, instance, measure, sort)
    }
}
