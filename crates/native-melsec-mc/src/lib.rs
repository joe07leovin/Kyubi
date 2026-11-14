//! Read-only plant source. Protocol implementation stays in this package.
use kyubi_plant_source::Documents;
/// Package-owned forms, limits and compatibility.
pub static DOCUMENTS: Documents = Documents {
    setup: include_str!("../../../connectors/native-melsec-mc/setup.toml"),
    policy: include_str!("../../../connectors/native-melsec-mc/policy.toml"),
    versions: include_str!("../../../connectors/native-melsec-mc/versions.toml"),
    rating: include_str!("../../../connectors/native-melsec-mc/rating.toml"),
    events: false,
};
/// Standard installed package inventory.
pub fn manifest(
    path: String,
    hash: String,
    bytes: u64,
) -> Result<kyubi_core::adapter::AdapterManifest, String> {
    DOCUMENTS.manifest(path, hash, bytes)
}
/// Immutable package budgets.
pub fn policy() -> Result<kyubi_plant_source::Policy, String> {
    DOCUMENTS.policy()
}
/// Bounded native source backend.
pub type Native = kyubi_plant_source::Native<Peer>;
/// Serve the existing source exchange; there are no write operations.
pub async fn run(args: &[String]) -> Result<(), String> {
    kyubi_plant_source::serve::<Peer>(args).await
}
use async_trait::async_trait;
use kyubi_core::{
    adapter_source::*, adapter_versions::PeerVersion, connection_setup::SetupDraft,
    credentials::CredentialValues,
};
use kyubi_plant_source::{Driver, config, disconnected, reading};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
#[derive(serde::Deserialize)]
struct McPolicy {
    monitor_ticks: u16,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Device {
    code: u8,
    bit: bool,
    radix: u32,
    maximum: u32,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Devices {
    public_reference: String,
    device: std::collections::BTreeMap<String, Device>,
}
impl Devices {
    #[cfg(test)]
    fn parse(text: &str) -> Result<Self, SourceFailure> {
        Self::validate(toml::from_str(text).map_err(config)?)
    }
    fn validate(table: Self) -> Result<Self, SourceFailure> {
        if table.public_reference.is_empty()
            || table.device.is_empty()
            || table.device.iter().any(|(name, d)| {
                name.is_empty()
                    || name.contains(':')
                    || !(2..=36).contains(&d.radix)
                    || d.maximum > 0xffffff
            })
        {
            return Err(SourceFailure::Configuration);
        }
        Ok(table)
    }
    fn point(&self, address: &str) -> Result<(u8, u32, bool), SourceFailure> {
        let (kind, value) = address
            .split_once(':')
            .ok_or(SourceFailure::Configuration)?;
        let d = self.device.get(kind).ok_or(SourceFailure::Configuration)?;
        let offset = u32::from_str_radix(value, d.radix).map_err(config)?;
        if offset > d.maximum {
            return Err(SourceFailure::Configuration);
        }
        Ok((d.code, offset, d.bit))
    }
}
fn devices() -> Result<Devices, SourceFailure> {
    Devices::validate(
        kyubi_plant_source::document(
            "devices.toml",
            include_str!("../../../connectors/native-melsec-mc/devices.toml"),
        )
        .map_err(config)?,
    )
}
fn point(address: &str) -> Result<(u8, u32, bool), SourceFailure> {
    devices()?.point(address)
}
fn request(address: &str) -> Result<Vec<u8>, SourceFailure> {
    request_with(&devices()?, address)
}
fn request_with(devices: &Devices, address: &str) -> Result<Vec<u8>, SourceFailure> {
    let (code, offset, bit) = devices.point(address)?;
    let settings: McPolicy =
        kyubi_plant_source::document("policy.toml", DOCUMENTS.policy).map_err(config)?;
    let mut data = settings.monitor_ticks.to_le_bytes().to_vec();
    data.extend(0x0401u16.to_le_bytes());
    data.extend(u16::from(bit).to_le_bytes());
    data.extend(&offset.to_le_bytes()[..3]);
    data.push(code);
    data.extend(1u16.to_le_bytes());
    let mut frame = vec![0x50, 0, 0, 0xff, 0xff, 3, 0];
    frame.extend(u16::try_from(data.len()).map_err(config)?.to_le_bytes());
    frame.extend(data);
    Ok(frame)
}
fn decode(address: &str, header: &[u8], data: &[u8]) -> Result<Vec<u8>, SourceFailure> {
    if header.len() != 9
        || header[..7] != [0xd0, 0, 0, 0xff, 0xff, 3, 0]
        || usize::from(u16::from_le_bytes([header[7], header[8]])) != data.len()
        || data.len() < 2
        || data[..2] != [0, 0]
    {
        return Err(SourceFailure::Disconnected);
    }
    let (_, _, bit) = point(address)?;
    if bit {
        if data.len() != 3 || !matches!(data[2], 0 | 0x10) {
            return Err(SourceFailure::Configuration);
        }
        Ok(vec![u8::from(data[2] == 0x10)])
    } else {
        if data.len() != 4 {
            return Err(SourceFailure::Configuration);
        }
        Ok(u16::from_le_bytes([data[2], data[3]])
            .to_be_bytes()
            .to_vec())
    }
}
/// One SLMP 3E binary TCP session, restricted to device read command 0401.
pub struct Peer {
    stream: tokio::net::TcpStream,
}
impl Peer {
    async fn read(&mut self, address: &str) -> Result<Vec<u8>, SourceFailure> {
        let p = policy().map_err(config)?;
        let frame = request(address)?;
        tokio::time::timeout(
            std::time::Duration::from_millis(p.timeout_ms.get()),
            async {
                self.stream.write_all(&frame).await.map_err(disconnected)?;
                let mut header = [0u8; 9];
                self.stream
                    .read_exact(&mut header)
                    .await
                    .map_err(disconnected)?;
                let length = usize::from(u16::from_le_bytes([header[7], header[8]]));
                if length > p.frame_bytes.get() {
                    return Err(SourceFailure::Budget);
                }
                let mut data = vec![0; length];
                self.stream
                    .read_exact(&mut data)
                    .await
                    .map_err(disconnected)?;
                decode(address, &header, &data)
            },
        )
        .await
        .map_err(|_| SourceFailure::Disconnected)?
    }
}
#[async_trait]
impl Driver for Peer {
    fn documents() -> &'static Documents {
        &DOCUMENTS
    }
    fn channels(s: &SetupDraft) -> Result<Vec<WireChannel>, SourceFailure> {
        DOCUMENTS
            .points(s)?
            .iter()
            .map(|a| {
                let (_, _, bit) = point(a)?;
                DOCUMENTS.channel(a, if bit { "bool" } else { "u16be" })
            })
            .collect()
    }
    async fn open(
        s: &SetupDraft,
        c: &CredentialValues,
    ) -> Result<(Self, Vec<PeerVersion>), SourceFailure> {
        if !c.is_empty() {
            return Err(SourceFailure::Configuration);
        }
        let channels = Self::channels(s)?;
        let mut peer = Self {
            stream: kyubi_plant_source::tcp(&s.values["endpoint"], &policy().map_err(config)?)
                .await?,
        };
        peer.read(&channels[0].address).await?;
        Ok((
            peer,
            vec![PeerVersion {
                label: "SLMP framing".into(),
                version: Some("3E-binary".into()),
            }],
        ))
    }
    async fn poll(&mut self, selected: &[WireChannel]) -> Result<Vec<WireEvent>, SourceFailure> {
        let mut events = vec![];
        for ch in selected {
            events.push(reading(
                ch.clone(),
                self.read(&ch.address).await?,
                None,
                None,
                None,
            ));
        }
        Ok(events)
    }
}
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    #[test]
    fn request_is_3e_batch_read_not_a_write() {
        let r = request("D:100").unwrap();
        assert_eq!(&r[..9], &[0x50, 0, 0, 0xff, 0xff, 3, 0, 12, 0]);
        assert_eq!(&r[11..15], &[1, 4, 0, 0]);
        assert_eq!(&r[15..], &[100, 0, 0, 0xa8, 1, 0]);
        let b = request("M:7").unwrap();
        assert_eq!(&b[13..15], &[1, 0]);
    }
    #[test]
    fn words_and_bit_nibbles_decode_without_inventing_time() {
        assert_eq!(
            decode(
                "D:0",
                &[0xd0, 0, 0, 0xff, 0xff, 3, 0, 4, 0],
                &[0, 0, 0x34, 0x12]
            )
            .unwrap(),
            [0x12, 0x34]
        );
        assert_eq!(
            decode("M:0", &[0xd0, 0, 0, 0xff, 0xff, 3, 0, 3, 0], &[0, 0, 0x10]).unwrap(),
            [1]
        );
        assert!(decode("M:0", &[0xd0, 0, 0, 0xff, 0xff, 3, 0, 3, 0], &[0, 0, 0x11]).is_err());
    }
    #[test]
    fn bad_route_end_code_lengths_and_unknown_devices_fail() {
        for a in ["Y:0", "D:16777216", "D:-1", "D:1;write"] {
            assert!(request(a).is_err());
        }
        assert!(
            decode(
                "D:0",
                &[0xd0, 0, 0, 0xff, 0xff, 3, 0, 4, 0],
                &[0x51, 0xc0, 0, 0]
            )
            .is_err()
        );
        assert!(decode("D:0", &[0xd0, 0, 1, 0xff, 0xff, 3, 0, 4, 0], &[0, 0, 1, 2]).is_err());
    }
    #[test]
    fn another_device_family_is_a_data_row_including_its_radix() {
        let text = include_str!("../../../connectors/native-melsec-mc/devices.toml").to_owned()
            + "\nX = { code=156, bit=true, radix=16, maximum=8191 }\n";
        let table = Devices::parse(&text).unwrap();
        let frame = request_with(&table, "X:1a").unwrap();
        assert_eq!(&frame[13..15], &[1, 0]);
        assert_eq!(&frame[15..19], &[26, 0, 0, 156]);
        assert!(table.point("X:2000").is_err());
        assert!(Devices::parse(&text.replace("radix=16", "radix=1")).is_err());
        assert!(Devices::parse(&text.replace("maximum=8191", "maximum=16777216")).is_err());
    }
}
