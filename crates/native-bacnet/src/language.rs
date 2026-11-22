//! BACnet property values on the shared translation port. One property read (its value
//! list, and the object's status flags when read with it) at its point address decodes into
//! the value model the reading is sealed from. Object types and flag quality are reviewed data.
use crate::{codec, policy};
use kyubi_adapter_contract::adapter_source::SourceFailure;
use kyubi_clr::{
    Error,
    flags::FlagQuality,
    profile::{Capability, Language, Model, Wire},
};
use kyubi_core::Hash32;
use kyubi_plant_source::config;
use serde_json::value::RawValue;

/// BACnet property values bounded by the package policy.
#[derive(Debug)]
pub struct PropertyLanguage {
    flags: FlagQuality,
    frame_bytes: usize,
    digest: Hash32,
}

/// Opening and closing context tags around the value list and the status flags.
const VALUES: u8 = 3;
const STATUS: u8 = 4;

fn tag(number: u8, value: &[u8]) -> Vec<u8> {
    let length = value.len();
    let mut out = vec![];
    let n = if number < 15 { number << 4 } else { 0xf0 };
    match length {
        0..=4 => out.push(n | length as u8),
        5..=253 => out.extend([n | 5, length as u8]),
        254..=65535 => {
            out.extend([n | 5, 254]);
            out.extend((length as u16).to_be_bytes());
        }
        _ => {
            out.extend([n | 5, 255]);
            out.extend((length as u32).to_be_bytes());
        }
    }
    if number >= 15 {
        out.insert(1, number);
    }
    out.extend(value);
    out
}

impl PropertyLanguage {
    /// The reviewed flag table under the package policy.
    /// # Errors
    /// The table or the policy is invalid.
    pub fn load() -> Result<Self, SourceFailure> {
        let p = policy().map_err(config)?;
        let flags = kyubi_plant_source::flags(
            include_str!("../../../connectors/native-bacnet/flags.toml"),
            &p,
        )?;
        let digest = kyubi_clr::digest(format!("bacnet-property/1 {flags:?}").as_bytes());
        Ok(Self {
            flags,
            frame_bytes: p.frame_bytes.get(),
            digest,
        })
    }

    /// The value model of one property read: its sealed payload, quality and status flags.
    pub(crate) fn model(
        &self,
        obj: u32,
        property: u32,
        value: &[codec::Tag],
        status: Option<&[codec::Tag]>,
    ) -> Result<Model, SourceFailure> {
        let flags = status.and_then(|v| {
            if v.len() == 1 && v[0].number == 8 && v[0].value.len() == 2 && v[0].value[0] == 4 {
                Some(v[0].value[1])
            } else {
                None
            }
        });
        if status.is_some() && flags.is_none() {
            return Err(SourceFailure::Configuration);
        }
        let values = value
            .iter()
            .map(codec::data)
            .collect::<Result<Vec<_>, _>>()?;
        let payload = kyubi_plant_source::json(
            &serde_json::json!({"object":obj,"property":property,"values":values,"status_flags":flags}),
            self.frame_bytes,
        )?;
        Ok(Model {
            key: format!("{}:{}:{property}", obj >> 22, obj & 0x3f_ffff),
            value: RawValue::from_string(String::from_utf8(payload).map_err(config)?)
                .map_err(config)?,
            time_ms: None,
            quality: flags.map(|b| self.flags.quality(u32::from(b))),
            unit: None,
            status: flags.map(u32::from),
        })
    }
}

impl Language for PropertyLanguage {
    fn digest(&self) -> Hash32 {
        self.digest
    }
    fn capability(&self) -> Capability {
        Capability::Both
    }
    fn fidelity(&self) -> &'static str {
        "semantic round trip: application tags, value bytes and status flags are exact; tag lengths encode back in their shortest form"
    }
    fn decode(&self, wire: &Wire) -> Result<Model, Error> {
        if wire.bytes.len() > self.frame_bytes {
            return Err(Error::Budget("message bytes"));
        }
        let (obj, property) = codec::point(&wire.path).map_err(|_| Error::Wire("point address"))?;
        let mut b = wire.bytes.as_slice();
        let bad = |_| Error::Wire("property value tags");
        codec::expect(&mut b, VALUES, 6).map_err(bad)?;
        let value = codec::values(&mut b, VALUES).map_err(bad)?;
        let status = if b.is_empty() {
            None
        } else {
            codec::expect(&mut b, STATUS, 6).map_err(bad)?;
            Some(codec::values(&mut b, STATUS).map_err(bad)?)
        };
        if !b.is_empty() {
            return Err(Error::Wire("bytes after the property value"));
        }
        let model = self
            .model(obj, property, &value, status.as_deref())
            .map_err(|_| Error::Wire("property value"))?;
        if model.key != wire.path {
            return Err(Error::Wire("point address is not canonical"));
        }
        Ok(model)
    }
    fn encode(&self, model: &Model) -> Result<Wire, Error> {
        #[derive(serde::Deserialize)]
        struct Value {
            application_tag: u8,
            wire_hex: String,
        }
        #[derive(serde::Deserialize)]
        struct Sealed {
            values: Vec<Value>,
            status_flags: Option<u8>,
        }
        let sealed: Sealed = serde_json::from_str(model.value.get())?;
        let mut bytes = vec![(VALUES << 4) | 0x0e];
        for v in &sealed.values {
            let value = kyubi_fs::hex::decode_lower(&v.wire_hex)
                .ok_or(kyubi_clr::Error::Wire("sample hex is not lower-case hex"))?;
            if v.application_tag == 1 {
                // Booleans carry their value in the tag itself.
                let [b @ (0 | 1)] = value.as_slice() else {
                    return Err(Error::Wire("boolean tag"));
                };
                bytes.push(0x10 | b);
            } else {
                bytes.extend(tag(v.application_tag, &value));
            }
        }
        bytes.push((VALUES << 4) | 0x0f);
        if let Some(flags) = sealed.status_flags {
            bytes.extend([(STATUS << 4) | 0x0e, 0x82, 4, flags, (STATUS << 4) | 0x0f]);
        }
        let wire = Wire {
            path: model.key.clone(),
            bytes,
        };
        // Only what decodes back to this exact model is encoded.
        if self.decode(&wire)?.value.get() != model.value.get() {
            return Err(Error::Wire("model is not an exact property value"));
        }
        Ok(wire)
    }
}
