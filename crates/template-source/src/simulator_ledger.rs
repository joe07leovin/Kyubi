//! Passive witness for the disposable simulator only. Never used by the adapter.
use std::io::{self, Write};
use std::num::NonZeroU64;

pub(super) struct Witness {
    file: std::fs::File,
    channel: String,
    maximum: u64,
    bytes: u64,
    highest: u64,
}
impl Witness {
    pub(super) fn environment() -> Result<Option<Self>, String> {
        let Some(path) = std::env::var_os("KYUBI_SIMULATOR_LEDGER") else {
            return Ok(None);
        };
        let channel =
            std::env::var("KYUBI_SIMULATOR_CHANNEL").map_err(|_| "Missing witness channel")?;
        let maximum = std::env::var("KYUBI_SIMULATOR_LEDGER_BYTES")
            .map_err(|_| "Missing witness byte budget")?
            .parse::<NonZeroU64>()
            .map_err(|_| "Invalid witness byte budget")?;
        Self::open(std::path::Path::new(&path), channel, maximum.get())
            .map(Some)
            .map_err(|e| e.to_string())
    }
    fn open(path: &std::path::Path, channel: String, maximum: u64) -> io::Result<Self> {
        Ok(Self {
            file: std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(path)?,
            channel,
            maximum,
            bytes: 0,
            highest: 0,
        })
    }
    pub(super) fn sent(&mut self, value: u64, queue: bool) -> io::Result<()> {
        // One shared JSONL witness format; a retransmission is an attempt at the
        // same queue event, not a newly generated value. No confirmation is consulted.
        let time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(io::Error::other)?;
        let time_ms = i64::try_from(time.as_millis()).map_err(io::Error::other)?;
        let mut bytes = serde_json::to_vec(&serde_json::json!({
            "channel":self.channel,"value":value,"replayed":queue && value<=self.highest,"time_ms":time_ms
        }))?;
        bytes.push(b'\n');
        let length = u64::try_from(bytes.len()).map_err(io::Error::other)?;
        if self.bytes.saturating_add(length) > self.maximum {
            return Err(io::Error::other(
                "Simulator sent-ledger byte budget exhausted",
            ));
        }
        self.file.write_all(&bytes)?;
        self.file.flush()?;
        self.bytes += length;
        self.highest = self.highest.max(value);
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    #[test]
    fn witness_is_append_only_bounded_and_distinguishes_queue_retransmission() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sent.jsonl");
        let mut witness = Witness::open(&path, "source/point".into(), 1024).unwrap();
        witness.sent(1, true).unwrap();
        witness.sent(1, true).unwrap();
        witness.sent(2, true).unwrap();
        let values: Vec<serde_json::Value> = std::fs::read_to_string(&path)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(
            values
                .iter()
                .map(|v| v["replayed"].as_bool().unwrap())
                .collect::<Vec<_>>(),
            [false, true, false]
        );
        assert!(Witness::open(&path, "other".into(), 1024).is_err());
        let before = std::fs::read(&path).unwrap();
        witness.maximum = witness.bytes;
        assert!(witness.sent(3, true).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}
