//! The one home of calendar arithmetic (architecture test): proleptic Gregorian dates from days
//! since 1970-01-01 and back (Howard Hinnant's algorithms), and the UTC text forms Kyubi writes.

/// One second, in milliseconds: the shared time units for millisecond arithmetic.
pub const SECOND_MS: i64 = 1_000;
/// One minute, in milliseconds.
pub const MINUTE_MS: i64 = 60 * SECOND_MS;
/// One hour, in milliseconds.
pub const HOUR_MS: i64 = 60 * MINUTE_MS;
/// One day, in milliseconds.
pub const DAY_MS: i64 = 24 * HOUR_MS;

/// Year, month (1-12) and day (1-31) of `days` since 1970-01-01.
pub fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// Days since 1970-01-01 of a year, month (1-12) and day.
pub fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = month + if month > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The parts of a time in milliseconds since 1970 (UTC): year, month, day, hour, minute,
/// second, millisecond.
pub fn parts_ms(ms: i64) -> (i64, i64, i64, i64, i64, i64, i64) {
    let (days, in_day) = (ms.div_euclid(DAY_MS), ms.rem_euclid(DAY_MS));
    let (year, month, day) = civil_from_days(days);
    let secs = in_day / 1_000;
    (
        year,
        month,
        day,
        secs / 3_600,
        secs % 3_600 / 60,
        secs % 60,
        in_day % 1_000,
    )
}

/// Parse the caller's format completely, without selecting a timezone or changing evidence.
#[cfg(feature = "calendar-time")]
pub fn parse_fields(
    text: &str,
    description: &[time::format_description::BorrowedFormatItem<'_>],
) -> Option<time::parsing::Parsed> {
    let mut fields = time::parsing::Parsed::new();
    fields
        .parse_items(text.as_bytes(), description)
        .ok()?
        .is_empty()
        .then_some(fields)
}

/// Validate calendar fields with a caller-selected offset, preserving a leap second's fraction.
#[cfg(feature = "calendar-time")]
pub fn instant(mut fields: time::parsing::Parsed) -> Option<time::OffsetDateTime> {
    let leap = fields.second() == Some(time::Time::MAX.second() + 1);
    if leap {
        fields.set_second(time::Time::MAX.second())?;
    }
    let at = time::OffsetDateTime::try_from(fields).ok()?;
    if leap {
        at.checked_add(time::Duration::SECOND)
    } else {
        Some(at)
    }
}

/// Unix milliseconds, flooring negative sub-millisecond values toward the earlier instant.
#[cfg(feature = "calendar-time")]
pub fn to_unix_millis(at: time::OffsetDateTime) -> Option<i64> {
    i64::try_from(
        at.unix_timestamp_nanos()
            .div_euclid(time::Duration::MILLISECOND.whole_nanoseconds()),
    )
    .ok()
}

/// Collapse whitespace for callers whose input format permits it; never use this as evidence.
#[cfg(feature = "calendar-time")]
pub fn normalized_whitespace(text: &str) -> String {
    let mut normalized = String::with_capacity(text.len());
    for word in text.split_whitespace() {
        if !normalized.is_empty() {
            normalized.push(' ');
        }
        normalized.push_str(word);
    }
    normalized
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_round_trip_over_the_years_kyubi_writes_and_beyond() {
        for days in (-800_000..3_000_000).step_by(37) {
            let (y, m, d) = civil_from_days(days);
            assert!((1..=12).contains(&m) && (1..=31).contains(&d), "{days}");
            assert_eq!(days_from_civil(y, m, d), days, "{y}-{m}-{d}");
        }
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
        assert_eq!(parts_ms(1_700_000_000_123), (2023, 11, 14, 22, 13, 20, 123));
        assert_eq!(parts_ms(-1), (1969, 12, 31, 23, 59, 59, 999));
    }
    #[cfg(feature = "calendar-time")]
    #[test]
    #[allow(clippy::unwrap_used)]
    fn calendar_fields_keep_leaps_negative_fractions_and_explicit_offsets() {
        const FORMAT: &[time::format_description::BorrowedFormatItem<'static>] = time::macros::format_description!(
            "[year]-[month]-[day] [hour]:[minute]:[second].[subsecond digits:1+]"
        );
        for (text, expected) in [
            ("2016-12-31 23:59:60.123456789", 1_483_228_800_123),
            ("1969-12-31 23:59:59.000000001", -1_000),
            ("1969-12-31 23:59:59.999999999", -1),
        ] {
            let mut fields = parse_fields(text, FORMAT).unwrap();
            assert!(instant(fields).is_none(), "the caller must supply the zone");
            fields.set_offset_hour(0).unwrap();
            assert_eq!(to_unix_millis(instant(fields).unwrap()), Some(expected));
        }
        let mut fields = parse_fields("2026-02-30 00:00:00.000", FORMAT).unwrap();
        fields.set_offset_hour(0).unwrap();
        assert!(instant(fields).is_none());
        assert!(parse_fields("2026-11-28 00:00:00.000 extra", FORMAT).is_none());
        let original = " 2026-11-28\t 00:00:00 ";
        assert_eq!(normalized_whitespace(original), "2026-11-28 00:00:00");
        assert_eq!(original, " 2026-11-28\t 00:00:00 ");
    }
}
