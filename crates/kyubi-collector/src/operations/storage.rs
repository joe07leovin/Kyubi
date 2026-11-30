//! One bounded probe worker; a blocked mount cannot stall status capture or quit.
use kyubi_adapter_contract::operations::StorageObservation;
use kyubi_wal::WalReader;
use std::sync::mpsc::{self, Receiver, SyncSender};

pub(super) struct Worker {
    request: SyncSender<()>,
    response: Receiver<StorageObservation>,
    pending: bool,
    last: Option<StorageObservation>,
}
impl Worker {
    pub(super) fn start(reader: WalReader, clock: crate::engine_ports::Clock) -> Option<Self> {
        Self::with_probe(move || {
            let measured = kyubi_fs::volume_bytes(reader.directory());
            StorageObservation {
                at_ms: clock.now().get(),
                wal_segment_bytes: reader.live_segment_bytes(),
                total_bytes: measured.as_ref().ok().map(|v| v.total),
                free_bytes: measured.as_ref().ok().map(|v| v.free),
                available_bytes: measured.as_ref().ok().map(|v| v.available),
                unavailable: measured
                    .err()
                    .map(|e| format!("Storage measurement unavailable: {e}")),
                intake_paused_since_ms: None,
                reserve_bytes: None,
                set_aside_values: None,
            }
        })
    }
    fn with_probe(mut probe: impl FnMut() -> StorageObservation + Send + 'static) -> Option<Self> {
        let (request, requests) = mpsc::sync_channel(1);
        let (responses, response) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("kyubi-storage-observation".into())
            .spawn(move || {
                while requests.recv().is_ok() {
                    let observation = probe();
                    if responses.send(observation).is_err() {
                        break;
                    }
                }
            })
            .ok()?;
        Some(Self {
            request,
            response,
            pending: false,
            last: None,
        })
    }
    pub(super) fn sample(&mut self) -> Option<StorageObservation> {
        if let Ok(value) = self.response.try_recv() {
            self.last = Some(value);
            self.pending = false;
        }
        if !self.pending && self.request.try_send(()).is_ok() {
            self.pending = true;
        }
        self.last.clone()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    #[test]
    fn blocked_probe_has_one_owner_and_dropping_worker_does_not_join_it() {
        let (entered, wait_entered) = mpsc::sync_channel(1);
        let (release, wait_release) = mpsc::sync_channel(1);
        let count = Arc::new(AtomicUsize::new(0));
        let observed = count.clone();
        let mut worker = Worker::with_probe(move || {
            observed.fetch_add(1, Ordering::SeqCst);
            entered.send(()).unwrap();
            wait_release.recv().unwrap();
            StorageObservation {
                at_ms: 1,
                wal_segment_bytes: None,
                total_bytes: None,
                free_bytes: None,
                available_bytes: None,
                unavailable: Some("fixture".into()),
                intake_paused_since_ms: None,
                reserve_bytes: None,
                set_aside_values: None,
            }
        })
        .unwrap();
        assert!(worker.sample().is_none());
        wait_entered
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        for _ in 0..1_000 {
            assert!(worker.sample().is_none());
        }
        assert_eq!(count.load(Ordering::SeqCst), 1);
        drop(worker);
        // A joining destructor would deadlock before this release.
        release.send(()).unwrap();
    }
}
