//! Captured reporting policy, with centrally owned pack defaults and bounded site overrides.
use kyubi_context::{behaviour::unit_pack::Units, naming_pack::Selection};
use kyubi_core::{ChannelId, PayloadEncoding, SourceChannel};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    num::{NonZeroU64, NonZeroUsize},
    path::Path,
};

const SHIPPED: &str = include_str!("../../../../config/reporting.toml");
/// The full site reporting policy is a component-owned pack, never a fallback on store errors.
pub const FILE: &str = "reporting.toml";
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Band {
    pub absolute: f64,
    pub percent: f64,
    pub heartbeat_ms: NonZeroU64,
    pub unit: Option<String>,
    pub measure: Option<String>,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    pub points: NonZeroUsize,
    pub compare_bytes: NonZeroUsize,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pack {
    defaults: Band,
    limits: Limits,
}
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct BandEdit {
    absolute: Option<f64>,
    percent: Option<f64>,
    heartbeat_ms: Option<NonZeroU64>,
    unit: Option<String>,
    measure: Option<String>,
}
impl BandEdit {
    fn apply(self, base: &mut Band) {
        if let Some(v) = self.absolute {
            base.absolute = v;
        }
        if let Some(v) = self.percent {
            base.percent = v;
        }
        if let Some(v) = self.heartbeat_ms {
            base.heartbeat_ms = v;
        }
        if let Some(v) = self.unit {
            base.unit = Some(v);
        }
        if let Some(v) = self.measure {
            base.measure = Some(v);
        }
    }
}
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct LimitEdit {
    points: Option<NonZeroUsize>,
    compare_bytes: Option<NonZeroUsize>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Point {
    device: String,
    adapter: String,
    address: String,
    #[serde(flatten)]
    band: BandEdit,
}
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Site {
    defaults: Option<BandEdit>,
    limits: Option<LimitEdit>,
    units: Option<Selection>,
    #[serde(default)]
    point: Vec<Point>,
}
/// One validated policy captured at run start. Every receipt names its sealed policy digest.
pub struct Policy {
    pub defaults: Band,
    pub limits: Limits,
    pub points: BTreeMap<ChannelId, Band>,
    pub units: Units,
    pub evidence: Vec<u8>,
    pub digest: kyubi_core::Hash32,
}
impl Policy {
    pub fn load(
        config: &Path,
        bytes: NonZeroUsize,
        admission: kyubi_adapter_contract::configuration::AdmissionPolicy,
    ) -> anyhow::Result<Self> {
        let defaults: Pack = toml::from_str(SHIPPED)
            .map_err(|_| anyhow::anyhow!("invalid bundled reporting policy"))?;
        let path = config.with_file_name(FILE);
        let site = match kyubi_fs::read_bounded(&path, bytes) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e.into()),
        };
        Self::from_text(
            &site,
            config.parent().unwrap_or(Path::new(".")),
            bytes,
            admission,
            defaults,
        )
    }
    fn from_text(
        site: &[u8],
        beside: &Path,
        bytes: NonZeroUsize,
        admission: kyubi_adapter_contract::configuration::AdmissionPolicy,
        mut pack: Pack,
    ) -> anyhow::Result<Self> {
        let edit: Site = if site.is_empty() {
            Site::default()
        } else {
            toml::from_str(
                std::str::from_utf8(site)
                    .map_err(|_| anyhow::anyhow!("reporting policy must be UTF-8"))?,
            )
            .map_err(|_| anyhow::anyhow!("reporting policy has invalid TOML, fields or values"))?
        };
        if let Some(edit) = edit.defaults {
            edit.apply(&mut pack.defaults);
        }
        if let Some(edit) = edit.limits {
            if let Some(v) = edit.points {
                pack.limits.points = v;
            }
            if let Some(v) = edit.compare_bytes {
                pack.limits.compare_bytes = v;
            }
        }
        anyhow::ensure!(
            pack.limits.points.get() <= admission.max_capacity.get()
                && pack.limits.compare_bytes.get() <= admission.max_database_bytes.get(),
            "reporting limits exceed configured admission"
        );
        fn check(
            band: &Band,
            admission: kyubi_adapter_contract::configuration::AdmissionPolicy,
        ) -> anyhow::Result<()> {
            anyhow::ensure!(
                band.absolute.is_finite()
                    && band.absolute >= 0.0
                    && band.percent.is_finite()
                    && band.percent >= 0.0
                    && band.heartbeat_ms.get() <= admission.max_timer_ms.get(),
                "invalid reporting deadband or heartbeat"
            );
            anyhow::ensure!(
                band.absolute == 0.0 || band.unit.as_ref().is_some_and(|u| !u.trim().is_empty()),
                "a nonzero absolute deadband requires its engineering unit"
            );
            anyhow::ensure!(
                [band.unit.as_deref(), band.measure.as_deref()]
                    .into_iter()
                    .flatten()
                    .all(|v| !v.trim().is_empty() && !v.chars().any(char::is_control)),
                "invalid reporting unit or measure"
            );
            Ok(())
        }
        check(&pack.defaults, admission)?;
        let mut points = BTreeMap::new();
        for point in edit.point {
            anyhow::ensure!(
                points.len() < pack.limits.points.get(),
                "point overrides exceed reporting state capacity"
            );
            // Encoding is excluded from SourceChannel identity; opaque here declares no driver.
            let channel = SourceChannel {
                device: kyubi_core::DeviceId::new(point.device)
                    .map_err(|_| anyhow::anyhow!("invalid reporting point identity"))?,
                adapter: point.adapter,
                address: kyubi_core::ChannelAddress::new(point.address)
                    .map_err(|_| anyhow::anyhow!("invalid reporting point address"))?,
                encoding: PayloadEncoding::Bytes,
            };
            channel
                .validate()
                .map_err(|_| anyhow::anyhow!("invalid reporting adapter identity"))?;
            let mut band = pack.defaults.clone();
            point.band.apply(&mut band);
            check(&band, admission)?;
            anyhow::ensure!(
                points.insert(channel.id(), band).is_none(),
                "duplicate reporting point override"
            );
        }
        let mut selection = edit.units.unwrap_or_default();
        if let Some(folder) = selection.directory.as_mut()
            && !folder.is_absolute()
        {
            *folder = beside.join(&*folder);
        }
        let units = Units::load(&selection, bytes).map_err(anyhow::Error::msg)?;
        // Capture validated effective data, not file text/comments or local paths.
        // This is sufficient to explain the thresholds without preserving accidental secrets.
        let measures: std::collections::BTreeSet<_> = std::iter::once(&pack.defaults)
            .chain(points.values())
            .filter_map(|b| b.measure.as_deref())
            .collect();
        let unit_data: Vec<_> = measures
            .into_iter()
            .flat_map(|measure| {
                units
                    .of(measure)
                    .map(move |unit| (measure, unit.code.as_str(), unit.factor, unit.offset))
            })
            .collect();
        let point_data: BTreeMap<_, _> = points
            .iter()
            .map(|(id, band)| (id.to_string(), band))
            .collect();
        let evidence = serde_json::to_vec(&(&pack.defaults, &pack.limits, point_data, unit_data))?;
        anyhow::ensure!(
            evidence.len() <= bytes.get(),
            "captured reporting policy exceeds its byte budget"
        );
        let mut hash = kyubi_core::Encoder::new(b"kyubi/reporting-policy/v1");
        hash.bytes(&evidence);
        Ok(Self {
            defaults: pack.defaults,
            limits: pack.limits,
            points,
            units,
            evidence,
            digest: hash.finish(),
        })
    }
    pub fn band(&self, point: ChannelId) -> &Band {
        self.points.get(&point).unwrap_or(&self.defaults)
    }
    /// The affine conversion supplied by the selected unit pack; no unit vocabulary is code.
    pub fn scale(&self, band: &Band, source: Option<&str>) -> Option<(f64, f64, f64)> {
        let source = source.or(band.unit.as_deref());
        if band.absolute == 0.0 && band.measure.is_none() {
            return Some((1.0, 0.0, 0.0));
        }
        let absolute = band.unit.as_deref();
        if let Some(measure) = band.measure.as_deref() {
            let incoming = self
                .units
                .of(measure)
                .find(|u| Some(u.code.as_str()) == source)?;
            let threshold = if band.absolute == 0.0 {
                0.0
            } else {
                band.absolute
                    * self
                        .units
                        .of(measure)
                        .find(|u| Some(u.code.as_str()) == absolute)?
                        .factor
            };
            return Some((incoming.factor, incoming.offset, threshold));
        }
        (source == absolute).then_some((1.0, 0.0, band.absolute))
    }
}
