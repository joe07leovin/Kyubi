//! The guard's sealed result: what a watch said, or what the guard did, and why. A named kind
//! owned here (open record; no row in config/kinds.toml).
use kyubi_core::{DecodeError, Decoder, Encoder};

/// One thing the guard saw or did.
#[derive(Debug, Clone, PartialEq)]
pub struct HealthEvent {
    /// The watch (`memory`, `cpu`, `disk`, `lag:<engine>`), or `shed` for an action.
    pub watch: String,
    /// Its level (`ok`, `attention`, `short`, `not measured: …`), or the action (`paused maths`).
    pub said: String,
    /// What was measured, when it was.
    pub measured: Option<f64>,
    /// When, wall time, ms.
    pub at_ms: i64,
}

impl kyubi_core::RecordKind for HealthEvent {
    const NAMES: &'static [&'static str] = &["HealthEvent"];
    fn name(&self) -> &'static str {
        "HealthEvent"
    }
    fn encode_body(&self, enc: &mut Encoder) {
        enc.text(&self.watch).text(&self.said);
        match self.measured {
            Some(v) => enc.option_tag(true).u64(v.to_bits()),
            None => enc.option_tag(false),
        };
        enc.i64(self.at_ms);
    }
    fn decode_body(_: &str, _: u32, dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        let watch = dec.text()?.to_owned();
        let said = dec.text()?.to_owned();
        let measured = if dec.option_tag()? {
            Some(f64::from_bits(dec.u64()?))
        } else {
            None
        };
        Ok(Self {
            watch,
            said,
            measured,
            at_ms: dec.i64()?,
        })
    }
    fn check(&self) -> Result<(), String> {
        if self.watch.is_empty() || self.said.is_empty() {
            return Err("a health event names its watch and what it said".into());
        }
        Ok(())
    }
}

/// The primary's lease, renewed every `lease_ms`: its fencing number and who holds it. A standby
/// reading a copy of this log judges its age by when it saw it arrive, never by `at_ms`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeaseRenewed {
    /// The fencing number the primary holds.
    pub fence: u64,
    /// The box holding it.
    pub holder: String,
    /// When, the primary's wall time, ms (shown, never compared).
    pub at_ms: i64,
}

impl kyubi_core::RecordKind for LeaseRenewed {
    const NAMES: &'static [&'static str] = &["LeaseRenewed"];
    fn name(&self) -> &'static str {
        "LeaseRenewed"
    }
    fn encode_body(&self, enc: &mut Encoder) {
        enc.u64(self.fence).text(&self.holder).i64(self.at_ms);
    }
    fn decode_body(_: &str, _: u32, dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            fence: dec.u64()?,
            holder: dec.text()?.to_owned(),
            at_ms: dec.i64()?,
        })
    }
    fn check(&self) -> Result<(), String> {
        if self.holder.is_empty() || self.fence == 0 {
            return Err("a lease names its holder and a fencing number above 0".into());
        }
        Ok(())
    }
}

/// The owners of this crate's kinds, for a reader built by the composition root.
pub fn owners() -> Vec<Box<dyn kyubi_core::KindOwner>> {
    vec![
        kyubi_core::kinds::owner::<HealthEvent>(),
        kyubi_core::kinds::owner::<LeaseRenewed>(),
    ]
}
