//! File names inside a WAL directory (ADR 0003).
//!
//! ```text
//! <wal dir>/
//!   LOCK
//!   MANIFEST
//!   ACKED                              last acknowledged head
//!   MANIFEST.tmp, ACKED.tmp            being replaced; never authoritative
//!   00000000000000000001.seg          segment, named by its first id (20 digits)
//!   00000000000000000001.seg.tmp      segment being created, before rename
//!   quarantine/20251029T120000.123Z-00000000000000000001.torn
//! ```
//!
//! Twenty digits hold any `u64`, so segment names sort in id order.

use selvedge_core::{SeqId, TimestampMs};

/// The lock file that keeps a second writer out.
pub const LOCK_FILE: &str = "LOCK";
/// The manifest file.
pub const MANIFEST_FILE: &str = "MANIFEST";
/// The manifest while it is being created.
pub const MANIFEST_TEMP_FILE: &str = "MANIFEST.tmp";
/// The acknowledged head, stored outside the segments.
pub const ACKED_FILE: &str = "ACKED";
/// The acknowledged head while it is being replaced.
pub const ACKED_TEMP_FILE: &str = "ACKED.tmp";
/// The directory torn tails are copied to before truncation.
pub const QUARANTINE_DIR: &str = "quarantine";

const SEGMENT_SUFFIX: &str = ".seg";
const TEMP_SUFFIX: &str = ".seg.tmp";
const DIGITS: usize = 20;

/// The file name of the segment starting at `first`.
pub fn segment_file_name(first: SeqId) -> String {
    format!("{:020}{SEGMENT_SUFFIX}", first.get())
}

/// The temporary name a segment has until its header is synced and it is renamed.
pub fn temp_segment_file_name(first: SeqId) -> String {
    format!("{:020}{TEMP_SUFFIX}", first.get())
}

/// The first id of a segment, if `name` is exactly a segment file name.
pub fn parse_segment_file_name(name: &str) -> Option<SeqId> {
    parse_digits(name.strip_suffix(SEGMENT_SUFFIX)?)
}

/// The first id of a temporary segment, if `name` is exactly one.
pub fn parse_temp_segment_file_name(name: &str) -> Option<SeqId> {
    parse_digits(name.strip_suffix(TEMP_SUFFIX)?)
}

fn parse_digits(digits: &str) -> Option<SeqId> {
    if digits.len() != DIGITS || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    SeqId::new(digits.parse().ok()?).ok()
}

/// The quarantine file name for a torn tail of segment `segment`, found at `at`:
/// `<UTC time, ISO 8601 basic, milliseconds>-<segment file name>.torn`.
pub fn quarantine_file_name(at: TimestampMs, segment: SeqId) -> String {
    format!("{}-{:020}.torn", utc_basic(at), segment.get())
}

/// `YYYYMMDDThhmmss.mmmZ` for a millisecond Unix timestamp.
fn utc_basic(at: TimestampMs) -> String {
    let ms = at.get();
    let secs = ms.div_euclid(1000);
    let millis = ms.rem_euclid(1000);
    let days = secs.div_euclid(86_400);
    let tod = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}{m:02}{d:02}T{:02}{:02}{:02}.{millis:03}Z",
        tod / 3600,
        tod % 3600 / 60,
        tod % 60
    )
}

/// Proleptic Gregorian date for days since 1970-01-01
/// (Howard Hinnant's `civil_from_days`).
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seq(n: u64) -> SeqId {
        SeqId::new(n).unwrap()
    }

    #[test]
    fn segment_names() {
        assert_eq!(segment_file_name(SeqId::FIRST), "00000000000000000001.seg");
        assert_eq!(segment_file_name(seq(52_817)), "00000000000000052817.seg");
        assert_eq!(segment_file_name(seq(u64::MAX)), "18446744073709551615.seg");
        assert_eq!(
            temp_segment_file_name(SeqId::FIRST),
            "00000000000000000001.seg.tmp"
        );
    }

    #[test]
    fn names_round_trip_and_sort_in_id_order() {
        let ids = [1, 2, 9, 10, 99, 52_817, 1 << 40, u64::MAX];
        let mut names: Vec<String> = ids.iter().map(|&n| segment_file_name(seq(n))).collect();
        for (name, &n) in names.iter().zip(&ids) {
            assert_eq!(parse_segment_file_name(name), Some(seq(n)));
            assert_eq!(
                parse_temp_segment_file_name(&format!("{name}.tmp")),
                Some(seq(n))
            );
        }
        let sorted = names.clone();
        names.sort();
        assert_eq!(names, sorted);
    }

    #[test]
    fn other_names_are_not_segments() {
        for name in [
            "LOCK",
            "MANIFEST",
            "quarantine",
            "00000000000000000000.seg",
            "0000000000000000001.seg",
            "000000000000000000001.seg",
            "0000000000000000000a.seg",
            "+0000000000000000001.seg",
            "00000000000000000001.SEG",
            "00000000000000000001.seg.tmp",
            "00000000000000000001",
            "99999999999999999999.seg",
        ] {
            assert_eq!(parse_segment_file_name(name), None, "{name}");
        }
        assert_eq!(
            parse_temp_segment_file_name("00000000000000000001.seg"),
            None
        );
    }

    #[test]
    fn quarantine_names() {
        assert_eq!(
            quarantine_file_name(TimestampMs::new(1_761_739_200_123), SeqId::FIRST),
            "20251029T120000.123Z-00000000000000000001.torn"
        );
        assert_eq!(
            quarantine_file_name(TimestampMs::new(0), seq(7)),
            "19700101T000000.000Z-00000000000000000007.torn"
        );
        assert_eq!(
            quarantine_file_name(TimestampMs::new(-1), seq(7)),
            "19691231T235959.999Z-00000000000000000007.torn"
        );
        assert_eq!(
            quarantine_file_name(TimestampMs::new(951_782_400_000), seq(7)),
            "20000229T000000.000Z-00000000000000000007.torn"
        );
    }
}
