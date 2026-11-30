//! Bounded, reviewed layouts map neutral record fields to destination-owned names.
#![allow(missing_docs)]
use crate::{Error, Row};
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    /// The site's signed name; the box's site id when no name was signed.
    Site,
    /// The box's site id, sealed with the record.
    Box,
    RecordKind,
    SourceTime,
    ObservedTime,
    Device,
    Point,
    PointIdentity,
    /// The number of the meaning the reading measures; its label is in the labels table.
    MeasureConcept,
    /// The measure's label, written in the reading only when the output keeps no labels table.
    MeasureLabel,
    /// The step that supplied that label, likewise.
    MeasureLabelSource,
    Encoding,
    SignedValue,
    UnsignedValue,
    FloatingValue,
    BooleanValue,
    TextValue,
    Value,
    Quality,
    NativeStatus,
    Unit,
    EvidenceLog,
    EvidencePosition,
    Evidence,
    LogName,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Type {
    Signed,
    Unsigned,
    Float,
    Boolean,
    Text,
    Timestamp,
}
impl Type {
    fn key(self) -> &'static str {
        match self {
            Self::Signed => "signed",
            Self::Unsigned => "unsigned",
            Self::Float => "float",
            Self::Boolean => "boolean",
            Self::Text => "text",
            Self::Timestamp => "timestamp",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    Seconds,
    Milliseconds,
    Microseconds,
    Nanoseconds,
}
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Column {
    pub lookup: Option<crate::site_mapping::Lookup>,
    pub lookup_source: Option<Field>,
    pub name: String,
    pub field: Field,
    #[serde(rename = "type")]
    pub data_type: Type,
    pub sql_type: Option<String>,
    pub unit: Option<Unit>,
    #[serde(default)]
    pub json_scope: String,
    #[serde(default)]
    pub json_text: bool,
    pub influx_name: Option<String>,
    #[serde(default)]
    pub tag: bool,
    /// Added after readings tables were first made: a table made before gains it (nullable;
    /// rows already there keep it empty) where the SQL profile can add a column.
    #[serde(default)]
    pub added: bool,
    pub point: Option<String>,
}
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Influx {
    pub measurement: String,
    pub evidence_measurement: String,
    pub evidence_field: String,
    pub time: Field,
    pub fallback_time: Field,
}
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    /// Default normalized table derivation from the captured schema.
    pub derive: Option<crate::derive::Derivation>,
    /// Type joined by reading identities.
    pub context_root: Option<String>,
    /// Evidence and reading tables already exist; execute no creation statements.
    #[serde(default)]
    pub existing: bool,
    pub table: String,
    pub column: Vec<Column>,
    #[serde(default)]
    pub json_metadata: BTreeMap<String, Field>,
    pub influx: Influx,
    #[serde(default)]
    pub context: Vec<crate::context_layout::Table>,
    /// Current tables derived from the captured schema (never read from a layout file).
    #[serde(skip)]
    pub current: Vec<crate::current::CurrentTable>,
    /// History identity tables by entity (a signed contract's `<entity>.ids`): each gives that
    /// entity's history table real FOREIGN KEY constraints. Never read from a layout file.
    #[serde(skip)]
    pub identities: BTreeMap<String, String>,
}
fn invalid(message: impl Into<String>) -> Error {
    Error::Detail(format!("Layout: {}", message.into()))
}
impl Layout {
    pub fn parse(text: &str) -> Result<Self, Error> {
        let layout: Self = toml::from_str(text).map_err(|e| invalid(e.to_string()))?;
        if !layout.json_metadata.values().any(|f| *f == Field::Evidence) {
            return Err(invalid("JSON output must retain sealed evidence metadata"));
        }
        let mut names = BTreeSet::new();
        let mut json_names = BTreeSet::new();
        let mut influx_names = BTreeSet::new();
        for c in &layout.column {
            if let Some(lookup) = &c.lookup {
                lookup.validate()?;
            }
            crate::table(&c.name)
                .map_err(|_| invalid(format!("invalid column identifier {}", c.name)))?;
            if !names.insert(&c.name) {
                return Err(invalid(format!("duplicate column {}", c.name)));
            }
            if !json_names.insert((&c.json_scope, &c.name)) {
                return Err(invalid("duplicate JSON field"));
            }
            if c.json_scope.is_empty()
                && layout
                    .column
                    .iter()
                    .any(|other| !other.json_scope.is_empty() && other.json_scope == c.name)
            {
                return Err(invalid("JSON column shadows a scope"));
            }
            if let Some(alias) = &c.influx_name {
                crate::table(alias).map_err(|_| invalid("invalid Influx name"))?;
            }
            if !influx_names.insert(c.influx_name.as_ref().unwrap_or(&c.name)) {
                return Err(invalid("duplicate Influx name"));
            }
            if !c.json_scope.is_empty() && layout.json_metadata.contains_key(&c.json_scope) {
                return Err(invalid("JSON metadata shadows a column scope"));
            }
            if c.json_scope.is_empty() && layout.json_metadata.contains_key(&c.name) {
                return Err(invalid("JSON metadata shadows a column"));
            }
            if c.unit.is_some() != matches!(c.field, Field::SourceTime | Field::ObservedTime) {
                return Err(invalid(format!(
                    "{} needs a time unit only for a clock field",
                    c.name
                )));
            }
            if c.data_type == Type::Timestamp && c.unit != Some(Unit::Milliseconds) {
                return Err(invalid("timestamp requires the neutral milliseconds unit"));
            }
            let compatible = match c.field {
                Field::SourceTime | Field::ObservedTime => {
                    matches!(c.data_type, Type::Signed | Type::Timestamp)
                }
                Field::RecordKind | Field::Quality | Field::NativeStatus | Field::SignedValue => {
                    c.data_type == Type::Signed
                }
                Field::EvidencePosition | Field::UnsignedValue | Field::MeasureConcept => {
                    c.data_type == Type::Unsigned
                }
                Field::FloatingValue => c.data_type == Type::Float,
                Field::BooleanValue => c.data_type == Type::Boolean,
                Field::Value => true,
                _ => c.data_type == Type::Text,
            };
            if !compatible {
                return Err(invalid(format!("{} has incompatible field/type", c.name)));
            }
        }
        for field in [Field::EvidenceLog, Field::EvidencePosition] {
            if layout
                .column
                .iter()
                .filter(|c| c.field == field && c.point.is_none())
                .count()
                != 1
                || layout.column.iter().filter(|c| c.field == field).count() != 1
            {
                return Err(invalid(
                    "requires exactly one unconditional evidence log and position column",
                ));
            }
        }
        if !matches!(layout.influx.time, Field::SourceTime | Field::ObservedTime)
            || !matches!(
                layout.influx.fallback_time,
                Field::SourceTime | Field::ObservedTime
            )
        {
            return Err(invalid("Influx timestamp must select recorded clocks"));
        }
        for name in [
            &layout.influx.measurement,
            &layout.influx.evidence_measurement,
            &layout.influx.evidence_field,
        ] {
            crate::table(name).map_err(|_| invalid("invalid Influx identifier"))?;
        }
        crate::context_layout::validate(&layout)?;
        Ok(layout)
    }
    pub fn selected(
        settings: &kyubi_adapter_contract::connection_setup::SetupDraft,
    ) -> Result<Self, Error> {
        Self::read_selected(settings, kyubi_sink_process::data::toml)
    }

    /// Read this connection's layout using the pins from its verified launch.
    pub fn selected_from_launch(
        settings: &kyubi_adapter_contract::connection_setup::SetupDraft,
        pins: &BTreeMap<std::ffi::OsString, std::ffi::OsString>,
    ) -> Result<Self, Error> {
        let envelope = pins
            .get(std::ffi::OsStr::new(kyubi_sink_process::data::ENV))
            .map(|v| {
                v.to_str()
                    .ok_or_else(|| invalid("package data envelope must be UTF-8"))
            })
            .transpose()?;
        Self::read_selected(settings, |key, default| {
            let text = kyubi_sink_process::data::selected(envelope, key, default)?;
            toml::from_str(&text).map_err(|e: toml::de::Error| {
                format!("Package data {key}: invalid TOML at {:?}", e.span())
            })
        })
    }

    fn read_selected(
        settings: &kyubi_adapter_contract::connection_setup::SetupDraft,
        read: impl Fn(&str, &str) -> Result<toml::Value, String>,
    ) -> Result<Self, Error> {
        let policy = read("layout-policy.toml", include_str!("../layouts/policy.toml"))
            .map_err(crate::failure)?;
        let selection = settings
            .values
            .get("layout")
            .ok_or_else(|| invalid("selection is missing"))?;
        let default = if Some(selection.as_str())
            == policy.get("shipped").and_then(toml::Value::as_str)
        {
            include_str!("../layouts/default.toml")
        } else if Some(selection.as_str()) == policy.get("context").and_then(toml::Value::as_str) {
            include_str!("../layouts/context.toml")
        } else {
            ""
        };
        // A non-default selection is a logical reviewed package data key, never an unreviewed path.
        let key = if default.is_empty() {
            selection.as_str()
        } else {
            "layout.toml"
        };
        let layout = read(key, default).map_err(invalid)?;
        let text = toml::to_string(&layout).map_err(|e| invalid(e.to_string()))?;
        if text.len()
            > policy
                .get("bytes")
                .and_then(toml::Value::as_integer)
                .and_then(|n| usize::try_from(n).ok())
                .ok_or_else(|| invalid("invalid byte budget"))?
        {
            return Err(invalid("selected layout exceeds byte budget"));
        }
        Self::parse(&text)
    }
    pub fn table(&self, evidence_table: &str) -> Result<String, Error> {
        let name = self.table.replace("{table}", crate::table(evidence_table)?);
        crate::table(&name).map_err(|_| invalid("invalid readable table"))?;
        Ok(name)
    }
    /// Query roles for the effective SQL layout, after applying the signed contract.
    pub fn sql_roles(&self, evidence_table: &str) -> Result<BTreeMap<String, String>, Error> {
        let mut roles = self.column_roles(false)?;
        roles.insert("table".into(), self.table(evidence_table)?);
        Ok(roles)
    }

    /// Query roles for the effective line protocol layout. Tags are queryable before
    /// pivoting, whereas fields become columns after a pivot. Preserve that distinction.
    pub fn influx_roles(&self) -> Result<BTreeMap<String, String>, Error> {
        self.validate_influx()?;
        let mut roles = self.column_roles(true)?;
        roles.insert("measurement".into(), self.influx.measurement.clone());
        roles.insert("time".into(), "_time".into());
        Ok(roles)
    }

    fn column_roles(&self, influx: bool) -> Result<BTreeMap<String, String>, Error> {
        let mut roles = BTreeMap::new();
        let mut ambiguous = BTreeSet::new();
        for c in &self.column {
            // Point-specific projections and lookup values cannot stand for a raw field
            // across all readings.
            if c.point.is_some() || c.lookup.is_some() {
                continue;
            }
            let role = serde_json::to_value(c.field).map_err(crate::failure)?;
            let role = role.as_str().ok_or_else(|| invalid("invalid field role"))?;
            let (prefix, name) = if influx {
                (
                    if c.tag { "tag" } else { "field" },
                    c.influx_name.as_ref().unwrap_or(&c.name),
                )
            } else {
                ("column", &c.name)
            };
            let key = format!("{prefix}_{role}");
            if roles.insert(key.clone(), name.clone()).is_some() {
                ambiguous.insert(key);
            }
        }
        for key in ambiguous {
            roles.remove(&key);
        }
        Ok(roles)
    }

    pub fn names(&self) -> String {
        self.column
            .iter()
            .map(|c| c.name.as_str())
            .collect::<Vec<_>>()
            .join(",")
    }
    pub fn key(&self, field: Field) -> Result<&str, Error> {
        self.column
            .iter()
            .find(|c| c.field == field)
            .map(|c| c.name.as_str())
            .ok_or_else(|| invalid("missing evidence reference"))
    }
    pub fn type_key<'a>(&self, c: &'a Column) -> &'a str {
        c.sql_type.as_deref().unwrap_or(c.data_type.key())
    }
    pub fn definitions(&self, types: &BTreeMap<String, String>) -> Result<String, Error> {
        self.column
            .iter()
            .map(|c| {
                Ok(format!(
                    "{} {}",
                    c.name,
                    types.get(self.type_key(c)).ok_or_else(|| invalid(format!(
                        "unsupported SQL type {}",
                        self.type_key(c)
                    )))?
                ))
            })
            .collect::<Result<Vec<_>, Error>>()
            .map(|s| s.join(","))
    }
    /// The added columns (name, definition) a readings table made before them gains.
    pub fn added(&self, types: &BTreeMap<String, String>) -> Result<Vec<(String, String)>, Error> {
        self.column
            .iter()
            .filter(|c| c.added)
            .map(|c| {
                let sql = types
                    .get(self.type_key(c))
                    .ok_or_else(|| invalid(format!("unsupported SQL type {}", self.type_key(c))))?;
                Ok((c.name.clone(), format!("{} {sql}", c.name)))
            })
            .collect()
    }
    pub fn field(row: &Row, field: Field, log_name: &str) -> Value {
        let r = &row.readable;
        match field {
            Field::Site => serde_json::json!(row.site_name.as_deref().unwrap_or(&row.site)),
            Field::Box => serde_json::json!(row.site),
            Field::RecordKind => serde_json::json!(r.kind),
            Field::SourceTime => serde_json::json!(r.source_time_ms),
            Field::ObservedTime => serde_json::json!(r.observed_time_ms),
            Field::Device => serde_json::json!(r.device),
            Field::Point => serde_json::json!(r.point),
            Field::PointIdentity => serde_json::json!(r.point_id),
            Field::MeasureConcept => serde_json::json!(r.measure),
            Field::MeasureLabel => serde_json::json!(r.measure_label.as_ref().map(|l| &l.text)),
            Field::MeasureLabelSource => {
                serde_json::json!(r.measure_label.as_ref().map(|l| l.source))
            }
            Field::Encoding => serde_json::json!(r.value_type),
            Field::SignedValue => serde_json::json!(r.value_i64),
            Field::UnsignedValue => serde_json::json!(r.value_u64),
            Field::FloatingValue => serde_json::json!(r.value_f64),
            Field::BooleanValue => serde_json::json!(r.value_bool),
            Field::TextValue => serde_json::json!(r.value_text),
            Field::Value => [
                serde_json::json!(r.value_i64),
                serde_json::json!(r.value_u64),
                serde_json::json!(r.value_f64),
                serde_json::json!(r.value_bool),
                serde_json::json!(r.value_text),
            ]
            .into_iter()
            .find(|v| !v.is_null())
            .unwrap_or(Value::Null),
            Field::Quality => serde_json::json!(r.quality),
            Field::NativeStatus => serde_json::json!(r.native_status),
            Field::Unit => serde_json::json!(r.unit),
            Field::EvidenceLog => serde_json::json!(row.log),
            Field::EvidencePosition => row
                .position
                .parse::<u64>()
                .map_or(Value::Null, |n| serde_json::json!(n)),
            Field::Evidence => serde_json::json!(row.evidence),
            Field::LogName => serde_json::json!(if log_name.is_empty() {
                &row.log_name
            } else {
                log_name
            }),
        }
    }
    pub fn value(&self, c: &Column, row: &Row) -> Result<Value, Error> {
        if c.point
            .as_ref()
            .is_some_and(|point| row.readable.point.as_ref() != Some(point))
        {
            return Ok(Value::Null);
        }
        let mut v = Self::field(row, c.field, "");
        if v.is_null() {
            return Ok(v);
        }
        if let Some(unit) = c.unit {
            let ms = v
                .as_i64()
                .ok_or_else(|| invalid("clock is not signed milliseconds"))?;
            if c.data_type == Type::Timestamp {
                // Immutable SQL timestamp text; the selected column owns its precision.
                const SQL_TIMESTAMP: &[time::format_description::BorrowedFormatItem<'static>] = time::macros::format_description!(
                    "[year]-[month]-[day] [hour]:[minute]:[second].[subsecond digits:3]"
                );
                let t = time::OffsetDateTime::from_unix_timestamp_nanos(
                    i128::from(ms) * time::Duration::MILLISECOND.whole_nanoseconds(),
                )
                .ok()
                .ok_or_else(|| invalid("timestamp out of range"))?;
                let text = t
                    .format(SQL_TIMESTAMP)
                    .map_err(|_| invalid("timestamp out of range"))?;
                return Ok(serde_json::json!(text));
            }
            let n = match unit {
                Unit::Seconds => {
                    if ms % 1000 != 0 {
                        return Err(invalid("seconds would discard clock precision"));
                    }
                    ms / 1000
                }
                Unit::Milliseconds => ms,
                Unit::Microseconds => ms
                    .checked_mul(1000)
                    .ok_or_else(|| invalid("microseconds overflow"))?,
                Unit::Nanoseconds => ms
                    .checked_mul(1_000_000)
                    .ok_or_else(|| invalid("nanoseconds overflow"))?,
            };
            v = serde_json::json!(n);
        }
        let valid = match c.data_type {
            Type::Signed => v.as_i64().is_some(),
            Type::Unsigned => v.as_u64().is_some(),
            Type::Float => v.is_f64(),
            Type::Boolean => v.is_boolean(),
            Type::Text | Type::Timestamp => v.is_string(),
        };
        if !valid {
            return Err(invalid(format!(
                "{} cannot represent this record's value",
                c.name
            )));
        }
        Ok(v)
    }
    /// The one JSON body a message-shaped destination (Kafka, webhook) sends for `envelope`,
    /// under this layout (already reshaped by the signed lines): the readable row named with
    /// the site's signed name, written as this layout's nested object, as JSON bytes. Delivery,
    /// "Will send" and the agreement tests all call this one encoder.
    ///
    /// # Errors
    /// The record is not one a readable row is made from, or the layout refuses it.
    pub fn reading_body(
        &self,
        log: &kyubi_core::LogId,
        site_name: Option<&str>,
        envelope: &kyubi_core::Envelope,
    ) -> Result<Vec<u8>, Error> {
        let row = Row::from_envelope(log, envelope)
            .map_err(|e| Error::Detail(e.to_string()))?
            .named(site_name);
        self.reading_body_of(&row)
    }
    /// [`Self::reading_body`] for a row already made (a preview walks rows).
    ///
    /// # Errors
    /// The layout refuses the row.
    pub fn reading_body_of(&self, row: &Row) -> Result<Vec<u8>, Error> {
        serde_json::to_vec(&self.object(row, &row.log_name, true)?)
            .map_err(|e| Error::Detail(e.to_string()))
    }
    pub fn object(&self, row: &Row, log_name: &str, nested: bool) -> Result<Value, Error> {
        let mut out = serde_json::Map::new();
        if nested {
            for (name, field) in &self.json_metadata {
                out.insert(name.clone(), Self::field(row, *field, log_name));
            }
        }
        for c in &self.column {
            let mut v = self.value(c, row)?;
            if nested && c.json_text && !v.is_null() {
                v = Value::String(match v {
                    Value::String(s) => s,
                    _ => v.to_string(),
                });
            }
            if nested && !c.json_scope.is_empty() {
                let scope = out
                    .entry(c.json_scope.clone())
                    .or_insert_with(|| Value::Object(Default::default()));
                scope
                    .as_object_mut()
                    .ok_or_else(|| invalid("JSON scope collision"))?
                    .insert(c.name.clone(), v);
            } else {
                out.insert(c.name.clone(), v);
            }
        }
        if let Some(snapshot) = &row.context {
            out.extend(crate::context_layout::documents(
                &self.project(&snapshot.schema)?.context,
                &row.log,
                snapshot,
            )?);
        }
        Ok(Value::Object(out))
    }
    /// Each column's value for one row, typed for a placeholder or escaping function.
    pub fn sql_params(
        &self,
        row: &Row,
        plan: &crate::profile::SqlPlan,
    ) -> Result<Vec<crate::values::Param>, Error> {
        self.column
            .iter()
            .map(|c| {
                crate::values::Param::from_value(
                    self.value(c, row)?,
                    plan.text_types.contains(self.type_key(c)),
                )
            })
            .collect()
    }
    pub fn validate_influx(&self) -> Result<(), Error> {
        if !self.column.iter().any(|c| {
            !c.tag
                && c.point.is_none()
                && matches!(
                    c.field,
                    Field::RecordKind
                        | Field::Evidence
                        | Field::EvidenceLog
                        | Field::EvidencePosition
                        | Field::LogName
                )
        }) {
            return Err(invalid(
                "Influx needs an unconditional non-null field, including for gap records",
            ));
        }
        for f in [Field::EvidenceLog, Field::EvidencePosition] {
            if !self.column.iter().any(|c| c.field == f && c.tag) {
                return Err(invalid("Influx evidence reference must be tags"));
            }
        }
        if !self.column.iter().any(|c| !c.tag) {
            return Err(invalid("Influx needs a readable field"));
        }
        Ok(())
    }
    pub fn influx_lines(&self, row: &Row) -> Result<String, Error> {
        self.validate_influx()?;
        fn escape(s: &str) -> String {
            s.replace('\\', "\\\\")
                .replace(',', "\\,")
                .replace(' ', "\\ ")
                .replace('=', "\\=")
        }
        let mut tags = Vec::new();
        let mut fields = Vec::new();
        for c in &self.column {
            let v = self.value(c, row)?;
            if v.is_null() {
                continue;
            }
            let name = escape(c.influx_name.as_ref().unwrap_or(&c.name));
            if c.tag {
                let value = match v {
                    Value::String(s) => s,
                    _ => v.to_string(),
                };
                if value.contains(['\r', '\n']) {
                    return Err(invalid("line protocol tags cannot represent line breaks"));
                }
                tags.push(format!("{name}={}", escape(&value)));
                continue;
            }
            let encoded = match v {
                Value::String(s) => serde_json::to_string(&s).map_err(crate::failure)?,
                Value::Bool(b) => b.to_string(),
                Value::Number(n) => match c.data_type {
                    Type::Unsigned => format!("{n}u"),
                    Type::Float => {
                        format!("{:e}", n.as_f64().ok_or_else(|| invalid("invalid float"))?)
                    }
                    _ => format!("{n}i"),
                },
                _ => return Err(invalid("invalid line scalar")),
            };
            fields.push(format!("{name}={encoded}"));
        }
        if tags.is_empty() || fields.is_empty() {
            return Err(invalid("Influx needs identity tags and at least one field"));
        }
        let timestamp = Self::field(row, self.influx.time, "")
            .as_i64()
            .or_else(|| Self::field(row, self.influx.fallback_time, "").as_i64())
            .unwrap_or(0);
        let tags = tags.join(",");
        let mut lines = format!(
            "{},{tags} {}={} {timestamp}\n{},{tags} {} {timestamp}\n",
            self.influx.evidence_measurement,
            self.influx.evidence_field,
            serde_json::to_string(&row.evidence).map_err(crate::failure)?,
            self.influx.measurement,
            fields.join(",")
        );
        if let Some(snapshot) = &row.context {
            lines.push_str(&crate::context_layout::influx(
                &self.project(&snapshot.schema)?.context,
                &row.log,
                snapshot,
            )?);
        }
        Ok(lines)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    const SHIPPED: &str = include_str!("../layouts/default.toml");
    const RENAMED: &str = include_str!("../layouts/renamed.toml");
    fn row() -> Row {
        let log = kyubi_core::testing::sample_log();
        let e = kyubi_core::testing::sealed_chain(&log, 1).remove(0);
        let mut readable = crate::Readable::from_envelope(&e);
        readable.source_time_ms = Some(1_700_000_000_001);
        readable.observed_time_ms = Some(1_700_000_000_009);
        readable.point = Some("temperature".into());
        readable.value_i64 = Some(21);
        readable.value_u64 = None;
        readable.value_f64 = None;
        readable.value_bool = None;
        readable.value_text = None;
        Row {
            folded: false,
            site: log.edge.to_string(),
            site_name: None,
            context: None,
            log_name: log.to_string(),
            log: log.genesis().to_string(),
            position: "1".into(),
            evidence: "abcd".into(),
            readable,
        }
    }
    #[test]
    fn context_readings_store_the_opened_channels_measure_by_number_never_its_label() {
        use kyubi_adapter_contract::adapter_sink::{MEASURE_LABEL, MappingRow};
        let layout = Layout::parse(include_str!("../layouts/context.toml")).unwrap();
        let mut reading = row();
        reading.readable.point_id = Some("channel-id".into());
        let input = MappingRow {
            channel: "channel-id".into(),
            fields: BTreeMap::from([(
                MEASURE_LABEL.into(),
                r#"{"concept":151,"language":"pt","text":"Temperatura","source":"output"}"#.into(),
            )]),
        };
        let labels = crate::measure_labels(&[input]).unwrap();
        crate::apply_label(&mut reading, &labels, true);
        let column = layout
            .column
            .iter()
            .find(|c| c.field == Field::MeasureConcept)
            .unwrap();
        assert_eq!(
            layout.value(column, &reading).unwrap(),
            serde_json::json!(151)
        );
        let object = layout.object(&reading, "fixture/raw", true).unwrap();
        assert!(!object.to_string().contains("Temperatura"), "{object}");
        reading.readable.point_id = Some("other-channel".into());
        crate::apply_label(&mut reading, &labels, true);
        assert!(Layout::field(&reading, Field::MeasureConcept, "").is_null());
    }

    /// An output without a labels table writes the label beside the number in each reading:
    /// never a bare number whose label is lost.
    #[test]
    fn readings_carry_the_label_when_no_labels_table_keeps_it() {
        use kyubi_adapter_contract::adapter_sink::{MEASURE_LABEL, MappingRow};
        let layout = Layout::parse(include_str!("../layouts/context.toml")).unwrap();
        let mut reading = row();
        reading.readable.point_id = Some("channel-id".into());
        let input = MappingRow {
            channel: "channel-id".into(),
            fields: BTreeMap::from([(
                MEASURE_LABEL.into(),
                r#"{"concept":151,"language":"pt","text":"Temperatura","source":"output"}"#.into(),
            )]),
        };
        let labels = crate::measure_labels(&[input]).unwrap();
        crate::apply_label(&mut reading, &labels, false);
        let value = |field| {
            let column = layout.column.iter().find(|c| c.field == field).unwrap();
            layout.value(column, &reading).unwrap()
        };
        assert_eq!(value(Field::MeasureConcept), serde_json::json!(151));
        assert_eq!(value(Field::MeasureLabel), serde_json::json!("Temperatura"));
        assert_eq!(
            value(Field::MeasureLabelSource),
            serde_json::json!("output")
        );
    }

    #[test]
    fn shipped_names_and_webhook_shape_match_the_existing_schema() {
        let l = Layout::parse(SHIPPED).unwrap();
        let r = row();
        assert_eq!(
            l.names(),
            "log_id,position,kind,source_time_ms,observed_time_ms,device,point,value_type,value_i64,value_u64,value_f64,value_bool,value_text,quality,native_status,site,box"
        );
        let j = l.object(&r, "fixture/raw", true).unwrap();
        assert_eq!(j["log"], "fixture/raw");
        assert_eq!(j["sequence"], 1);
        assert_eq!(j["log_id"], r.log);
        assert_eq!(j["position"], "1");
        assert_eq!(j["evidence"], "abcd");
        assert_eq!(j["readable"]["source_time_ms"], 1_700_000_000_001_i64);
        assert_eq!(j["readable"]["value_i64"], 21);
        assert!(j["readable"]["value_bool"].is_null());
    }
    #[test]
    fn readable_rows_carry_the_sites_signed_name_and_the_box_apart() {
        let l = Layout::parse(SHIPPED).unwrap();
        let plan: crate::profile::SqlPlan =
            toml::from_str(include_str!("../../../connectors/native-postgres/sql.toml")).unwrap();
        let named = row().named(Some("Porto Plant"));
        let at = |name: &str| l.column.iter().position(|c| c.name == name).unwrap();
        let params = l.sql_params(&named, &plan).unwrap();
        use crate::values::Param;
        assert_eq!(params[at("site")], Param::Text("Porto Plant".into()));
        assert_eq!(params[at("box")], Param::Text(named.site.clone()));
        // Not named: the site column keeps the box's site id, never empty.
        let params = l.sql_params(&row(), &plan).unwrap();
        assert_eq!(params[at("site")], Param::Text(row().site));
        // A readings table made before the box column gains it, nullable.
        assert_eq!(
            l.added(&plan.types).unwrap(),
            vec![("box".to_owned(), "box VARCHAR(256)".to_owned())]
        );
        // The plant model's readings carry the same two and the measure by number,
        // all added to its older tables.
        let context = Layout::parse(include_str!("../layouts/context.toml")).unwrap();
        let named_context = context.object(&named, "fixture/raw", true).unwrap();
        assert_eq!(named_context["site"], "Porto Plant");
        assert_eq!(named_context["box"], named.site.as_str());
        assert_eq!(
            context
                .added(&plan.types)
                .unwrap()
                .into_iter()
                .map(|(name, _)| name)
                .collect::<Vec<_>>(),
            [
                "site",
                "box",
                "measure_concept",
                "measure_label",
                "measure_label_source"
            ]
        );
    }
    #[test]
    fn renamed_reduced_projection_keeps_the_same_values_and_references() {
        let a = Layout::parse(SHIPPED).unwrap();
        let b = Layout::parse(RENAMED).unwrap();
        let r = row();
        let old = a.object(&r, "fixture/raw", true).unwrap();
        let new = b.object(&r, "fixture/raw", true).unwrap();
        assert_eq!(old["readable"]["point"], new["readable"]["sensor"]);
        assert_eq!(old["readable"]["value_i64"], new["readable"]["reading"]);
        assert_eq!(old["log_id"], new["journal"]);
        assert_eq!(old["position"], new["ordinal"]);
        assert_eq!(new["readable"]["at_utc"], "2023-11-14 22:13:20.001");
        assert!(new["readable"].get("value_i64").is_none());
        let plan: crate::profile::SqlPlan =
            toml::from_str(include_str!("../../../connectors/native-postgres/sql.toml")).unwrap();
        use crate::values::Param;
        let params = b.sql_params(&r, &plan).unwrap();
        assert!(params.ends_with(&[
            Param::Text("temperature".into()),
            Param::Text("2023-11-14 22:13:20.001".into()),
            Param::Integer(21)
        ]));
        assert_eq!(b.table("evidence").unwrap(), "site_samples");
        assert!(
            b.definitions(&plan.types)
                .unwrap()
                .contains("at_utc TIMESTAMP(3)")
        );
    }
    #[test]
    fn selected_launch_uses_its_reviewed_layout_and_refuses_changed_bytes() {
        use sha2::{Digest, Sha256};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("layout.toml");
        std::fs::write(&path, RENAMED).unwrap();
        let pin = kyubi_fs::PinnedText {
            path: path.clone(),
            sha256: kyubi_fs::hex::encode(&Sha256::digest(RENAMED.as_bytes())),
            bytes: RENAMED.len().try_into().unwrap(),
        };
        let pins = BTreeMap::from([(
            kyubi_sink_process::data::ENV.into(),
            serde_json::to_string(&BTreeMap::from([("reviewed-layout", pin)]))
                .unwrap()
                .into(),
        )]);
        let settings = kyubi_adapter_contract::connection_setup::SetupDraft {
            adapter: "fixture".into(),
            values: BTreeMap::from([("layout".into(), "reviewed-layout".into())]),
        };
        let layout = Layout::selected_from_launch(&settings, &pins).unwrap();
        assert_eq!(layout.influx_roles().unwrap()["field_point"], "sensor");
        std::fs::write(&path, RENAMED.replace("sensor", "sender")).unwrap();
        let error = Layout::selected_from_launch(&settings, &pins)
            .err()
            .unwrap();
        assert!(error.to_string().contains("changed since review"));
    }

    #[test]
    fn query_roles_follow_the_renamed_layout_and_signed_column_rename() {
        use kyubi_adapter_contract::adapter_sink::MappedLine;
        let layout = Layout::parse(RENAMED).unwrap();
        let roles = layout.influx_roles().unwrap();
        assert_eq!(roles["measurement"], "site_samples");
        assert_eq!(roles["field_point"], "sensor");
        assert_eq!(roles["field_value"], "reading");
        assert_eq!(roles["tag_evidence_log"], "journal");
        assert!(!roles.contains_key("tag_point"));
        assert!(!roles.contains_key("tag_device"));
        let roles = layout.sql_roles("evidence").unwrap();
        assert_eq!(roles["table"], "site_samples");
        assert_eq!(roles["column_source_time"], "at_utc");
        let mapped = crate::mapped::apply(
            &layout,
            &[MappedLine {
                part: "signal".into(),
                field: "reading.transducer".into(),
                layout_column: false,
            }],
        )
        .unwrap();
        assert_eq!(mapped.influx_roles().unwrap()["field_point"], "transducer");
    }

    #[test]
    fn missing_references_duplicate_names_and_unknown_fields_have_causes() {
        for text in [
            SHIPPED.replace("field = \"evidence_log\"", "field = \"device\""),
            SHIPPED.replace(
                "field = \"evidence_position\"",
                "field = \"unsigned_value\"",
            ),
            SHIPPED.replace("name = \"point\"", "name = \"device\""),
            SHIPPED.replace("field = \"point\"", "field = \"invented_asset\""),
            SHIPPED.replace("name = \"point\"", "name = \"x;DROP_TABLE\""),
        ] {
            let error = Layout::parse(&text).err().unwrap().to_string();
            assert!(error.contains("Layout:"), "{error}");
        }
    }
    #[test]
    fn typed_values_preserve_ranges_nulls_unicode_and_quote_payloads() {
        let l = Layout::parse(SHIPPED).unwrap();
        let mut r = row();
        r.readable.value_i64 = Some(i64::MIN);
        r.readable.value_u64 = Some(u64::MAX);
        r.readable.value_bool = Some(false);
        r.readable.value_text = Some("水'{columns}\\".into());
        let mut plan: crate::profile::SqlPlan = toml::from_str(include_str!(
            "../../../connectors/native-sqlserver/sql.toml"
        ))
        .unwrap();
        use crate::values::{Binder, Param, ValuePlan};
        let params = l.sql_params(&r, &plan).unwrap();
        assert!(params.contains(&Param::Integer(i64::MIN)));
        assert!(params.contains(&Param::Unsigned(u64::MAX)));
        assert!(params.contains(&Param::Text("水'{columns}\\".into())));
        // Bound: the statement holds placeholders only, the value travels exactly.
        let mut binder = Binder::new(&plan);
        let text = binder.value(Param::Text("水'{columns}\\".into())).unwrap();
        assert_eq!(text, "@P1");
        assert_eq!(binder.params, [Param::Text("水'{columns}\\".into())]);
        // Escaped, where a profile cannot bind: the dialect's one function.
        plan.values = ValuePlan::Escaped {
            escape: "double-quote".into(),
            requires: vec![],
        };
        let mut binder = Binder::new(&plan);
        assert_eq!(
            binder.value(Param::Text("水'{columns}\\".into())).unwrap(),
            "N'水''{columns}\\'"
        );
        assert!(binder.value(Param::Text("a\0b".into())).is_err());
        plan.text_types
            .extend(["signed".into(), "unsigned".into(), "boolean".into()]);
        assert!(
            l.sql_params(&r, &plan)
                .unwrap()
                .contains(&Param::Text("false".into()))
        );
        r.readable.source_time_ms = None;
        let obj = l.object(&r, "", true).unwrap();
        assert!(obj["readable"]["source_time_ms"].is_null());
        assert_eq!(obj["readable"]["value_u64"].as_u64(), Some(u64::MAX));
    }
    #[test]
    fn time_units_never_truncate_or_overflow() {
        let mut l = Layout::parse(SHIPPED).unwrap();
        let r = row();
        let c = l
            .column
            .iter_mut()
            .find(|c| c.field == Field::SourceTime)
            .unwrap();
        c.unit = Some(Unit::Seconds);
        assert!(
            l.object(&r, "", true)
                .unwrap_err()
                .to_string()
                .contains("precision")
        );
        let c = l
            .column
            .iter_mut()
            .find(|c| c.field == Field::SourceTime)
            .unwrap();
        c.unit = Some(Unit::Nanoseconds);
        let mut r = r;
        r.readable.source_time_ms = Some(i64::MAX);
        assert!(
            l.object(&r, "", true)
                .unwrap_err()
                .to_string()
                .contains("overflow")
        );
    }
    #[test]
    fn same_layout_renames_influx_fields_and_identity_tags() {
        let r = row();
        let a = Layout::parse(SHIPPED).unwrap().influx_lines(&r).unwrap();
        let b = Layout::parse(RENAMED).unwrap().influx_lines(&r).unwrap();
        assert!(a.contains("kyubi_readings,log="));
        assert!(a.contains("point=\"temperature\""));
        assert!(a.contains("value_i64=21i"));
        assert!(b.contains("site_samples,journal="));
        assert!(b.contains(",ordinal=1 "));
        assert!(b.contains("sensor=\"temperature\""));
        assert!(b.contains("reading=21i"));
        assert!(b.contains("at_utc=\"2023-11-14 22:13:20.001\""));
    }
    #[test]
    fn renamed_influx_keeps_nonreading_records_and_refuses_a_layout_that_cannot() {
        let l = Layout::parse(RENAMED).unwrap();
        let mut r = row();
        r.readable.kind = 2;
        r.readable.point = None;
        r.readable.source_time_ms = None;
        r.readable.observed_time_ms = None;
        r.readable.value_i64 = None;
        let lines = l.influx_lines(&r).unwrap();
        assert!(lines.contains("event=2i 0\n"));
        assert!(lines.contains("\"abcd\" 0\n"));
        let mut invalid = l;
        invalid.column.retain(|c| c.field != Field::RecordKind);
        assert!(
            invalid
                .validate_influx()
                .unwrap_err()
                .to_string()
                .contains("non-null")
        );
    }
    #[test]
    fn a_site_scalar_type_never_rounds_integers_to_float() {
        let mut l = Layout::parse(RENAMED).unwrap();
        let mut r = row();
        r.readable.value_i64 = Some(i64::MAX);
        l.column
            .iter_mut()
            .find(|c| c.field == Field::Value)
            .unwrap()
            .data_type = Type::Float;
        assert!(
            l.object(&r, "", true)
                .unwrap_err()
                .to_string()
                .contains("cannot represent")
        );
        r.readable.value_i64 = None;
        r.readable.value_f64 = Some(1.25);
        assert_eq!(l.object(&r, "", true).unwrap()["readable"]["reading"], 1.25);
    }
    #[test]
    fn timestamp_layout_text_keeps_negative_millis_extended_years_and_overflow_refusal() {
        let layout = Layout::parse(SHIPPED).unwrap();
        let mut column = layout
            .column
            .iter()
            .find(|c| c.field == Field::SourceTime)
            .unwrap()
            .clone();
        column.data_type = Type::Timestamp;
        column.unit = Some(Unit::Milliseconds);
        let mut row = row();
        for (ms, expected) in [
            (0_i64, Some("1970-01-01 00:00:00.000")),
            (-1_i64, Some("1969-12-31 23:59:59.999")),
            (1_i64, Some("1970-01-01 00:00:00.001")),
            (946684799999_i64, Some("1999-12-31 23:59:59.999")),
            (946684800000_i64, Some("2000-01-01 00:00:00.000")),
            (1700000000001_i64, Some("2023-11-14 22:13:20.001")),
            (253402300799999_i64, Some("9999-12-31 23:59:59.999")),
            (253402300800000_i64, Some("+10000-01-01 00:00:00.000")),
            (-9223372036854775808_i64, None),
            (9223372036854775807_i64, None),
        ] {
            row.readable.source_time_ms = Some(ms);
            let value = layout.value(&column, &row);
            if let Some(text) = expected {
                assert_eq!(value.unwrap(), serde_json::json!(text));
            } else {
                assert!(value.is_err());
            }
        }
    }
}
