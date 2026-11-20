//! Monitoring types (`types.toml`) and status-octet quality (`flags.toml`, the shared flag
//! rules), loaded once per process; one information element on the shared translation port.
use crate::codec;
use kyubi_clr::{
    Error,
    flags::FlagQuality,
    profile::{Capability, Language, Model, Wire},
    sample,
};
use kyubi_core::{Hash32, PayloadEncoding, QualityClass};
use serde::Deserialize;
use std::{collections::BTreeMap, sync::OnceLock};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    id: u8,
    width: usize,
    status: usize,
    flags: String,
    #[serde(default)]
    timed: bool,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Types {
    r#type: Vec<Row>,
}
/// One reviewed monitoring type.
#[derive(Debug)]
pub(crate) struct Type {
    pub width: usize,
    pub timed: bool,
    pub status: usize,
    flags: FlagQuality,
}
#[derive(Debug)]
pub(crate) struct Profile {
    types: BTreeMap<u8, Type>,
    digest: Hash32,
}
fn limits() -> kyubi_clr::Limits {
    // A type id is one octet, so no table has more rows than ids; every document and value
    // fits one APDU.
    let rows = usize::from(u8::MAX) + 1;
    kyubi_clr::Limits {
        document_bytes: codec::MAX_APDU,
        message_bytes: codec::MAX_APDU,
        depth: 1,
        fields: rows,
        channels: rows,
        text_bytes: codec::MAX_APDU,
    }
}
impl Profile {
    /// Validate reviewed type and flag tables before any point is admitted.
    pub fn new(types: &str, flags: &str) -> Result<Self, String> {
        let types: Types = toml::from_str(types).map_err(|_| "Invalid monitoring type table")?;
        let flags: BTreeMap<String, FlagQuality> =
            toml::from_str(flags).map_err(|_| "Invalid status flag table")?;
        if types.r#type.is_empty() || flags.len() > limits().fields {
            return Err("Invalid monitoring type table".into());
        }
        let mut out = BTreeMap::new();
        for row in types.r#type {
            let table = flags
                .get(&row.flags)
                .ok_or_else(|| format!("Type {} names no flags table", row.id))?;
            let table = FlagQuality::new(table.clone(), &limits()).map_err(|e| e.to_string())?;
            if row.width == 0
                || row.status >= row.width
                || row.width + if row.timed { codec::CP56_BYTES } else { 0 } > codec::MAX_ELEMENT
                || row.id == codec::GI
                || out
                    .insert(
                        row.id,
                        Type {
                            width: row.width,
                            timed: row.timed,
                            status: row.status,
                            flags: table,
                        },
                    )
                    .is_some()
            {
                return Err(format!("Invalid monitoring type {}", row.id));
            }
        }
        let digest = kyubi_clr::digest(format!("iec104-types/1 {out:?}").as_bytes());
        Ok(Self { types: out, digest })
    }
    pub fn get(&self, id: u8) -> Option<&Type> {
        self.types.get(&id)
    }
}
impl Type {
    /// Quality of one status octet.
    pub fn quality(&self, status: u8) -> QualityClass {
        QualityClass::from_code(self.flags.quality(u32::from(status))).unwrap_or(QualityClass::Bad)
    }
}
/// The process's reviewed tables; package data is fixed for the life of the process.
pub(crate) fn profile() -> Result<&'static Profile, String> {
    static PROFILE: OnceLock<Result<Profile, String>> = OnceLock::new();
    PROFILE
        .get_or_init(|| {
            Profile::new(
                &kyubi_source_process::data::text(
                    "types.toml",
                    include_str!("../../../connectors/native-iec104/types.toml"),
                )?,
                &kyubi_source_process::data::text(
                    "flags.toml",
                    include_str!("../../../connectors/native-iec104/flags.toml"),
                )?,
            )
        })
        .as_ref()
        .map_err(Clone::clone)
}
/// One information object (type id, then its exact element octets) at `casdu/ioa`.
#[derive(Debug)]
pub struct ElementLanguage {
    profile: &'static Profile,
    offset_minutes: i32,
}
impl ElementLanguage {
    /// The reviewed tables, with the device clock offset of the connection.
    pub(crate) fn new(offset_minutes: i32) -> Result<Self, String> {
        Ok(Self {
            profile: profile()?,
            offset_minutes,
        })
    }
}
fn canonical(path: &str) -> bool {
    path.split_once('/').is_some_and(|(ca, ioa)| {
        ca.parse::<u16>().is_ok_and(|v| v.to_string() == ca)
            && ioa
                .parse::<u32>()
                .is_ok_and(|v| v.to_string() == ioa && v <= codec::IOA_MAX)
    })
}
impl Language for ElementLanguage {
    fn digest(&self) -> Hash32 {
        self.profile.digest
    }
    fn capability(&self) -> Capability {
        Capability::Both
    }
    fn lossless(&self) -> bool {
        true
    }
    fn fidelity(&self) -> &'static str {
        "lossless: the sealed payload keeps the type id and the element's exact octets"
    }
    fn decode(&self, wire: &Wire) -> Result<Model, Error> {
        if !canonical(&wire.path) {
            return Err(Error::Wire("point address"));
        }
        let [id, element @ ..] = wire.bytes.as_slice() else {
            return Err(Error::Wire("information object"));
        };
        let t = self
            .profile
            .get(*id)
            .ok_or(Error::Wire("type not in the reviewed table"))?;
        if element.len() != t.width + if t.timed { codec::CP56_BYTES } else { 0 } {
            return Err(Error::Wire("element width does not match its type"));
        }
        let status = element[t.status];
        let mut quality = t.quality(status);
        let time = if t.timed {
            let time = codec::cp56(&element[t.width..], self.offset_minutes)
                .map_err(|_| Error::Wire("time tag"))?;
            if time.is_none() && quality != QualityClass::Bad {
                quality = QualityClass::Uncertain;
            }
            time
        } else {
            None
        };
        Ok(Model {
            key: wire.path.clone(),
            value: sample::value(PayloadEncoding::Bytes, &wire.bytes)?,
            time_ms: time,
            quality: Some(quality.code()),
            unit: None,
            status: Some(u32::from(status)),
        })
    }
    fn encode(&self, model: &Model) -> Result<Wire, Error> {
        let (encoding, bytes) = sample::payload(&model.value)?;
        if encoding != PayloadEncoding::Bytes {
            return Err(Error::Wire("value is not an information object"));
        }
        let wire = Wire {
            path: model.key.clone(),
            bytes,
        };
        // Only what decodes back to this exact model is encoded.
        if serde_json::to_vec(&self.decode(&wire)?)? != serde_json::to_vec(model)? {
            return Err(Error::Wire("model is not an exact information object"));
        }
        Ok(wire)
    }
}
