//! MTConnect observations on the shared translation port. One observation element at its
//! data item id decodes into the value model the reading is sealed from; its quality is the
//! reviewed `quality.toml`.
use crate::{policy, xml};
use kyubi_adapter_contract::adapter_source::SourceFailure;
use kyubi_clr::{
    Error,
    labels::LabelQuality,
    profile::{Capability, Language, Model, Wire},
};
use kyubi_core::Hash32;
use kyubi_plant_source::config;
use serde_json::value::RawValue;
use std::collections::BTreeMap;

/// Observations bounded by the package policy.
#[derive(Debug)]
pub struct ObservationLanguage {
    quality: LabelQuality,
    frame_bytes: usize,
    pending: usize,
    digest: Hash32,
}

impl ObservationLanguage {
    /// The reviewed quality table under the package policy.
    /// # Errors
    /// The table or the policy is invalid.
    pub fn load() -> Result<Self, SourceFailure> {
        let p = policy().map_err(config)?;
        let quality = kyubi_plant_source::labels(
            include_str!("../../../connectors/native-mtconnect/quality.toml"),
            &p,
        )?;
        let digest = kyubi_clr::digest(format!("mtconnect-observations/1 {quality:?}").as_bytes());
        Ok(Self {
            quality,
            frame_bytes: p.frame_bytes.get(),
            pending: p.pending.get(),
            digest,
        })
    }

    /// The value model of one observation: its sealed payload, source time and quality.
    pub(crate) fn model(&self, row: &xml::Observation) -> Result<Model, SourceFailure> {
        let time = chrono::DateTime::parse_from_rfc3339(&row.timestamp)
            .map_err(config)?
            .timestamp_millis();
        let quality = self.quality.quality(|field| match field {
            "value" => Some(row.value.as_str()),
            "element" => Some(row.kind.as_str()),
            _ => field
                .strip_prefix('@')
                .and_then(|name| row.attributes.get(name))
                .map(String::as_str),
        });
        let value = serde_json::json!({"data_item_id":row.id,"sequence":row.sequence,"timestamp":row.timestamp,"kind":row.kind,"attributes":row.attributes,"value":row.value});
        let payload = kyubi_plant_source::json(&value, self.frame_bytes)?;
        Ok(Model {
            key: row.id.clone(),
            value: RawValue::from_string(String::from_utf8(payload).map_err(config)?)
                .map_err(config)?,
            time_ms: Some(time),
            quality: Some(quality),
            unit: None,
            status: None,
        })
    }
}

fn name(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphabetic())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':'))
}

impl Language for ObservationLanguage {
    fn digest(&self) -> Hash32 {
        self.digest
    }
    fn capability(&self) -> Capability {
        Capability::Both
    }
    fn fidelity(&self) -> &'static str {
        "semantic: element, attributes and text are exact; XML escaping, CDATA and attribute order are not kept"
    }
    fn decode(&self, wire: &Wire) -> Result<Model, Error> {
        if wire.bytes.len() > self.frame_bytes {
            return Err(Error::Budget("message bytes"));
        }
        // The element is read by the package's one bounded parser, inside a streams document.
        let mut document =
            br#"<MTConnectStreams xmlns="urn:mtconnect.org:MTConnectStreams:2.2"><Header instanceId="0"/>"#
                .to_vec();
        document.extend(&wire.bytes);
        document.extend(b"</MTConnectStreams>");
        let doc = xml::decode(&document, self.pending).map_err(|_| Error::Wire("observation"))?;
        let [row] = doc.observations.as_slice() else {
            return Err(Error::Wire("exactly one observation"));
        };
        if row.id != wire.path {
            return Err(Error::Wire("observation does not match its data item"));
        }
        self.model(row)
            .map_err(|_| Error::Wire("observation value"))
    }
    fn encode(&self, model: &Model) -> Result<Wire, Error> {
        #[derive(serde::Deserialize)]
        struct Sealed {
            kind: String,
            attributes: BTreeMap<String, String>,
            value: String,
        }
        let sealed: Sealed = serde_json::from_str(model.value.get())?;
        if !name(&sealed.kind) || sealed.attributes.keys().any(|k| !name(k)) {
            return Err(Error::Wire("observation names"));
        }
        let mut text = format!("<{}", sealed.kind);
        for (k, v) in &sealed.attributes {
            text += &format!(" {k}=\"{}\"", quick_xml::escape::escape(v.as_str()));
        }
        text += &format!(
            ">{}</{}>",
            quick_xml::escape::escape(sealed.value.as_str()),
            sealed.kind
        );
        let wire = Wire {
            path: model.key.clone(),
            bytes: text.into_bytes(),
        };
        // Only what decodes back to this exact model is encoded.
        if serde_json::to_vec(&self.decode(&wire)?)? != serde_json::to_vec(model)? {
            return Err(Error::Wire("model is not an exact observation"));
        }
        Ok(wire)
    }
}
