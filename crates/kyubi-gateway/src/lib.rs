//! Opt-in command gateway: approval, audit and readback over installed write
//! packages. It knows no protocol; packages declare what they can write, and
//! names, words and bounds come from layout data. Sources never gain a write.
pub mod business_evidence;
pub mod business_worker;
pub mod config;
/// Shared write suite every write package passes unchanged.
#[cfg(feature = "test-support")]
pub mod conformance;
pub mod intake;
pub mod layout;
pub mod observation;
pub mod package;
pub mod runtime;

/// Audit alarms are reported on standard error.
pub struct Alarms;
impl kyubi_core::AlarmSink for Alarms {
    fn raise(&self, alarm: kyubi_core::Alarm) {
        eprintln!("audit alarm: {alarm:?}");
    }
}
/// Gateway wall-clock time.
pub fn now() -> kyubi_core::TimestampMs {
    kyubi_core::TimestampMs::new(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
            .unwrap_or(i64::MIN),
    )
}

#[cfg(test)]
#[path = "../../../testdata/credential_provider.rs"]
mod credential_tests;
