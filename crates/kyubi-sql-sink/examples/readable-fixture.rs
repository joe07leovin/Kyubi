//! Generate a deterministic, signed-reading fixture for remote query checks.
#![allow(clippy::unwrap_used)]
use kyubi_core::*;
fn main() {
    let directory = std::path::PathBuf::from(std::env::args_os().nth(1).unwrap());
    std::fs::create_dir_all(&directory).unwrap();
    let mut chain = Chain::new(LogId::raw(EdgeId::new("pbg-salts-edge01").unwrap()));
    for n in 1..=3 {
        let record = Record::RawPayload(RawReading {
            channel: SourceChannel {
                device: DeviceId::new("fixture").unwrap(),
                adapter: "fixture".into(),
                address: ChannelAddress::new("temperature").unwrap(),
                encoding: PayloadEncoding::I64Be,
            },
            payload: Payload::from((20_i64 + n).to_be_bytes().to_vec()),
            run: RunId::new(1),
            t_wall: TimestampMs::new(1_700_000_000_000 + n),
            t_mono: MonoNs::new(n as u64),
            t_origin: Some(TimestampMs::new(1_700_000_000_000 + n)),
            source_id: None,
            source_quality: Some(SourceQuality {
                class: QualityClass::Good,
                native: None,
            }),
            late: None,
        });
        std::fs::write(
            directory.join(format!("sealed-{n}.bin")),
            chain.append(record).unwrap().to_bytes(),
        )
        .unwrap();
    }
}
