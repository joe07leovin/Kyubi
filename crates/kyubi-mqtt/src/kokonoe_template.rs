//! Sparkplug B templates from the site's context model (shape `templates`).
//!
//! Each kind in the sealed context snapshot becomes one Template definition;
//! each thing of that kind is one instance of it. Which context types and
//! attributes hold "thing", "kind", "member", "measure", "unit", limits and
//! meaning is the publication layout's data, never a word in this code. An
//! empty or absent context gives no templates: every metric stays flat.

use std::collections::{BTreeMap, BTreeSet};

use crate::kokonoe_sparkplug::{DataType, SparkplugMap};
use kyubi_context::mapping_suggest::suggest_segment;
use kyubi_context_contract::context_rows::Snapshot;
use kyubi_core::ChannelId;
use sha2::{Digest, Sha256};

/// The largest MQTT remaining length (MQTT 3.1.1 section 2.2.3).
const MQTT_MAX_PACKET: u64 = 268_435_455;

/// The bytes a PUBLISH adds around its topic and payload at QoS 1: fixed
/// header (1), remaining length (up to 4), topic length (2), packet id (2).
pub const PUBLISH_OVERHEAD: usize = 9;

/// How the Sparkplug face lays out devices.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    /// One flat metric per signal (the original layout, byte-identical).
    #[default]
    Flat,
    /// One Template definition per kind, one instance per thing.
    Templates,
}

/// Which context types and attributes the templates read. Every name is data.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelBinding {
    /// The context type of a thing (an instance).
    pub thing: String,
    /// The thing's attribute naming its kind (the template).
    pub kind: String,
    /// The context type of a member (one mapped point); its id is the channel id.
    pub member: String,
    /// The member's attribute referencing its thing.
    pub owner: String,
    /// The member's attribute naming its measure (the template member name).
    pub measure: String,
}

/// Sparkplug property names for the engineering facts of a member.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EngineeringKeys {
    /// Optional UDT property for the ontology role.
    pub semantic_role: Option<String>,
    /// Unit property.
    pub unit: String,
    /// Low limit property.
    pub low: String,
    /// High limit property.
    pub high: String,
    /// Meaning property.
    pub documentation: String,
}

/// The `[sparkplug]` section of the publication layout.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateLayout {
    /// `flat` (default) or `templates`.
    #[serde(default)]
    pub shape: Shape,
    /// After a model change, wait this long for more before one rebirth (ms).
    pub rebirth_pace_ms: u64,
    /// The broker's packet limit; a birth packet larger than this is refused
    /// at layout time. With templates on it is also the transport's packet
    /// budget (bytes).
    pub max_birth_bytes: u64,
    /// Most members one kind may have.
    pub max_members: u64,
    /// Longest kind or member name (bytes).
    pub max_name_bytes: u64,
    /// Host rebirth requests kept in the record beside the position.
    pub rebirth_requests_kept: u64,
    /// Metric-name prefix of a Template definition in NBIRTH.
    pub definition_prefix: String,
    /// Where the model's facts live.
    pub model: ModelBinding,
    /// Property names of the engineering facts.
    pub properties: EngineeringKeys,
}

impl TemplateLayout {
    /// Checks the section itself: nonzero limits, distinct single-line names.
    ///
    /// # Errors
    /// The first unusable value, by name.
    pub fn validate(&self) -> Result<(), String> {
        if self.max_birth_bytes == 0
            || self.max_members == 0
            || self.max_name_bytes == 0
            || self.rebirth_requests_kept == 0
        {
            return Err("Sparkplug layout limits must be above zero".into());
        }
        if self.max_birth_bytes > MQTT_MAX_PACKET {
            return Err(format!(
                "Sparkplug max_birth_bytes exceeds the MQTT packet maximum {MQTT_MAX_PACKET}"
            ));
        }
        let keys = [
            &self.properties.unit,
            &self.properties.low,
            &self.properties.high,
            &self.properties.documentation,
        ];
        let m = &self.model;
        let names = [&m.thing, &m.kind, &m.member, &m.owner, &m.measure]
            .into_iter()
            .chain(keys);
        for name in names {
            if name.is_empty() || name.chars().any(char::is_control) {
                return Err(format!(
                    "Sparkplug layout name {name:?} must be nonempty, single-line"
                ));
            }
        }
        if keys.iter().collect::<BTreeSet<_>>().len() != keys.len() {
            return Err("Sparkplug engineering property names must be distinct".into());
        }
        if self.definition_prefix.contains(['+', '#', '\0'])
            || self.definition_prefix.chars().any(char::is_control)
        {
            return Err("Sparkplug definition prefix must be a literal name".into());
        }
        Ok(())
    }

    /// The shipped layout's section.
    pub fn shipped() -> Self {
        #[expect(
            clippy::expect_used,
            reason = "shipped layout validated by package tests"
        )]
        crate::layout::Layout::default()
            .sparkplug
            .expect("shipped layout has a sparkplug section")
    }

    /// Whether templates are on.
    pub fn templates(&self) -> bool {
        self.shape == Shape::Templates
    }
}

/// Why a context model cannot be published as templates.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TemplateError {
    /// A kind or member name that cannot be a Sparkplug name as it is.
    #[error("Sparkplug {what} name {name:?} refused: {cause}")]
    Name {
        /// `kind` or `member`.
        what: &'static str,
        /// The name (cut to 80 characters).
        name: String,
        /// Why.
        cause: &'static str,
    },
    /// More members on one kind than the layout allows.
    #[error("Sparkplug kind {kind:?} has {members} members; the layout allows {limit}")]
    TooManyMembers {
        /// The kind.
        kind: String,
        /// Its member count.
        members: usize,
        /// The limit.
        limit: u64,
    },
    /// A thing whose points name two kinds.
    #[error("Sparkplug device {device} has things of two kinds, {first:?} and {second:?}")]
    TwoKinds {
        /// The device.
        device: String,
        /// One kind.
        first: String,
        /// The other.
        second: String,
    },
    /// Two points on one thing with one measure.
    #[error("Sparkplug device {device} has two points measuring {member:?}")]
    TwoMembers {
        /// The device.
        device: String,
        /// The measure.
        member: String,
    },
    /// One measure with two datatypes on one kind.
    #[error("Sparkplug kind {kind:?} member {member:?} has two datatypes")]
    TypeConflict {
        /// The kind.
        kind: String,
        /// The member.
        member: String,
    },
    /// A birth larger than the broker accepts.
    #[error("Sparkplug {message} for kind {kind:?} is {bytes} bytes; the broker limit is {limit}")]
    BirthTooLarge {
        /// `NBIRTH` or `DBIRTH <device>`.
        message: String,
        /// The kind it carries (the largest one for NBIRTH).
        kind: String,
        /// Its size.
        bytes: usize,
        /// The limit.
        limit: u64,
    },
}

/// One engineering fact set of a member, from its point's mapping.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Engineering {
    /// Semantic role inherited from the active ontology.
    pub role: Option<String>,
    /// Unit code.
    pub unit: Option<String>,
    /// Unit display name.
    pub unit_name: Option<String>,
    /// Low limit, as text from the model.
    pub low: Option<String>,
    /// High limit, as text from the model.
    pub high: Option<String>,
    /// Meaning.
    pub meaning: Option<String>,
}

impl Engineering {
    /// The facts the host put on a point's mapping row.
    pub fn from_row(fields: &BTreeMap<String, String>) -> Self {
        use kyubi_context::engineering as row;
        let get = |key: &str| fields.get(key).cloned();
        Self {
            role: get(row::SEMANTIC_ROLE),
            unit: get(row::UNIT_CODE),
            unit_name: get(row::UNIT_NAME),
            low: get(row::RANGE_LOW),
            high: get(row::RANGE_HIGH),
            meaning: get(row::MEANING),
        }
    }

    /// Only what both sides agree on.
    fn agree(&self, other: &Self) -> Self {
        let pick = |a: &Option<String>, b: &Option<String>| if a == b { a.clone() } else { None };
        Self {
            role: pick(&self.role, &other.role),
            unit: pick(&self.unit, &other.unit),
            unit_name: pick(&self.unit_name, &other.unit_name),
            low: pick(&self.low, &other.low),
            high: pick(&self.high, &other.high),
            meaning: pick(&self.meaning, &other.meaning),
        }
    }
}

/// One member of a Template definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberDef {
    /// The datatype every thing of the kind publishes it with.
    pub datatype: DataType,
    /// The facts every thing of the kind agrees on.
    pub engineering: Engineering,
}

/// One Template definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KindDef {
    /// Digest of the members: a changed kind is a new version.
    pub version: String,
    /// Members by name.
    pub members: BTreeMap<String, MemberDef>,
}

/// One member of one instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceMember {
    /// The member name (the measure).
    pub name: String,
    /// This thing's own facts.
    pub engineering: Engineering,
}

/// One thing published as an instance on its device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instance {
    /// The kind (the definition's name).
    pub kind: String,
    /// The instance metric's name.
    pub name: String,
    /// The instance metric's alias.
    pub alias: u64,
    /// Its members by channel.
    pub members: BTreeMap<ChannelId, InstanceMember>,
}

/// The template model one birth announces.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Model {
    /// Definitions by kind.
    pub kinds: BTreeMap<String, KindDef>,
    /// Instances by device.
    pub instances: BTreeMap<String, Instance>,
    member_of: BTreeMap<ChannelId, String>,
}

impl Model {
    /// The device whose instance holds `channel`, and the member.
    pub fn member(&self, channel: &ChannelId) -> Option<(&Instance, &InstanceMember)> {
        let device = self.member_of.get(channel)?;
        let instance = self.instances.get(device)?;
        Some((instance, instance.members.get(channel)?))
    }

    /// Builds the model of `map` under `snapshot`, with each point's
    /// engineering facts from `facts`. A point with no thing, kind or measure
    /// stays a flat metric. Refuses names Sparkplug cannot
    /// carry as they are, too many members, and conflicting kinds or types.
    ///
    /// # Errors
    /// The first [`TemplateError`], naming the kind, member or device.
    pub fn build(
        layout: &TemplateLayout,
        map: &SparkplugMap,
        snapshot: &Snapshot,
        facts: &BTreeMap<ChannelId, Engineering>,
    ) -> Result<Self, TemplateError> {
        let b = &layout.model;
        let attr = |thing: &kyubi_context_contract::context_rows::Thing, name: &str| {
            thing.fields.get(name).cloned().flatten()
        };
        let things: BTreeMap<&str, String> = snapshot
            .things
            .iter()
            .filter(|t| t.entity == b.thing)
            .filter_map(|t| Some((t.id.as_str(), attr(t, &b.kind)?)))
            .collect();
        let members: BTreeMap<&str, &kyubi_context_contract::context_rows::Thing> = snapshot
            .things
            .iter()
            .filter(|t| t.entity == b.member)
            .map(|t| (t.id.as_str(), t))
            .collect();
        // device -> (kind, members)
        let mut devices: BTreeMap<String, (String, BTreeMap<ChannelId, InstanceMember>)> =
            BTreeMap::new();
        let mut defs: BTreeMap<String, BTreeMap<String, MemberDef>> = BTreeMap::new();
        let mut aliases = 0u64;
        for (channel, def) in map.metrics() {
            aliases = aliases.max(def.alias());
            let Some(point) = members.get(channel.to_string().as_str()) else {
                continue;
            };
            let (Some(owner), Some(measure)) = (attr(point, &b.owner), attr(point, &b.measure))
            else {
                continue;
            };
            let Some(kind) = things.get(owner.as_str()) else {
                continue;
            };
            check_name(layout, "kind", kind)?;
            check_name(layout, "member", &measure)?;
            let engineering = facts.get(&channel).cloned().unwrap_or_default();
            let entry = devices
                .entry(def.device().to_owned())
                .or_insert_with(|| (kind.clone(), BTreeMap::new()));
            if &entry.0 != kind {
                return Err(TemplateError::TwoKinds {
                    device: def.device().to_owned(),
                    first: entry.0.clone(),
                    second: kind.clone(),
                });
            }
            if entry.1.values().any(|m| m.name == measure) {
                return Err(TemplateError::TwoMembers {
                    device: def.device().to_owned(),
                    member: measure,
                });
            }
            let datatype = DataType::of(def.encoding());
            let kind_members = defs.entry(kind.clone()).or_default();
            match kind_members.get_mut(&measure) {
                Some(m) if m.datatype != datatype => {
                    return Err(TemplateError::TypeConflict {
                        kind: kind.clone(),
                        member: measure,
                    });
                }
                Some(m) => m.engineering = m.engineering.agree(&engineering),
                None => {
                    kind_members.insert(
                        measure.clone(),
                        MemberDef {
                            datatype,
                            engineering: engineering.clone(),
                        },
                    );
                }
            }
            if kind_members.len() as u64 > layout.max_members {
                return Err(TemplateError::TooManyMembers {
                    kind: kind.clone(),
                    members: kind_members.len(),
                    limit: layout.max_members,
                });
            }
            entry.1.insert(
                channel,
                InstanceMember {
                    name: measure,
                    engineering,
                },
            );
        }
        let kinds = defs
            .into_iter()
            .map(|(kind, members)| {
                let version = version(&members);
                (kind, KindDef { version, members })
            })
            .collect();
        let mut member_of = BTreeMap::new();
        let instances = devices
            .into_iter()
            .zip(aliases + 1..)
            .map(|((device, (kind, members)), alias)| {
                member_of.extend(members.keys().map(|c| (*c, device.clone())));
                let name = kind.clone();
                (
                    device,
                    Instance {
                        kind,
                        name,
                        alias,
                        members,
                    },
                )
            })
            .collect();
        Ok(Self {
            kinds,
            instances,
            member_of,
        })
    }
}

fn check_name(
    layout: &TemplateLayout,
    what: &'static str,
    name: &str,
) -> Result<(), TemplateError> {
    let refuse = |cause| TemplateError::Name {
        what,
        name: name.chars().take(80).collect(),
        cause,
    };
    if name.contains(['/', '+', '#', '\0']) || name.chars().any(char::is_control) {
        return Err(refuse("holds '/', '+', '#' or a control character"));
    }
    if name.len() as u64 > layout.max_name_bytes {
        return Err(refuse("longer than the layout's name limit"));
    }
    if suggest_segment(name).is_none() {
        return Err(refuse("cannot be folded to a name"));
    }
    Ok(())
}

fn version(members: &BTreeMap<String, MemberDef>) -> String {
    let mut digest = Sha256::new();
    for (name, m) in members {
        digest.update((name.len() as u64).to_le_bytes());
        digest.update(name.as_bytes());
        digest.update(m.datatype.code().to_le_bytes());
        if let Some(role) = &m.engineering.role {
            digest.update((role.len() as u64).to_le_bytes());
            digest.update(role.as_bytes());
        }
    }
    kyubi_fs::hex::encode(&digest.finalize()[..8])
}

#[cfg(test)]
mod meaning_tests {
    use super::*;
    #[test]
    fn changing_ontology_role_changes_the_udt_definition_version() {
        let mut fields = BTreeMap::from([(
            kyubi_context::engineering::SEMANTIC_ROLE.into(),
            "measure".into(),
        )]);
        let definition = |fields: &BTreeMap<String, String>| {
            let engineering = Engineering::from_row(fields);
            version(&BTreeMap::from([(
                "level".into(),
                MemberDef {
                    datatype: DataType::Double,
                    engineering,
                },
            )]))
        };
        let measured = definition(&fields);
        fields.insert(
            kyubi_context::engineering::SEMANTIC_ROLE.into(),
            "setpoint".into(),
        );
        assert_ne!(measured, definition(&fields));
    }
}
