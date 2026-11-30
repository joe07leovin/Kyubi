//! Free space on a volume, behind one port, and the reserve gate with hysteresis (hole 57).
//!
//! The port is what a writer is given; the system implementation measures the real volume
//! ([`crate::volume_bytes`]: `statvfs` on Unix, `GetDiskFreeSpaceExW` on Windows), tests give a
//! fake. The gate turns measurements into one decision: below the reserve intake pauses, and it
//! resumes only once the reserve and a margin are free again, so it does not flap.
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
}

/// The machine's own volumes.
#[derive(Debug, Default, Clone, Copy)]
pub struct System;

impl FreeSpace for System {
    fn measure(&self, directory: &Path) -> io::Result<VolumeBytes> {
        crate::volume_bytes(directory)
    }
}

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
}

/// The reserve's state: open or paused, changed only by a measurement.
#[derive(Debug, Clone)]
pub struct Gate {
    reserve: Reserve,
    paused: bool,
    last: Option<VolumeBytes>,
}

impl Gate {
    /// An open gate keeping `reserve`.
    pub fn new(reserve: Reserve) -> Self {
        Self {
            reserve,
            paused: false,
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
                self.paused = false;
                return Change::Resumed;
            }
        } else if volume.available < self.reserve.floor(volume.total) {
            self.paused = true;
            return Change::Paused;
        }
        Change::None
    }

    /// The disk said it is full (a write failed with no space): pause at once, whatever the
    /// last measurement said. Returns whether this paused an open gate.
    pub fn full(&mut self) -> bool {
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
    fn a_full_disk_pauses_at_once_and_a_measurement_resumes() {
        let mut gate = Gate::new(RESERVE);
        assert!(gate.full());
        assert!(!gate.full(), "already paused");
        assert_eq!(gate.observe(volume(149)), Change::None);
        assert_eq!(gate.observe(volume(900)), Change::Resumed);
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
