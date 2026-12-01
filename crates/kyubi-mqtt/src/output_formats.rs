//! This output's composition root for the CLR output layer (hole 60): the one place the write
//! profiles it encodes through are loaded, with the Sparkplug codec's own datatype table
//! injected, and the sample sources read once, so every record reader it makes shares them. The
//! transport still publishes as before; it encodes through this once it moves.
use std::collections::BTreeMap;
use std::path::Path;

use kyubi_adapter_contract::sample_reading::Sources;
use kyubi_clr::output::{Formats, ReadContext};
use kyubi_context_contract::context_rows::Definition;
use kyubi_core::LogId;

/// The write profiles of this output and the sample sources its readers share.
#[derive(Debug, Clone)]
pub struct OutputLayer {
    formats: Formats,
    samples: Sources,
}

impl OutputLayer {
    /// Limits from `settings` (an output-formats settings document), Sparkplug languages from
    /// `languages`, context paths checked against `model` (the selected packs' shapes),
    /// Sparkplug datatypes from the codec (`DataType::value_kinds` and `property_kinds`), and the shipped sample
    /// sources, read once here.
    ///
    /// # Errors
    /// The settings do not read.
    pub fn load(
        settings: &str,
        languages: &Path,
        model: BTreeMap<String, Definition>,
    ) -> Result<Self, kyubi_clr::Error> {
        Ok(Self {
            formats: Formats::new(settings, languages)?
                .with_context_model(model)
                .with_metric_datatypes(
                    kyubi_sparkplug::DataType::value_kinds(),
                    kyubi_sparkplug::DataType::property_kinds(),
                )
                .with_metric_codes(kyubi_sparkplug::DataType::codes()),
            samples: Sources::shipped(),
        })
    }

    /// The loading path of this output's write profiles.
    pub fn formats(&self) -> &Formats {
        &self.formats
    }

    /// The reader of `log`'s records, with the sample sources read once at load.
    pub fn reader(&self, log: LogId) -> ReadContext {
        ReadContext::new(log, self.samples.clone())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use kyubi_clr::output::{Cell, ContractRef, OutputRecord, encode_metrics};
    use kyubi_core::{
        ChannelAddress, DeviceId, EdgeId, Envelope, MonoNs, RawReading, Record, RunId, SeqId,
        SourceChannel, TimestampMs,
    };

    fn layer() -> (OutputLayer, String) {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let read = |p: &str| std::fs::read_to_string(root.join(p)).unwrap();
        // The shipped common schema's shape: the context model the profile's paths resolve in.
        #[derive(serde::Deserialize)]
        struct Pack {
            shape: BTreeMap<String, Definition>,
        }
        let model = toml::from_str::<Pack>(&read("context/schema/common.toml"))
            .unwrap()
            .shape;
        let layer = OutputLayer::load(
            &read("config/output-formats.toml"),
            &root.join("context/languages"),
            model,
        )
        .unwrap();
        (layer, read("context/formats/sparkplug-b.toml"))
    }

    /// An output built through this root: the shipped Sparkplug profile loads under the codec's
    /// own datatypes, and a reading read through the root's reader encodes as its metric.
    #[test]
    fn a_sparkplug_output_is_built_through_the_root() {
        let (layer, text) = layer();
        let profile = layer.formats().load(text.as_bytes()).unwrap();
        let (encoding, payload) = kyubi_clr::seal::seal(&kyubi_clr::seal::Typed::I16(-2));
        let reading = RawReading {
            channel: SourceChannel {
                device: DeviceId::new("plc-1").unwrap(),
                adapter: "fixture".into(),
                address: ChannelAddress::new("a").unwrap(),
                encoding,
            },
            payload,
            run: RunId::new(1),
            t_wall: TimestampMs::new(2),
            t_mono: MonoNs::new(0),
            t_origin: Some(TimestampMs::new(1)),
            source_id: None,
            source_quality: None,
            late: None,
        };
        let log = LogId::raw(EdgeId::new("site").unwrap());
        let envelope = Envelope::seal(SeqId::FIRST, log.genesis(), Record::RawPayload(reading));
        let contract = ContractRef {
            name: "c".into(),
            version: 1,
        };
        let mut reader = layer.reader(log);
        let record = OutputRecord::from_envelope(&envelope, contract, &mut reader).unwrap();
        let metrics = encode_metrics(&record, &profile).unwrap();
        let m = &metrics.metrics()[0];
        assert_eq!((m.datatype(), m.value()), (Some("Int16"), &Cell::I16(-2)));
        assert_eq!(m.timestamp_ms(), Some(1));
    }

    /// A name the codec reads but never writes, and a Template, are refused when the profile
    /// loads through the root.
    #[test]
    fn the_root_refuses_a_datatype_the_codec_writes_no_value_as() {
        let (layer, text) = layer();
        for name in ["File", "Template"] {
            let other = text.replace("time = \"DateTime\"", &format!("time = \"{name}\""));
            assert!(matches!(
                layer.formats().load(other.as_bytes()),
                Err(kyubi_clr::Error::Document(
                    "a metric datatype name is not one the codec writes"
                ))
            ));
        }
    }
}
