//! RFC 3339 text to and from integer Unix milliseconds, without a calendar dependency.
use crate::Error;
const DAY_MS: i64 = 86_400_000;
/// Days since 1970-01-01 of a proleptic Gregorian date.
fn days(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}
fn date(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}
fn month_days(year: i64, month: i64) -> i64 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}
fn number(text: &[u8]) -> Result<i64, Error> {
    if text.is_empty() || !text.iter().all(u8::is_ascii_digit) {
        return Err(Error::Wire("time requires RFC 3339 text"));
    }
    Ok(text.iter().fold(0, |n, d| n * 10 + i64::from(d - b'0')))
}
/// Parse `YYYY-MM-DDTHH:MM:SS[.fraction](Z|+HH:MM|-HH:MM)`; finer than ms is cut.
/// # Errors
/// The text is not RFC 3339 or names a date that does not exist.
pub(crate) fn parse(text: &str) -> Result<i64, Error> {
    let b = text.as_bytes();
    let bad = Error::Wire("time requires RFC 3339 text");
    if b.len() < 20
        || b[4] != b'-'
        || b[7] != b'-'
        || !matches!(b[10], b'T' | b't' | b' ')
        || b[13] != b':'
        || b[16] != b':'
    {
        return Err(bad);
    }
    let (year, month, day) = (number(&b[0..4])?, number(&b[5..7])?, number(&b[8..10])?);
    let (hour, minute, second) = (
        number(&b[11..13])?,
        number(&b[14..16])?,
        number(&b[17..19])?,
    );
    if !(1..=12).contains(&month)
        || day < 1
        || day > month_days(year, month)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return Err(Error::Wire("time names a date that does not exist"));
    }
    let mut at = 19;
    let mut ms = 0;
    if b[at] == b'.' {
        let start = at + 1;
        at = start;
        while at < b.len() && b[at].is_ascii_digit() {
            at += 1;
        }
        let digits = &b[start..at];
        if digits.is_empty() || digits.len() > 9 {
            return Err(bad);
        }
        let mut padded = [b'0'; 3];
        for (slot, digit) in padded.iter_mut().zip(digits) {
            *slot = *digit;
        }
        ms = number(&padded)?;
    }
    let offset_minutes = match &b[at..] {
        [b'Z' | b'z'] => 0,
        [sign @ (b'+' | b'-'), h1, h2, b':', m1, m2] => {
            let hours = number(&[*h1, *h2])?;
            let minutes = number(&[*m1, *m2])?;
            if hours > 23 || minutes > 59 {
                return Err(bad);
            }
            let total = hours * 60 + minutes;
            if *sign == b'-' { -total } else { total }
        }
        _ => return Err(bad),
    };
    days(year, month, day)
        .checked_mul(DAY_MS)
        .and_then(|n| n.checked_add(((hour * 60 + minute) * 60 + second) * 1000 + ms))
        .and_then(|n| n.checked_sub(offset_minutes * 60_000))
        .ok_or(Error::Wire("time overflow"))
}
/// Render UTC milliseconds as `YYYY-MM-DDTHH:MM:SS.mmmZ`.
/// # Errors
/// The year is outside 0000-9999.
pub(crate) fn format(ms: i64) -> Result<String, Error> {
    let (year, month, day) = date(ms.div_euclid(DAY_MS));
    let rest = ms.rem_euclid(DAY_MS);
    if !(0..=9999).contains(&year) {
        return Err(Error::Wire("time outside RFC 3339 years"));
    }
    Ok(format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        rest / 3_600_000,
        rest / 60_000 % 60,
        rest / 1000 % 60,
        rest % 1000
    ))
}
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    #[test]
    fn epoch_offsets_leap_days_and_fractions() {
        assert_eq!(parse("1970-01-01T00:00:00Z").unwrap(), 0);
        assert_eq!(parse("1970-01-01T01:00:00+01:00").unwrap(), 0);
        assert_eq!(parse("2024-02-29T12:00:00.5Z").unwrap(), 1_709_208_000_500);
        assert_eq!(
            parse("2024-02-29T12:00:00.123456789Z").unwrap(),
            1_709_208_000_123
        );
        assert_eq!(
            format(1_709_208_000_500).unwrap(),
            "2024-02-29T12:00:00.500Z"
        );
        assert_eq!(format(-1).unwrap(), "1969-12-31T23:59:59.999Z");
        for ms in [0, 1, 951_782_400_000, 4_102_444_799_999, -86_400_001] {
            assert_eq!(parse(&format(ms).unwrap()).unwrap(), ms);
        }
        for bad in [
            "2023-02-29T00:00:00Z",
            "2024-13-01T00:00:00Z",
            "2024-01-01T24:00:00Z",
            "2024-01-01T00:00:00",
            "2024-01-01T00:00:00.Z",
            "2024-01-01T00:00:00+1:00",
            "'; DROP TABLE t; --",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
}
