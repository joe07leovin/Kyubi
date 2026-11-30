//! Free space on a volume, behind one port, and the reserve gate with hysteresis (hole 57).
//!
//! The port is what a writer is given; the system implementation measures the real volume
//! ([`crate::volume_bytes`]: `statvfs` on Unix, `GetDiskFreeSpaceExW` on Windows), tests give a
//! fake. The gate turns measurements into one decision: below the reserve intake pauses, and it
//! resumes only once the reserve and a margin are free again, so it does not flap. A pause from a
//! write the disk refused (or one whose volume cannot be measured) resumes only once a probe
//! write of the margin succeeds too: a quota, or a volume that says it has room it does not
//! give, keeps intake paused instead of resuming at every measurement.
use std::io;
use std::path::Path;

use crate::VolumeBytes;

/// Measures the volume that holds a directory.
pub trait FreeSpace: Send + Sync {
    /// The volume's byte counts.
    ///
    /// # Errors
    /// The volume cannot be measured.
    fn measure(&self, directory: &Path) -> io::Result<VolumeBytes>;

    /// Write `bytes` into a probe file in `directory`, synced, and remove it: whether the volume
    /// (and this account's quota on it) takes that much now.
    ///
    /// # Errors
    /// The write was refused; nothing of the probe is left behind.
    fn probe(&self, directory: &Path, bytes: u64) -> io::Result<()>;
}

/// The machine's own volumes.
#[derive(Debug, Default, Clone, Copy)]
pub struct System;

impl FreeSpace for System {
    fn measure(&self, directory: &Path) -> io::Result<VolumeBytes> {
        crate::volume_bytes(directory)
    }

    fn probe(&self, directory: &Path, bytes: u64) -> io::Result<()> {
        use std::io::Write as _;
        let path = directory.join(PROBE_FILE);
        let written = (|| {
            let mut file = std::fs::File::create(&path)?;
            let chunk = vec![0u8; PROBE_CHUNK];
            let mut left = bytes;
            while left > 0 {
                let n = usize::try_from(left).map_or(PROBE_CHUNK, |l| l.min(PROBE_CHUNK));
                file.write_all(&chunk[..n])?;
                left -= n as u64;
            }
            file.sync_all()
        })();
        let removed = match std::fs::remove_file(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        };
        written?;
        removed
    }
}

/// The probe file's name in the measured directory.
const PROBE_FILE: &str = ".kyubi-free-space-probe";
/// The probe's write size: the buffer, not a limit on what is probed.
const PROBE_CHUNK: usize = 64 * 1024;

/// How much free space is kept: the larger of a byte count and a share of the volume, and how
/// much more must be free before paused intake resumes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reserve {
    /// Bytes kept free.
    pub bytes: u64,
    /// Percent of the volume kept free (at most 100).
    pub percent: u32,
    /// Extra free bytes needed to resume.
    pub resume_margin: u64,
}

impl Reserve {
    /// The bytes kept free on a volume of `total` bytes.
    pub fn floor(&self, total: u64) -> u64 {
        let share = u128::from(total) * u128::from(self.percent.min(100)) / 100;
        self.bytes.max(u64::try_from(share).unwrap_or(u64::MAX))
    }

    /// The free bytes paused intake waits for.
    pub fn resume_at(&self, total: u64) -> u64 {
        self.floor(total).saturating_add(self.resume_margin)
    }
}

/// What a measurement changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// Nothing: still open, or still paused.
    None,
    /// Free space fell below the reserve: pause intake.
    Paused,
    /// Free space is back above the reserve and its margin: resume.
    Resumed,
    /// Paused by a refused write (or unmeasured), and a measurement shows the margin free (or
    /// there is none): write a probe of [`Gate::probe_bytes`] (bounded) and say how it went with
    /// [`Gate::probed`]; still paused until then.
    Probe,
}

/// The reserve's state: open or paused, changed only by a measurement.
#[derive(Debug, Clone)]
pub struct Gate {
    reserve: Reserve,
    paused: bool,
    /// The pause came from a write the disk refused: a measurement alone does not resume it.
    refused: bool,
    last: Option<VolumeBytes>,
}

impl Gate {
    /// An open gate keeping `reserve`.
    pub fn new(reserve: Reserve) -> Self {
        Self {
            reserve,
            paused: false,
            refused: false,
            last: None,
        }
    }

    /// Whether intake is paused.
    pub fn paused(&self) -> bool {
        self.paused
    }

    /// The last measurement, if any.
    pub fn last(&self) -> Option<VolumeBytes> {
        self.last
    }

    /// The reserve's floor for the last volume measured.
    pub fn floor(&self) -> Option<u64> {
        self.last.map(|v| self.reserve.floor(v.total))
    }

    /// The free bytes intake waits for when paused (the floor when open), for the last volume.
    pub fn threshold(&self) -> Option<u64> {
        self.last.map(|v| {
            if self.paused {
                self.reserve.resume_at(v.total)
            } else {
                self.reserve.floor(v.total)
            }
        })
    }

    /// Take a measurement; returns what it changed. Space available to this account counts,
    /// not space kept for the system's own users.
    pub fn observe(&mut self, volume: VolumeBytes) -> Change {
        self.last = Some(volume);
        if self.paused {
            if volume.available >= self.reserve.resume_at(volume.total) {
                if self.refused {
                    return Change::Probe;
                }
                self.paused = false;
                return Change::Resumed;
            }
        } else if volume.available < self.reserve.floor(volume.total) {
            self.paused = true;
            return Change::Paused;
        }
        Change::None
    }

    /// The volume could not be measured: a paused gate asks for a probe, so a pause still ends
    /// when measuring fails for good; an open gate stays open.
    pub fn unmeasured(&mut self) -> Change {
        if self.paused {
            Change::Probe
        } else {
            Change::None
        }
    }

    /// The bytes a probe writes: `at_most` (the caller's bound, one batch), never more than the
    /// resume margin, so a probe after a measurement showing the margin free stays above the
    /// reserve and never takes the room the reserve keeps for other stores.
    pub fn probe_bytes(&self, at_most: u64) -> u64 {
        self.reserve.resume_margin.min(at_most)
    }

    /// How the probe [`Change::Probe`] asked for went: written resumes a paused gate.
    pub fn probed(&mut self, written: bool) -> Change {
        if self.paused && written {
            self.paused = false;
            self.refused = false;
            Change::Resumed
        } else {
            Change::None
        }
    }

    /// The disk said it is full (a write failed with no space): pause at once, whatever the
    /// last measurement said, until a measurement shows the margin and a probe of it is
    /// written. Returns whether this paused an open gate.
    pub fn full(&mut self) -> bool {
        self.refused = true;
        !std::mem::replace(&mut self.paused, true)
    }
}

/// A store's write refused for lack of room, said by the store that owns it: which store, and
/// what that means for the change (each owner states its own outcome).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Full {
    /// The store, as a person names it.
    pub store: String,
    /// What happened to the change.
    pub outcome: String,
}

impl std::fmt::Display for Full {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "the disk holding the {} is full: {}",
            self.store, self.outcome
        )
    }
}

impl std::error::Error for Full {}

/// Whether an I/O error means the volume (or the account's quota on it) has no room.
pub fn is_full(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn volume(available: u64) -> VolumeBytes {
        VolumeBytes {
            total: 1000,
            free: available,
            available,
        }
    }

    const RESERVE: Reserve = Reserve {
        bytes: 100,
        percent: 5,
        resume_margin: 50,
    };

    #[test]
    fn the_larger_reserve_holds() {
        assert_eq!(RESERVE.floor(1000), 100);
        assert_eq!(RESERVE.floor(10_000), 500);
        assert_eq!(RESERVE.resume_at(10_000), 550);
        let all = Reserve {
            percent: 250,
            ..RESERVE
        };
        assert_eq!(
            all.floor(1000),
            1000,
            "a percent past 100 is the whole volume"
        );
    }

    #[test]
    fn pauses_below_the_reserve_and_resumes_only_past_its_margin() {
        let mut gate = Gate::new(RESERVE);
        assert_eq!(gate.observe(volume(500)), Change::None);
        assert_eq!(
            gate.observe(volume(100)),
            Change::None,
            "at the reserve is open"
        );
        assert_eq!(gate.observe(volume(99)), Change::Paused);
        assert!(gate.paused());
        assert_eq!(gate.threshold(), Some(150));
        // Space freed back to the reserve alone does not resume: no flapping.
        assert_eq!(gate.observe(volume(120)), Change::None);
        assert_eq!(gate.observe(volume(149)), Change::None);
        assert_eq!(gate.observe(volume(150)), Change::Resumed);
        assert!(!gate.paused());
        assert_eq!(gate.observe(volume(140)), Change::None);
    }

    #[test]
    fn a_refused_write_resumes_only_on_the_margin_measured_and_a_probe_written() {
        let mut gate = Gate::new(RESERVE);
        assert!(gate.full());
        assert!(!gate.full(), "already paused");
        assert_eq!(gate.observe(volume(149)), Change::None);
        // Room is reported, but a quota still refuses: no resume, at any number of checks.
        for _ in 0..3 {
            assert_eq!(gate.observe(volume(900)), Change::Probe);
            assert_eq!(gate.probed(false), Change::None);
            assert!(gate.paused());
        }
        assert_eq!(gate.probe_bytes(u64::MAX), 50, "never more than the margin");
        assert_eq!(gate.probe_bytes(20), 20, "bounded by the caller");
        assert_eq!(gate.observe(volume(900)), Change::Probe);
        assert_eq!(gate.probed(true), Change::Resumed);
        assert!(!gate.paused());
        // The next pause from a measurement resumes on a measurement alone.
        assert_eq!(gate.observe(volume(99)), Change::Paused);
        assert_eq!(gate.observe(volume(150)), Change::Resumed);
    }

    #[test]
    fn a_volume_that_cannot_be_measured_resumes_on_a_probe() {
        let mut gate = Gate::new(RESERVE);
        assert_eq!(gate.unmeasured(), Change::None, "open stays open");
        assert!(gate.full());
        assert_eq!(gate.unmeasured(), Change::Probe);
        assert_eq!(gate.probed(false), Change::None);
        assert_eq!(gate.unmeasured(), Change::Probe);
        assert_eq!(gate.probed(true), Change::Resumed);
        assert_eq!(gate.probed(true), Change::None, "an open gate stays open");
    }

    #[test]
    fn the_system_probe_writes_and_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        System.probe(dir.path(), 200_000).unwrap();
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        let missing = dir.path().join("missing");
        assert!(System.probe(&missing, 1).is_err());
    }

    #[test]
    fn full_and_quota_errors_are_full_others_are_not() {
        assert!(is_full(&io::Error::from(io::ErrorKind::StorageFull)));
        assert!(is_full(&io::Error::from(io::ErrorKind::QuotaExceeded)));
        assert!(!is_full(&io::Error::from(io::ErrorKind::PermissionDenied)));
    }

    #[test]
    fn the_system_port_measures_a_real_folder() {
        let dir = tempfile::tempdir().unwrap();
        let v = System.measure(dir.path()).unwrap();
        assert!(v.total > 0 && v.available <= v.total);
    }
}
