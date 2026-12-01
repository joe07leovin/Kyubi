//! The template model of a metrics output (hole 60, B8 and B9): a context set's kinds as
//! template definitions and its things as instances of them, built by the CLR from the sealed set
//! under a metrics profile's `[templates]` section (context/formats). Which context types and
//! attributes hold a thing, its kind, a member and its measure, which mapping facts give a
//! member's engineering properties and what each property is called are the profile's data, never
//! a word in an output's code. The form also carries, per point, the birth metric of a point with
//! no record yet (no value under its datatype, bad quality from the profile's quality language,
//! unit, mapping version and point identity), in either shape. An output's session converts the
//! form to its codec; it never opens the set, never reads a thing's fields and builds no property.
use std::collections::{BTreeMap, BTreeSet};

use kyubi_context_contract::context_rows::{Snapshot, Thing};
use kyubi_core::{PayloadEncoding, QualityClass};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{
    Cell, ColumnType, Compiled, Family, Formats, Metric, MetricRules, Property, kind_type,
};
use crate::Error;

/// Which context types and attributes the template model reads. Every name is data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateBinding {
    /// The context type of a thing (an instance).
    pub thing: String,
    /// The thing's attribute naming its kind (the template).
    pub kind: String,
    /// The context type of a member (one mapped point); its id is the point id.
    pub member: String,
    /// The member's attribute referencing its thing.
    pub owner: String,
    /// The member's attribute naming its measure (the template member name).
    pub measure: String,
}

/// Which mapping fact (a field of the point's mapping row, by name) each engineering fact of a
/// member is read from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateFacts {
    /// The semantic role (its value is also part of the definition's version).
    pub role: String,
    /// The unit's code.
    pub unit: String,
    /// The unit's display name, shown before its code when the two differ.
    pub unit_name: String,
    /// The low limit (a number as text).
    pub low: String,
    /// The high limit (a number as text).
    pub high: String,
    /// The meaning.
    pub documentation: String,
}

/// The property each engineering fact of a member is published as.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateProperties {
    /// The semantic role's property; none: the role is not published (it still versions the
    /// definition).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub semantic_role: Option<String>,
    pub unit: String,
    pub low: String,
    pub high: String,
    pub documentation: String,
}

/// The properties of the birth metric of a point with no record yet, besides its quality.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnrecordedProperties {
    /// The point's unit.
    pub unit: String,
    /// The mapping bundle's version.
    pub mapping_version: String,
    /// The point's identity (written when the output's installed context joins by it).
    pub point_identity: String,
}

/// A metrics profile's `[templates]` section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateRules {
    /// Metric-name prefix of a template definition.
    pub definition_prefix: String,
    /// Most members one kind may have.
    pub max_members: u64,
    /// Longest kind or member name (bytes).
    pub max_name_bytes: u64,
    /// Where the model's facts live.
    pub model: TemplateBinding,
    /// Which mapping fact each engineering fact comes from.
    pub facts: TemplateFacts,
    /// The property each engineering fact is published as.
    pub properties: TemplateProperties,
    /// The properties of a point with no record yet.
    pub unrecorded: UnrecordedProperties,
}

/// Why a context model cannot be published as templates.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TemplateRefused {
    /// A kind or member name that cannot be a Sparkplug name as it is.
    #[error("Sparkplug {what} name {name:?} refused: {cause}")]
    Name {
        /// `kind` or `member`.
        what: &'static str,
        /// The name (cut to 80 characters).
        name: String,
        cause: &'static str,
    },
    /// More members on one kind than the format allows.
    #[error("Sparkplug kind {kind:?} has {members} members; the layout allows {limit}")]
    TooManyMembers {
        kind: String,
        members: usize,
        limit: u64,
    },
    /// A thing whose points name two kinds.
    #[error("Sparkplug device {device} has things of two kinds, {first:?} and {second:?}")]
    TwoKinds {
        device: String,
        first: String,
        second: String,
    },
    /// Two points on one thing with one measure.
    #[error("Sparkplug device {device} has two points measuring {member:?}")]
    TwoMembers {
        device: String,
        /// The measure.
        member: String,
    },
    /// One measure with two datatypes on one kind.
    #[error("Sparkplug kind {kind:?} member {member:?} has two datatypes")]
    TypeConflict { kind: String, member: String },
    /// A point of a value kind the format names no datatype for.
    #[error("point {point} is of kind {kind}, which the format names no datatype for")]
    Datatype { point: String, kind: &'static str },
}

/// One point an output publishes, as the template model reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplatePoint {
    /// Its point id (the id of its member thing in a context set).
    pub id: String,
    /// The device it is published on.
    pub device: String,
    /// The alias its session gave it.
    pub alias: u64,
    /// How its payload is encoded: the value kind it is announced with.
    pub encoding: PayloadEncoding,
    /// Its unit, if mapped.
    pub unit: Option<String>,
    /// Its mapping row's fields (the engineering facts are read from those the profile names).
    pub facts: BTreeMap<String, String>,
}

/// The points an output publishes, in its session's alias order, and what their birth metrics
/// carry.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TemplatePoints {
    pub points: Vec<TemplatePoint>,
    /// The mapping bundle's version, if known.
    pub mapping_version: Option<u32>,
    /// Whether a point's birth metric with no record yet carries its identity (the output's
    /// installed context joins by it).
    pub identified: bool,
}

/// One member of a kind or of an instance: its name, the datatype name every thing of the kind
/// publishes it with, and its engineering properties.
#[derive(Debug, Clone, PartialEq)]
pub struct TemplateMember {
    name: String,
    datatype: String,
    properties: Vec<Property>,
}

impl TemplateMember {
    /// The member name (the measure).
    pub fn name(&self) -> &str {
        &self.name
    }
    /// The codec's datatype name (from the profile's `[metrics.datatypes]`).
    pub fn datatype(&self) -> &str {
        &self.datatype
    }
    /// The engineering properties: a definition's, those every thing of the kind agrees on; an
    /// instance member's, its own point's.
    pub fn properties(&self) -> &[Property] {
        &self.properties
    }
}

/// One kind: its definition's metric name, version and members by name.
#[derive(Debug, Clone, PartialEq)]
pub struct TemplateKind {
    definition: String,
    version: String,
    members: BTreeMap<String, TemplateMember>,
}

impl TemplateKind {
    /// The definition's metric name (the profile's prefix, then the kind).
    pub fn definition(&self) -> &str {
        &self.definition
    }
    /// A digest of the members: a changed kind is a new version.
    pub fn version(&self) -> &str {
        &self.version
    }
    pub fn members(&self) -> &BTreeMap<String, TemplateMember> {
        &self.members
    }
}

/// One thing published as an instance of its kind on its device.
#[derive(Debug, Clone, PartialEq)]
pub struct TemplateInstance {
    kind: String,
    name: String,
    alias: u64,
    version: String,
    members: BTreeMap<String, TemplateMember>,
}

impl TemplateInstance {
    /// The kind (the definition it references).
    pub fn kind(&self) -> &str {
        &self.kind
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    /// Its alias: after every point's.
    pub fn alias(&self) -> u64 {
        self.alias
    }
    /// The version of the definition it references.
    pub fn version(&self) -> &str {
        &self.version
    }
    /// Its members by point id.
    pub fn members(&self) -> &BTreeMap<String, TemplateMember> {
        &self.members
    }
}

/// The template model one birth announces, and each point's birth metric with no record yet.
/// Built only by the writer ([`crate::writer::Writer::templates`]).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TemplateModel {
    kinds: BTreeMap<String, TemplateKind>,
    instances: BTreeMap<String, TemplateInstance>,
    member_of: BTreeMap<String, String>,
    unrecorded: BTreeMap<String, Metric>,
}

impl TemplateModel {
    /// The kinds by name.
    pub fn kinds(&self) -> &BTreeMap<String, TemplateKind> {
        &self.kinds
    }
    /// The instances by device.
    pub fn instances(&self) -> &BTreeMap<String, TemplateInstance> {
        &self.instances
    }
    /// The instance holding point `id`, and the member.
    pub fn member(&self, id: &str) -> Option<(&TemplateInstance, &TemplateMember)> {
        let instance = self.instances.get(self.member_of.get(id)?)?;
        Some((instance, instance.members.get(id)?))
    }
    /// The birth metric of point `id` while it has no record: no value under its datatype, bad
    /// quality, its unit, the mapping version and (when identified) its identity.
    pub fn unrecorded(&self, id: &str) -> Option<&Metric> {
        self.unrecorded.get(id)
    }
}

/// What the writer makes of one context set: its template model, or why the model is refused (the
/// set is still delivered; the output keeps the model it announced).
pub type TemplateOutcome = Result<TemplateModel, TemplateRefused>;

/// The value kind a payload encoding is announced with.
fn encoding_kind(encoding: PayloadEncoding) -> &'static str {
    use PayloadEncoding as E;
    match encoding {
        E::F32Be => "f32",
        E::F64Be => "f64",
        E::I8 => "i8",
        E::U8 => "u8",
        E::I16Be => "i16",
        E::U16Be => "u16",
        E::I32Be => "i32",
        E::U32Be => "u32",
        E::I64Be => "i64",
        E::U64Be => "u64",
        E::Bool => "bool",
        E::Utf8 => "text",
        E::Json => "json",
        E::Bytes => "bytes",
    }
}

/// The kinds the template properties carry: text (names, units, meaning, identity), f64 (limits)
/// and u32 (the mapping version).
const PROPERTY_KINDS: [&str; 3] = ["text", "f64", "u32"];

/// Checks a `[templates]` section when its profile loads: a metrics profile's, nonzero limits,
/// nonempty single-line names, distinct property names, a literal definition prefix, the kinds
/// its properties carry named and carried by the codec's properties, and a code for every
/// datatype (what a definition's version covers).
pub(super) fn validate(
    rules: &TemplateRules,
    family: Family,
    metrics: Option<&MetricRules>,
    formats: &Formats,
) -> Result<(), Error> {
    let Some(sp) = metrics.filter(|_| family == Family::Metrics) else {
        return Err(Error::Document("only a metrics profile writes templates"));
    };
    if rules.max_members == 0 || rules.max_name_bytes == 0 {
        return Err(Error::Document("template limits must be above zero"));
    }
    let (m, f, p, u) = (
        &rules.model,
        &rules.facts,
        &rules.properties,
        &rules.unrecorded,
    );
    let engineering: Vec<&String> = [&p.unit, &p.low, &p.high, &p.documentation]
        .into_iter()
        .chain(&p.semantic_role)
        .collect();
    let unrecorded = [&u.unit, &u.mapping_version, &u.point_identity];
    let names = [&m.thing, &m.kind, &m.member, &m.owner, &m.measure]
        .into_iter()
        .chain([
            &f.role,
            &f.unit,
            &f.unit_name,
            &f.low,
            &f.high,
            &f.documentation,
        ])
        .chain(engineering.iter().copied())
        .chain(unrecorded);
    for name in names {
        if name.is_empty() || name.chars().any(char::is_control) {
            return Err(Error::Document(
                "a template name must be nonempty and single-line",
            ));
        }
    }
    if engineering.iter().collect::<BTreeSet<_>>().len() != engineering.len()
        || unrecorded.iter().collect::<BTreeSet<_>>().len() != unrecorded.len()
    {
        return Err(Error::Document("template property names must be distinct"));
    }
    if rules.definition_prefix.contains(['+', '#', '\0'])
        || rules.definition_prefix.chars().any(char::is_control)
    {
        return Err(Error::Document(
            "a template definition prefix must be a literal name",
        ));
    }
    for kind in PROPERTY_KINDS {
        if !sp.datatypes.contains_key(kind) || !formats.property_kinds.contains(kind) {
            return Err(Error::Document(
                "a template property carries a kind the format or the codec's properties do not",
            ));
        }
    }
    if sp
        .datatypes
        .values()
        .any(|name| !formats.codes.contains_key(name))
    {
        return Err(Error::Document(
            "a template datatype has no code in the codec",
        ));
    }
    Ok(())
}

/// What a templates profile writes from: its metric rules, its template rules and its quality
/// table.
struct Rules<'a> {
    sp: &'a MetricRules,
    rules: &'a TemplateRules,
    profile: &'a Compiled,
}

impl<'a> Rules<'a> {
    fn of(profile: &'a Compiled) -> Result<Self, Error> {
        match (&profile.profile.metrics, &profile.profile.templates) {
            (Some(sp), Some(rules)) => Ok(Self { sp, rules, profile }),
            _ => Err(Error::Document("the format writes no templates")),
        }
    }

    /// The datatype name the profile writes `kind` as (checked present at load for the kinds
    /// the properties carry).
    fn datatype(&self, kind: &'static str, point: &str) -> Result<String, TemplateRefused> {
        self.sp
            .datatypes
            .get(kind)
            .cloned()
            .ok_or_else(|| TemplateRefused::Datatype {
                point: point.to_owned(),
                kind,
            })
    }

    /// A property of kind `kind` holding `value`.
    fn property(
        &self,
        name: &str,
        kind: &'static str,
        value: Cell,
    ) -> Result<Property, TemplateRefused> {
        Ok(Property {
            name: name.to_owned(),
            datatype: self.datatype(kind, name)?,
            value,
        })
    }

    /// The engineering properties `facts` give, each only when known.
    fn engineering(
        &self,
        facts: &BTreeMap<String, String>,
    ) -> Result<Vec<Property>, TemplateRefused> {
        let (f, p) = (&self.rules.facts, &self.rules.properties);
        let get = |name: &str| facts.get(name);
        let number = |name: &str| {
            get(name)
                .and_then(|t| t.trim().parse::<f64>().ok())
                .filter(|v| v.is_finite())
        };
        let unit = match (get(&f.unit_name), get(&f.unit)) {
            (Some(name), Some(code)) if name != code => Some(format!("{name} ({code})")),
            (name, code) => name.or(code).cloned(),
        };
        let mut out = Vec::new();
        if let (Some(key), Some(role)) = (&p.semantic_role, get(&f.role)) {
            out.push(self.property(key, "text", Cell::Text(role.clone()))?);
        }
        if let Some(unit) = unit {
            out.push(self.property(&p.unit, "text", Cell::Text(unit))?);
        }
        if let Some(low) = number(&f.low) {
            out.push(self.property(&p.low, "f64", Cell::F64(low))?);
        }
        if let Some(high) = number(&f.high) {
            out.push(self.property(&p.high, "f64", Cell::F64(high))?);
        }
        if let Some(meaning) = get(&f.documentation) {
            out.push(self.property(&p.documentation, "text", Cell::Text(meaning.clone()))?);
        }
        Ok(out)
    }

    /// The facts the profile reads of a mapping row, and no other field.
    fn named(&self, facts: &BTreeMap<String, String>) -> BTreeMap<String, String> {
        let f = &self.rules.facts;
        [
            &f.role,
            &f.unit,
            &f.unit_name,
            &f.low,
            &f.high,
            &f.documentation,
        ]
        .into_iter()
        .filter_map(|name| Some((name.clone(), facts.get(name)?.clone())))
        .collect()
    }

    /// The birth metric of `point` while it has no record.
    fn unrecorded(
        &self,
        points: &TemplatePoints,
        point: &TemplatePoint,
    ) -> Result<Metric, TemplateRefused> {
        let kind = encoding_kind(point.encoding);
        let u = &self.rules.unrecorded;
        let mut properties = Vec::with_capacity(4);
        if let Some(quality) = &self.profile.quality {
            properties.push(Property {
                name: quality.property.clone(),
                datatype: self.sp.int32.clone(),
                value: quality
                    .codes
                    .get(&QualityClass::Bad.code())
                    .map_or(Cell::Null(ColumnType::I32), |c| Cell::I32(*c)),
            });
        }
        properties.push(
            self.property(
                &u.unit,
                "text",
                point
                    .unit
                    .clone()
                    .map_or(Cell::Null(ColumnType::Text), Cell::Text),
            )?,
        );
        properties.push(
            self.property(
                &u.mapping_version,
                "u32",
                points
                    .mapping_version
                    .map_or(Cell::Null(ColumnType::U32), Cell::U32),
            )?,
        );
        if points.identified {
            properties.push(self.property(
                &u.point_identity,
                "text",
                Cell::Text(point.id.clone()),
            )?);
        }
        Ok(Metric {
            name: point.id.clone(),
            datatype: Some(self.datatype(kind, &point.id)?),
            value: Cell::Null(kind_type(kind)),
            timestamp_ms: None,
            alias: None,
            is_null: true,
            properties,
        })
    }

    /// A definition's version: a digest of its members' names, datatypes (by the codec's code)
    /// and roles.
    fn version(&self, members: &BTreeMap<String, (String, BTreeMap<String, String>)>) -> String {
        let mut digest = Sha256::new();
        for (name, (datatype, facts)) in members {
            digest.update((name.len() as u64).to_le_bytes());
            digest.update(name.as_bytes());
            let code = self
                .profile
                .codes
                .get(datatype)
                .copied()
                .unwrap_or_default();
            digest.update(code.to_le_bytes());
            if let Some(role) = facts.get(&self.rules.facts.role) {
                digest.update((role.len() as u64).to_le_bytes());
                digest.update(role.as_bytes());
            }
        }
        kyubi_fs::hex::encode(&digest.finalize()[..8])
    }

    fn check_name(&self, what: &'static str, name: &str) -> Result<(), TemplateRefused> {
        let refuse = |cause| TemplateRefused::Name {
            what,
            name: name.chars().take(80).collect(),
            cause,
        };
        if name.contains(['/', '+', '#', '\0']) || name.chars().any(char::is_control) {
            return Err(refuse("holds '/', '+', '#' or a control character"));
        }
        if name.len() as u64 > self.rules.max_name_bytes {
            return Err(refuse("longer than the layout's name limit"));
        }
        if kyubi_context::mapping_suggest::suggest_segment(name).is_none() {
            return Err(refuse("cannot be folded to a name"));
        }
        Ok(())
    }
}

/// Facts both sides agree on: a fact one has and the other has otherwise, or not at all, is
/// dropped.
fn agree(a: &BTreeMap<String, String>, b: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    a.iter()
        .filter(|(k, v)| b.get(*k) == Some(*v))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

/// The template model of `snapshot` (none: only each point's birth metric with no record yet)
/// for `points` under `profile`'s `[templates]`. A point with no thing, kind or measure stays a
/// metric of its own. Refuses names a Sparkplug name cannot carry as they are, too many members,
/// and conflicting kinds or types.
///
/// # Errors
/// The profile writes no templates.
pub(crate) fn build(
    profile: &Compiled,
    snapshot: Option<&Snapshot>,
    points: &TemplatePoints,
) -> Result<TemplateOutcome, Error> {
    let r = Rules::of(profile)?;
    Ok(model(&r, snapshot, points))
}

/// One kind's members while the model is built: datatype and the facts every thing agrees on.
type Members = BTreeMap<String, (String, BTreeMap<String, String>)>;

fn model(r: &Rules<'_>, snapshot: Option<&Snapshot>, points: &TemplatePoints) -> TemplateOutcome {
    let unrecorded = points
        .points
        .iter()
        .map(|p| Ok((p.id.clone(), r.unrecorded(points, p)?)))
        .collect::<Result<BTreeMap<_, _>, TemplateRefused>>()?;
    let Some(snapshot) = snapshot else {
        return Ok(TemplateModel {
            unrecorded,
            ..TemplateModel::default()
        });
    };
    let b = &r.rules.model;
    let attr = |thing: &Thing, name: &str| thing.fields.get(name).cloned().flatten();
    let things: BTreeMap<&str, String> = snapshot
        .things
        .iter()
        .filter(|t| t.entity == b.thing)
        .filter_map(|t| Some((t.id.as_str(), attr(t, &b.kind)?)))
        .collect();
    let members: BTreeMap<&str, &Thing> = snapshot
        .things
        .iter()
        .filter(|t| t.entity == b.member)
        .map(|t| (t.id.as_str(), t))
        .collect();
    // device -> (kind, its measures, its members by point: measure and own facts)
    type Device = (
        String,
        BTreeSet<String>,
        BTreeMap<String, (String, BTreeMap<String, String>)>,
    );
    let mut devices: BTreeMap<String, Device> = BTreeMap::new();
    let mut defs: BTreeMap<String, Members> = BTreeMap::new();
    let mut aliases = 0u64;
    for p in &points.points {
        aliases = aliases.max(p.alias);
        let Some(point) = members.get(p.id.as_str()) else {
            continue;
        };
        let (Some(owner), Some(measure)) = (attr(point, &b.owner), attr(point, &b.measure)) else {
            continue;
        };
        let Some(kind) = things.get(owner.as_str()) else {
            continue;
        };
        r.check_name("kind", kind)?;
        r.check_name("member", &measure)?;
        let facts = r.named(&p.facts);
        let entry = devices
            .entry(p.device.clone())
            .or_insert_with(|| (kind.clone(), BTreeSet::new(), BTreeMap::new()));
        if &entry.0 != kind {
            return Err(TemplateRefused::TwoKinds {
                device: p.device.clone(),
                first: entry.0.clone(),
                second: kind.clone(),
            });
        }
        if entry.1.contains(&measure) {
            return Err(TemplateRefused::TwoMembers {
                device: p.device.clone(),
                member: measure,
            });
        }
        let datatype = r.datatype(encoding_kind(p.encoding), &p.id)?;
        let kind_members = defs.entry(kind.clone()).or_default();
        match kind_members.get_mut(&measure) {
            Some(m) if m.0 != datatype => {
                return Err(TemplateRefused::TypeConflict {
                    kind: kind.clone(),
                    member: measure,
                });
            }
            Some(m) => m.1 = agree(&m.1, &facts),
            None => {
                kind_members.insert(measure.clone(), (datatype, facts.clone()));
            }
        }
        if kind_members.len() as u64 > r.rules.max_members {
            return Err(TemplateRefused::TooManyMembers {
                kind: kind.clone(),
                members: kind_members.len(),
                limit: r.rules.max_members,
            });
        }
        entry.1.insert(measure.clone());
        entry.2.insert(p.id.clone(), (measure, facts));
    }
    let mut kinds = BTreeMap::new();
    for (kind, members) in defs {
        let version = r.version(&members);
        let members = members
            .into_iter()
            .map(|(name, (datatype, facts))| {
                Ok((
                    name.clone(),
                    TemplateMember {
                        properties: r.engineering(&facts)?,
                        name,
                        datatype,
                    },
                ))
            })
            .collect::<Result<_, TemplateRefused>>()?;
        kinds.insert(
            kind.clone(),
            TemplateKind {
                definition: format!("{}{kind}", r.rules.definition_prefix),
                version,
                members,
            },
        );
    }
    let mut member_of = BTreeMap::new();
    let mut instances = BTreeMap::new();
    for ((device, (kind, _, members)), alias) in devices.into_iter().zip(aliases + 1..) {
        let def = kinds.get(&kind);
        let members = members
            .into_iter()
            .map(|(point, (measure, facts))| {
                member_of.insert(point.clone(), device.clone());
                let datatype = def
                    .and_then(|d| d.members.get(&measure))
                    .map(|m| m.datatype.clone())
                    .unwrap_or_default();
                Ok((
                    point,
                    TemplateMember {
                        properties: r.engineering(&facts)?,
                        name: measure,
                        datatype,
                    },
                ))
            })
            .collect::<Result<_, TemplateRefused>>()?;
        instances.insert(
            device,
            TemplateInstance {
                version: def.map(|d| d.version.clone()).unwrap_or_default(),
                name: kind.clone(),
                kind,
                alias,
                members,
            },
        );
    }
    Ok(TemplateModel {
        kinds,
        instances,
        member_of,
        unrecorded,
    })
}
