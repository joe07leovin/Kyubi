//! Feed sealed numeric readings into the profiler.
use crate::Profiler;
use kyubi_core::Envelope;
use kyubi_sealed_reader::{Feed, number};

impl Feed for Profiler {
    fn feed(&mut self, envelope: &Envelope) {
        feed(self, envelope);
    }
}

/// Profile one sealed record.
pub fn feed(profiler: &mut Profiler, envelope: &Envelope) {
    if let Some(n) = number(envelope) {
        profiler.observe(n.device, n.address, n.at_ms, n.value);
    }
}
