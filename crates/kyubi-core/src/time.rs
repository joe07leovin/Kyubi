//! Timestamps and process runs.

/// One second, in milliseconds: the shared time unit for `TimestampMs` arithmetic.
pub const SECOND_MS: i64 = 1_000;
/// One minute, in milliseconds.
pub const MINUTE_MS: i64 = 60 * SECOND_MS;
/// One hour, in milliseconds.
pub const HOUR_MS: i64 = 60 * MINUTE_MS;
/// One day, in milliseconds.
pub const DAY_MS: i64 = 24 * HOUR_MS;

/// Wall-clock time in milliseconds since the Unix epoch, UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TimestampMs(i64);

impl TimestampMs {
    /// Wraps milliseconds since the Unix epoch.
    pub const fn new(ms: i64) -> Self {
        Self(ms)
    }

    /// Returns milliseconds since the Unix epoch.
    pub const fn get(self) -> i64 {
        self.0
    }
}

/// Identifies one run of the Kyubi process (a boot counter).
///
/// Incremented every time the process starts. It qualifies [`MonoNs`]:
/// monotonic readings are only comparable when they share a `RunId`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RunId(u64);

impl RunId {
    /// Wraps a run counter value.
    pub const fn new(run: u64) -> Self {
        Self(run)
    }

    /// Returns the run counter value.
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// Monotonic clock reading in nanoseconds, used for ordering and gap detection.
///
/// The monotonic clock restarts with the process, so two `MonoNs` values are
/// only comparable when they were taken in the same [`RunId`]. Across runs,
/// compare wall-clock [`TimestampMs`] instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MonoNs(u64);

impl MonoNs {
    /// Wraps a monotonic nanosecond reading.
    pub const fn new(ns: u64) -> Self {
        Self(ns)
    }

    /// Returns the nanosecond reading.
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// A half-open span of source time: `start` included, `end` excluded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TimeSpan {
    /// First millisecond in the span.
    pub start: TimestampMs,
    /// First millisecond after the span.
    pub end: TimestampMs,
}
