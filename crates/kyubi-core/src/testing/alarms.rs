//! An `AlarmSink` that records what it is given.

use std::sync::{Arc, Mutex, PoisonError};

use crate::alarm::Alarm;
use crate::ports::AlarmSink;

/// Records raised alarms for assertions. Clones share one record.
#[derive(Debug, Clone, Default)]
pub struct RecordingAlarms(Arc<Mutex<Vec<Alarm>>>);

impl RecordingAlarms {
    /// An empty recorder.
    pub fn new() -> Self {
        Self::default()
    }

    /// Every alarm raised so far, in order.
    pub fn alarms(&self) -> Vec<Alarm> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl AlarmSink for RecordingAlarms {
    fn raise(&self, alarm: Alarm) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(alarm);
    }
}
