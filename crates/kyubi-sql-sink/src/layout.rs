//! Bounded, reviewed layouts map neutral record fields to destination-owned names.
#![allow(missing_docs)]
use crate::Error;
use serde::Deserialize;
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
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Column {
    pub lookup: Option<crate::site_mapping::Lookup>,
    /// The part of the record the lookup's natural key is read from, in the row the format writes.
    pub lookup_source: Option<kyubi_clr::output::Part>,
    pub name: String,
    pub field: Field,
    #[serde(rename = "type")]
    pub data_type: Type,
    pub sql_type: Option<String>,
    /// Added after readings tables were first made: a table made before gains it (nullable;
    /// rows already there keep it empty) where the SQL profile can add a column.
    #[serde(default)]
    pub added: bool,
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
    pub context: Vec<crate::context_layout::Table>,
    /// Current tables derived from the captured schema (never read from a layout file).
    #[serde(skip)]
    pub current: Vec<crate::current::CurrentTable>,
    /// History identity tables by entity (a signed contract's `<entity>.ids`): each gives that
    /// entity's history table real FOREIGN KEY constraints. Never read from a layout file.
    #[serde(skip)]
    pub identities: BTreeMap<String, String>,
    /// What this layout's upgrade path took out of it when it was read (`layouts/carries.toml`),
    /// each with why: said once in the output's log and first in what arrived. Never read from a
    /// layout file.
    #[serde(skip)]
    pub carried: Vec<String>,
}
/// One entry of the layout's upgrade path (`layouts/carries.toml`).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Carry {
    path: Vec<String>,
    why: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Carries {
    carries: Vec<Carry>,
}
/// Take `path` out of `value` (an array of tables on the way applies to each); whether any was.
fn take_out(value: &mut toml::Value, path: &[String]) -> bool {
    match value {
        toml::Value::Array(items) => {
            // Every table of the array, not only up to the first that held it.
            let mut taken = false;
            for item in items {
                taken |= take_out(item, path);
            }
            taken
        }
        toml::Value::Table(table) => match path {
            [] => false,
            [last] => table.remove(last).is_some(),
            [first, rest @ ..] => table.get_mut(first).is_some_and(|v| take_out(v, rest)),
        },
        _ => false,
    }
}
/// The layout's upgrade path: each declared carry taken out of a layout an earlier version
/// saved, and what was taken out, with why. Nothing else is touched; the layout is then checked
/// as strictly as any other.
fn carry(layout: &mut toml::Value, carries: &str) -> Result<Vec<String>, Error> {
    let carries: Carries = toml::from_str(carries).map_err(|e| invalid(e.to_string()))?;
    let mut said = Vec::new();
    for carry in carries.carries {
        if carry.path.is_empty() || carry.why.trim().is_empty() {
            return Err(invalid("a layout carry names a path and why"));
        }
        if take_out(layout, &carry.path) {
            said.push(format!(
                "layout: `{}` saved by an earlier version is no longer read: {}",
                carry.path.join("."),
                carry.why
            ));
        }
    }
    Ok(said)
}
/// The setting saying whether the plant model's own tables are kept (`layouts/policy.toml`).
///
/// # Errors
/// The shipped policy does not name it.
pub fn model_setting() -> Result<String, Error> {
    let policy: toml::Value =
        toml::from_str(include_str!("../layouts/policy.toml")).map_err(crate::failure)?;
    policy
        .get("setting")
        .and_then(toml::Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| invalid("the policy names no setting"))
}
fn invalid(message: impl Into<String>) -> Error {
    Error::Detail(format!("Layout: {}", message.into()))
}
impl Layout {
    pub fn parse(text: &str) -> Result<Self, Error> {
        let layout: Self = toml::from_str(text).map_err(|e| invalid(e.to_string()))?;
        let mut names = BTreeSet::new();
        for c in &layout.column {
            if let Some(lookup) = &c.lookup {
                lookup.validate()?;
                if c.lookup_source.is_none() {
                    return Err(invalid(format!(
                        "{} names a lookup without its source part",
                        c.name
                    )));
                }
            }
            crate::table(&c.name)
                .map_err(|_| invalid(format!("invalid column identifier {}", c.name)))?;
            if !names.insert(&c.name) {
                return Err(invalid(format!("duplicate column {}", c.name)));
            }
            let compatible = match c.field {
                Field::SourceTime | Field::ObservedTime => {
                    matches!(c.data_type, Type::Signed | Type::Timestamp)
                }
                Field::RecordKind | Field::Quality | Field::NativeStatus | Field::SignedValue => {
                    c.data_type == Type::Signed
                }
                Field::EvidencePosition | Field::UnsignedValue => c.data_type == Type::Unsigned,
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
            if layout.column.iter().filter(|c| c.field == field).count() != 1
                || layout.column.iter().filter(|c| c.field == field).count() != 1
            {
                return Err(invalid(
                    "requires exactly one unconditional evidence log and position column",
                ));
            }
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
            .get(
                policy
                    .get("setting")
                    .and_then(toml::Value::as_str)
                    .ok_or_else(|| invalid("the policy names no setting"))?,
            )
            .ok_or_else(|| invalid("selection is missing"))?;
        let default = if Some(selection.as_str())
            == policy.get("none").and_then(toml::Value::as_str)
        {
            include_str!("../layouts/default.toml")
        } else if Some(selection.as_str()) == policy.get("tables").and_then(toml::Value::as_str) {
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
        let mut layout = read(key, default).map_err(invalid)?;
        let carried = carry(&mut layout, include_str!("../layouts/carries.toml"))?;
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
        let mut layout = Self::parse(&text)?;
        layout.carried = carried;
        Ok(layout)
    }
    pub fn table(&self, evidence_table: &str) -> Result<String, Error> {
        let name = self.table.replace("{table}", crate::table(evidence_table)?);
        crate::table(&name).map_err(|_| invalid("invalid readable table"))?;
        Ok(name)
    }
    /// Query roles for the effective SQL layout, after applying the signed contract.
    pub fn sql_roles(&self, evidence_table: &str) -> Result<BTreeMap<String, String>, Error> {
        let mut roles = self.column_roles()?;
        roles.insert("table".into(), self.table(evidence_table)?);
        Ok(roles)
    }

    fn column_roles(&self) -> Result<BTreeMap<String, String>, Error> {
        let mut roles = BTreeMap::new();
        let mut ambiguous = BTreeSet::new();
        for c in &self.column {
            // Lookup values cannot stand for a raw field
            // across all readings.
            if c.lookup.is_some() {
                continue;
            }
            let role = serde_json::to_value(c.field).map_err(crate::failure)?;
            let role = role.as_str().ok_or_else(|| invalid("invalid field role"))?;
            let key = format!("column_{role}");
            if roles.insert(key.clone(), c.name.clone()).is_some() {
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
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    const SHIPPED: &str = include_str!("../layouts/default.toml");
    const RENAMED: &str = include_str!("../layouts/renamed.toml");
    #[test]
    fn shipped_names_match_the_existing_schema() {
        let l = Layout::parse(SHIPPED).unwrap();
        assert_eq!(
            l.names(),
            "log_id,position,kind,source_time_ms,observed_time_ms,device,point,value_type,value_i64,value_u64,value_f64,value_bool,value_text,quality,native_status,site,box"
        );
    }
    #[test]
    fn a_readings_table_made_before_the_site_and_box_columns_gains_them() {
        let plan: crate::profile::SqlPlan =
            toml::from_str(include_str!("../../../connectors/native-postgres/sql.toml")).unwrap();
        let l = Layout::parse(SHIPPED).unwrap();
        assert_eq!(
            l.added(&plan.types).unwrap(),
            vec![("box".to_owned(), "box VARCHAR(256)".to_owned())]
        );
        let context = Layout::parse(include_str!("../layouts/context.toml")).unwrap();
        assert_eq!(
            context
                .added(&plan.types)
                .unwrap()
                .into_iter()
                .map(|(name, _)| name)
                .collect::<Vec<_>>(),
            ["site", "box"]
        );
    }
    #[test]
    fn a_renamed_layout_keeps_its_table_and_column_types() {
        let b = Layout::parse(RENAMED).unwrap();
        let plan: crate::profile::SqlPlan =
            toml::from_str(include_str!("../../../connectors/native-postgres/sql.toml")).unwrap();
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
            values: BTreeMap::from([("model".into(), "reviewed-layout".into())]),
        };
        let layout = Layout::selected_from_launch(&settings, &pins).unwrap();
        assert_eq!(
            layout.sql_roles("evidence").unwrap()["column_point"],
            "sensor"
        );
        std::fs::write(&path, RENAMED.replace("sensor", "sender")).unwrap();
        let error = Layout::selected_from_launch(&settings, &pins)
            .err()
            .unwrap();
        assert!(error.to_string().contains("changed since review"));
    }

    /// A site's layout saved before InfluxDB took its rows from the format: an `[influx]` table
    /// and `tag` / `influx_name` on its columns, as every earlier layout held them.
    fn saved_before_influx_row() -> String {
        let mut old: toml::Value = toml::from_str(RENAMED).unwrap();
        let influx: toml::Value = toml::from_str(
            "measurement = \"site_samples\"\nevidence_measurement = \"kyubi_evidence\"\n\
             evidence_field = \"evidence\"\ntime = \"source_time\"\nfallback_time = \"observed_time\"",
        )
        .unwrap();
        old.as_table_mut().unwrap().insert("influx".into(), influx);
        for column in old["column"].as_array_mut().unwrap() {
            let column = column.as_table_mut().unwrap();
            let name = column["name"].as_str().unwrap().to_owned();
            column.insert("tag".into(), toml::Value::Boolean(name == "journal"));
            column.insert("influx_name".into(), toml::Value::String(name));
        }
        toml::to_string(&old).unwrap()
    }

    fn pinned(
        dir: &std::path::Path,
        text: &str,
    ) -> BTreeMap<std::ffi::OsString, std::ffi::OsString> {
        use sha2::{Digest, Sha256};
        let path = dir.join("layout.toml");
        std::fs::write(&path, text).unwrap();
        let pin = kyubi_fs::PinnedText {
            path,
            sha256: kyubi_fs::hex::encode(&Sha256::digest(text.as_bytes())),
            bytes: text.len().try_into().unwrap(),
        };
        BTreeMap::from([(
            kyubi_sink_process::data::ENV.into(),
            serde_json::to_string(&BTreeMap::from([("site-layout", pin)]))
                .unwrap()
                .into(),
        )])
    }

    #[test]
    fn a_layout_saved_by_an_earlier_version_loads_after_the_upgrade_and_says_what_it_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let old = saved_before_influx_row();
        // Read as it is, this version refuses it: the carry, not a looser reader, takes it.
        assert!(Layout::parse(&old).is_err(), "the reader stays strict");
        let settings = kyubi_adapter_contract::connection_setup::SetupDraft {
            adapter: "fixture".into(),
            values: BTreeMap::from([("model".into(), "site-layout".into())]),
        };
        let layout = Layout::selected_from_launch(&settings, &pinned(dir.path(), &old)).unwrap();
        let current = Layout::parse(RENAMED).unwrap();
        assert_eq!(
            layout.sql_roles("evidence").unwrap(),
            current.sql_roles("evidence").unwrap(),
            "the carried layout writes the same tables and columns"
        );
        let said = layout.carried.join("\n");
        for key in ["`influx`", "`column.tag`", "`column.influx_name`"] {
            assert!(said.contains(key), "{key} named once: {said}");
        }
        assert_eq!(layout.carried.len(), 3, "{said}");
        // A layout of this version carries nothing.
        let today = Layout::selected_from_launch(&settings, &pinned(dir.path(), RENAMED)).unwrap();
        assert!(today.carried.is_empty());
        // A key neither read nor carried is still refused, named.
        let unknown = format!("invented = 1\n{old}");
        let error = Layout::selected_from_launch(&settings, &pinned(dir.path(), &unknown))
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains("invented"), "{error}");
    }

    #[test]
    fn a_layout_carry_names_a_path_and_why() {
        let mut layout: toml::Value = toml::from_str(RENAMED).unwrap();
        for broken in [
            "[[carries]]\npath = []\nwhy = \"x\"",
            "[[carries]]\npath = [\"influx\"]\nwhy = \" \"",
            "[[carries]]\npath = [\"influx\"]\nwhy = \"x\"\nalso = 1",
        ] {
            assert!(carry(&mut layout, broken).is_err(), "{broken}");
        }
        // The shipped upgrade path is well formed and leaves today's layouts alone.
        for text in [SHIPPED, RENAMED, include_str!("../layouts/context.toml")] {
            let mut today: toml::Value = toml::from_str(text).unwrap();
            assert!(
                carry(&mut today, include_str!("../layouts/carries.toml"))
                    .unwrap()
                    .is_empty()
            );
        }
    }

    #[test]
    fn query_roles_follow_the_renamed_layout_and_signed_column_rename() {
        use kyubi_adapter_contract::adapter_sink::MappedLine;
        let layout = Layout::parse(RENAMED).unwrap();
        let roles = layout.sql_roles("evidence").unwrap();
        assert_eq!(roles["column_point"], "sensor");
        assert_eq!(roles["column_value"], "reading");
        assert_eq!(roles["column_evidence_log"], "journal");
        assert!(!roles.contains_key("column_device"));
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
        assert_eq!(
            mapped.sql_roles("evidence").unwrap()["column_point"],
            "transducer"
        );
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
    fn a_value_travels_bound_or_through_the_dialects_one_escape() {
        let mut plan: crate::profile::SqlPlan = toml::from_str(include_str!(
            "../../../connectors/native-sqlserver/sql.toml"
        ))
        .unwrap();
        use crate::values::{Binder, Param, ValuePlan};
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
    }
    #[test]
    fn a_layout_saved_with_json_drawing_keys_loads_and_says_what_it_dropped() {
        let mut old: toml::Value = toml::from_str(RENAMED).unwrap();
        let table = old.as_table_mut().unwrap();
        table.insert(
            "json_metadata".into(),
            toml::from_str::<toml::Value>("evidence = \"evidence\"").unwrap(),
        );
        for column in table["column"].as_array_mut().unwrap() {
            let column = column.as_table_mut().unwrap();
            column.insert("json_scope".into(), "readable".into());
            column.insert("json_text".into(), true.into());
            column.insert("point".into(), "temperature".into());
            column.insert("unit".into(), "milliseconds".into());
        }
        let old = toml::to_string(&old).unwrap();
        assert!(Layout::parse(&old).is_err(), "the reader stays strict");
        let dir = tempfile::tempdir().unwrap();
        let settings = kyubi_adapter_contract::connection_setup::SetupDraft {
            adapter: "fixture".into(),
            values: BTreeMap::from([("model".into(), "site-layout".into())]),
        };
        let layout = Layout::selected_from_launch(&settings, &pinned(dir.path(), &old)).unwrap();
        let said = layout.carried.join("\n");
        for key in [
            "`json_metadata`",
            "`column.json_scope`",
            "`column.json_text`",
            "`column.point`",
            "`column.unit`",
        ] {
            assert!(said.contains(key), "{key} named once: {said}");
        }
    }
    #[test]
    fn a_lookup_names_the_part_its_natural_key_is_read_from() {
        let site = include_str!("../layouts/context-site.toml");
        assert!(Layout::parse(site).is_ok());
        let error = Layout::parse(&site.replace("lookup_source = \"point\"\n", ""))
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains("lookup without its source part"), "{error}");
    }
}
