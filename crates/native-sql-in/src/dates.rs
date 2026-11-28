//! SQL input text formats, including the TDS decoder's exact fractional text.
use kyubi_fs::calendar;
use time::{format_description::BorrowedFormatItem as Item, macros::format_description};

const DATE: &[Item<'static>] =
    format_description!("[year padding:none]-[month padding:none]-[day padding:none]");
const CLOCK: &[Item<'static>] =
    format_description!("[hour padding:none]:[minute padding:none]:[second padding:none]");
const FRACTION: &[Item<'static>] = format_description!(".[subsecond digits:1+]");
const FRACTION_ITEM: Item<'static> = Item::Compound(FRACTION);
const SPACE: Item<'static> = Item::StringLiteral(" ");
const SEPARATORS: &[Item<'static>] = &[Item::StringLiteral("T"), Item::Optional(&SPACE)];
const BASE: &[Item<'static>] = &[
    Item::Compound(DATE),
    Item::First(SEPARATORS),
    Item::Compound(CLOCK),
    Item::Optional(&FRACTION_ITEM),
];
const OFFSET: &[Item<'static>] =
    format_description!("[offset_hour sign:mandatory]:[offset_minute]");
const COMPACT_OFFSET: &[Item<'static>] =
    format_description!("[offset_hour sign:mandatory][offset_minute]");
const HOUR_OFFSET: &[Item<'static>] = format_description!("[offset_hour sign:mandatory]");
const UTC: &[Item<'static>] = &[Item::StringLiteral("Z"), Item::StringLiteral("z")];

pub(super) fn millis(text: &str) -> Option<i64> {
    let text = calendar::normalized_whitespace(text);
    for suffix in [OFFSET, COMPACT_OFFSET, HOUR_OFFSET] {
        let pattern = [
            Item::Compound(BASE),
            Item::Optional(&SPACE),
            Item::Compound(suffix),
        ];
        if let Some(fields) = calendar::parse_fields(&text, &pattern) {
            return calendar::to_unix_millis(calendar::instant(fields)?);
        }
    }
    let utc = [
        Item::Compound(BASE),
        Item::Optional(&SPACE),
        Item::First(UTC),
    ];
    let mut fields = calendar::parse_fields(&text, &utc)
        .or_else(|| calendar::parse_fields(&text, BASE))
        .or_else(|| {
            let mut fields = calendar::parse_fields(&text, DATE)?;
            fields.set_hour_24(0)?;
            fields.set_minute(0)?;
            fields.set_second(0)?;
            Some(fields)
        })?;
    // A zone-less SQL value is UTC; this is the adapter's declared policy.
    fields.set_offset_hour(0)?;
    calendar::to_unix_millis(calendar::instant(fields)?)
}

pub(super) fn date_text(date: time::Date) -> Option<String> {
    date.format(format_description!("[year]-[month]-[day]"))
        .ok()
}

pub(super) fn datetime_text(at: time::PrimitiveDateTime) -> Option<String> {
    // SQL cells keep the existing zero/3/6/9-digit fractional text, including trailing zeros.
    const WHOLE: &[Item<'static>] =
        format_description!("[year]-[month]-[day] [hour]:[minute]:[second]");
    const MILLI: &[Item<'static>] =
        format_description!("[year]-[month]-[day] [hour]:[minute]:[second].[subsecond digits:3]");
    const MICRO: &[Item<'static>] =
        format_description!("[year]-[month]-[day] [hour]:[minute]:[second].[subsecond digits:6]");
    const NANO: &[Item<'static>] =
        format_description!("[year]-[month]-[day] [hour]:[minute]:[second].[subsecond digits:9]");
    let nanos = u128::from(at.nanosecond());
    let precision = if nanos == 0 {
        WHOLE
    } else if nanos.is_multiple_of(
        time::Duration::MILLISECOND
            .whole_nanoseconds()
            .unsigned_abs(),
    ) {
        MILLI
    } else if nanos.is_multiple_of(
        time::Duration::MICROSECOND
            .whole_nanoseconds()
            .unsigned_abs(),
    ) {
        MICRO
    } else {
        NANO
    };
    at.format(precision).ok()
}

pub(super) fn offset_text(at: time::OffsetDateTime) -> Option<String> {
    Some(format!(
        "{}{}",
        datetime_text(time::PrimitiveDateTime::new(at.date(), at.time()))?,
        at.offset().format(OFFSET).ok()?
    ))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_public_time_cell_keeps_accepted_forms_and_refuses_hostile_inputs() {
        // Golden results from the previous decoder, independent of this implementation.
        for (text, expected) in [
            ("2026-11-28 01:02:03", Some(1795827723000)),
            ("2026-11-28T01:02:03", Some(1795827723000)),
            ("2026-11-28t01:02:03", None),
            ("2026-11-28 01:02:03Z", Some(1795827723000)),
            ("2026-11-28 01:02:03z", Some(1795827723000)),
            ("2026-11-28 01:02:03+01", Some(1795824123000)),
            ("2026-11-28 01:02:03+0130", Some(1795822323000)),
            ("2026-11-28 01:02:03+01:30", Some(1795822323000)),
            ("2026-11-28 01:02:03-00:30", Some(1795829523000)),
            ("2026-11-28 01:02:03 +01:30", Some(1795822323000)),
            ("2026-11-28 01:02:03  +01:30", Some(1795822323000)),
            ("2026-11-28\t01:02:03", Some(1795827723000)),
            ("2026-11-2801:02:03", Some(1795827723000)),
            ("2026-1-1 1:2:3", Some(1767229323000)),
            ("2026-11-28 01:02:03.120", Some(1795827723120)),
            ("1969-12-31 23:59:59.999999999", Some(-1)),
            ("2016-12-31 23:59:60.125", Some(1483228800125)),
            ("2026-11-28 01:02:03.123456789012", Some(1795827723123)),
            ("2026-11-28 01:02:03.", None),
            ("2026-11-28", Some(1795824000000)),
            ("+10000-01-01 00:00:00", Some(253402300800000)),
            ("2026-02-30 00:00:00", None),
            ("2026-11-28 24:00:00", None),
            ("2026-11-28 00:00:00+00:60", None),
            ("garbage", None),
        ] {
            assert_eq!(crate::millis(text), expected, "{text:?}");
        }
    }
}
