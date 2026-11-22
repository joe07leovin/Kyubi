//! DNP3 objects on the shared translation port. One object (group and variation, then its
//! reviewed bytes) at its point address decodes into the value model the reading is sealed
//! from. The object table, class reads and flag quality are reviewed data files.
use crate::{Objects, codec, object_table, policy};
use kyubi_adapter_contract::adapter_source::SourceFailure;
use kyubi_clr::{
    Error,
    flags::FlagQuality,
    profile::{Capability, Language, Model, Wire},
};
use kyubi_core::Hash32;
use kyubi_plant_source::config;
use serde_json::value::RawValue;

/// Reviewed read requests: object headers sent with the READ function.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Classes {
    integrity: Vec<String>,
    events: Vec<String>,
}

impl Classes {
    pub(crate) fn request(&self, integrity: bool) -> Vec<u8> {
        let headers = if integrity {
            &self.integrity
        } else {
            &self.events
        };
        headers
            .iter()
            .flat_map(|h| kyubi_fs::hex::decode_lower(h).unwrap_or_default())
            .collect()
    }
}

/// The reviewed class reads (`classes.toml`, or the compiled default).
pub(crate) fn classes() -> Result<Classes, SourceFailure> {
    Classes::validate(
        kyubi_plant_source::document(
            "classes.toml",
            include_str!("../../../connectors/native-dnp3/classes.toml"),
        )
        .map_err(config)?,
        &policy().map_err(config)?,
    )
}

impl Classes {
    pub(crate) fn validate(self, p: &kyubi_plant_source::Policy) -> Result<Self, SourceFailure> {
        for headers in [&self.integrity, &self.events] {
            // Each header is group, variation and the all-objects qualifier: three bytes.
            if headers.is_empty()
                || headers.len() > p.channels.get()
                || headers.iter().any(|h| {
                    kyubi_fs::hex::decode_lower(h).is_none_or(|b| b.len() != 3 || b[2] != 6)
                })
            {
                return Err(SourceFailure::Configuration);
            }
        }
        Ok(self)
    }
}

/// DNP3 objects bounded by the package policy.
#[derive(Debug)]
pub struct ObjectLanguage {
    table: Objects,
    flags: FlagQuality,
    frame_bytes: usize,
    digest: Hash32,
}

impl ObjectLanguage {
    /// The reviewed object and flag tables under the package policy.
    /// # Errors
    /// A table or the policy is invalid.
    pub fn load() -> Result<Self, SourceFailure> {
        let p = policy().map_err(config)?;
        let table = object_table()?;
        let flags = kyubi_plant_source::flags(
            include_str!("../../../connectors/native-dnp3/flags.toml"),
            &p,
        )?;
        let digest = kyubi_clr::digest(format!("dnp3-objects/1 {table:?} {flags:?}").as_bytes());
        Ok(Self {
            table,
            flags,
            frame_bytes: p.frame_bytes.get(),
            digest,
        })
    }

    /// The value model of one read object: its sealed payload, time, quality and flags.
    pub(crate) fn model(&self, row: &codec::Value) -> Result<Model, SourceFailure> {
        let payload = kyubi_plant_source::json(
            &serde_json::json!({"address":row.address,"group":row.group,"variation":row.variation,"flags":row.flags,"value":row.value,"wire_hex":kyubi_fs::hex::encode(&row.raw),"source_time_ms":row.time}),
            self.frame_bytes,
        )?;
        Ok(Model {
            key: row.address.clone(),
            value: RawValue::from_string(String::from_utf8(payload).map_err(config)?)
                .map_err(config)?,
            time_ms: row.time,
            quality: Some(self.flags.quality(u32::from(row.flags))),
            unit: None,
            status: Some(u32::from(row.flags)),
        })
    }
}

impl Language for ObjectLanguage {
    fn digest(&self) -> Hash32 {
        self.digest
    }
    fn capability(&self) -> Capability {
        Capability::Both
    }
    fn lossless(&self) -> bool {
        true
    }
    fn fidelity(&self) -> &'static str {
        "lossless: the sealed payload keeps the object's exact bytes"
    }
    fn decode(&self, wire: &Wire) -> Result<Model, Error> {
        if wire.bytes.len() > self.frame_bytes {
            return Err(Error::Budget("message bytes"));
        }
        let [group, variation, bytes @ ..] = wire.bytes.as_slice() else {
            return Err(Error::Wire("object header"));
        };
        let spec = self
            .table
            .object
            .iter()
            .find(|o| o.group == *group && o.variation == *variation)
            .ok_or(Error::Wire("object not in the reviewed table"))?;
        let (kind, index) = wire
            .path
            .split_once(':')
            .ok_or(Error::Wire("point address"))?;
        if kind != spec.kind
            || index.parse::<u32>().map(|i| i.to_string()).ok().as_deref() != Some(index)
        {
            return Err(Error::Wire("point address does not match the object"));
        }
        let row = codec::value(spec, wire.path.clone(), bytes)
            .map_err(|_| Error::Wire("object bytes"))?;
        self.model(&row).map_err(|_| Error::Wire("object value"))
    }
    fn encode(&self, model: &Model) -> Result<Wire, Error> {
        #[derive(serde::Deserialize)]
        struct Sealed {
            address: String,
            group: u8,
            variation: u8,
            wire_hex: String,
        }
        let sealed: Sealed = serde_json::from_str(model.value.get())?;
        if sealed.address != model.key {
            return Err(Error::Wire("payload address does not match its key"));
        }
        let mut bytes = vec![sealed.group, sealed.variation];
        bytes.extend(
            kyubi_fs::hex::decode_lower(&sealed.wire_hex).ok_or(Error::Wire("object hex"))?,
        );
        let wire = Wire {
            path: model.key.clone(),
            bytes,
        };
        // Only what decodes back to this exact model is encoded.
        let again = self.decode(&wire)?;
        if again.value.get() != model.value.get() {
            return Err(Error::Wire("model is not an exact object"));
        }
        Ok(wire)
    }
}
