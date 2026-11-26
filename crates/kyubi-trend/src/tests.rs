#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use kyubi_core::{
    ChannelAddress, DeviceId, EdgeId, Limit, LogId, LogKind, LogStore, MonoNs, PayloadEncoding,
    QualityClass, RawReading, Record, RunId, SourceChannel, SourceQuality, TimestampMs,
    testing::InMemoryLogStore,
};
use kyubi_fs::calendar::MINUTE_MS;
use kyubi_profiler::read::Follower;

const HOUR: i64 = 3_600_000;
const DAY: i64 = 86_400_000;

fn shipped() -> Trends {
    Trends::new(Settings::shipped().unwrap())
}

fn signal(source: &str, point: &str) -> Signal {
    Signal::checked(source, point, 256).unwrap()
}

fn query(signals: Vec<Signal>, from_ms: i64, to_ms: i64, points: u32) -> Query {
    Query {
        signals,
        from_ms,
        to_ms,
        points,
    }
}

#[test]
fn the_shipped_settings_load_and_bad_ones_are_refused() {
    let settings = Settings::shipped().unwrap();
    assert_eq!(settings.resolution.len(), 4);
    for (from, to) in [
        ("seconds = 60\n", "seconds = 5\n"),     // widths no longer grow
        ("keep = 360 ", "keep = 2000000 "),      // too many buckets per signal
        ("max_points = 1000", "max_points = 0"), // zero
        ("max_points = 1000", "max_points = 1000\nextra = 1"), // unknown key
    ] {
        assert!(settings::SHIPPED.contains(from), "{from}");
        let changed = settings::SHIPPED.replacen(from, to, 1);
        assert!(Settings::parse(&changed).is_err(), "{to}");
    }
    assert!(
        Settings::parse(
            "[limits]\nmax_points=1\nmax_signals_per_query=1\nmax_signals=1\nmax_range_days=1\n"
        )
        .is_err()
    );
}

#[test]
fn a_bucket_holds_min_max_average_last_and_count() {
    let mut trends = shipped();
    let start = 1_700_000_000_000; // a whole 10 s bucket boundary
    // Out of seal order in source time: the last is the latest by source time.
    for (offset, value) in [(0, 5.0), (3000, 9.0), (1000, -1.0), (2000, 3.0)] {
        trends.observe("line-1", "speed", start + offset, value);
    }
    let answer = trends
        .query(&query(
            vec![signal("line-1", "speed")],
            start,
            start + 10_000,
            1,
        ))
        .unwrap();
    let bucket = answer[0].buckets[0];
    assert_eq!(answer[0].width_ms, 10_000);
    assert_eq!(bucket.start_ms, start);
    assert_eq!((bucket.min, bucket.max, bucket.count), (-1.0, 9.0, 4));
    assert_eq!(bucket.avg, 4.0);
    assert_eq!(bucket.last, 9.0);
}

#[test]
fn a_query_uses_the_coarsest_resolution_that_still_gives_the_points_asked() {
    let mut trends = shipped();
    let now = 100 * DAY;
    for minute in 0..(7 * 24 * 60) {
        trends.observe("line-1", "speed", now - minute * MINUTE_MS, minute as f64);
    }
    let s = signal("line-1", "speed");
    // An hour at about 60 points: 60 s buckets; at 300 points: 10 s buckets.
    let hour = trends
        .query(&query(vec![s.clone()], now - HOUR, now, 60))
        .unwrap();
    assert_eq!(hour[0].width_ms, MINUTE_MS);
    let fine = trends
        .query(&query(vec![s.clone()], now - HOUR, now, 300))
        .unwrap();
    assert_eq!(fine[0].width_ms, 10_000);
    // A week at about 500 points: 15 min buckets, never more than one ring's worth.
    let week = trends
        .query(&query(vec![s.clone()], now - 7 * DAY, now, 500))
        .unwrap();
    assert_eq!(week[0].width_ms, 15 * MINUTE_MS);
    assert!(week[0].buckets.len() <= 672, "{}", week[0].buckets.len());
    // A day at about 1000 points: the 1 min ring keeps only 12 hours, so 15 min buckets answer
    // the whole day rather than half of it.
    let day = trends
        .query(&query(vec![s.clone()], now - DAY, now, 1000))
        .unwrap();
    assert_eq!(day[0].width_ms, 15 * MINUTE_MS);
    assert_eq!(day[0].buckets.len(), 96, "the whole day, in 15 min buckets");
    // Nothing kept spans a range past every ring: the widest ring answers what it holds.
    let year = trends
        .query(&query(vec![s.clone()], now - 365 * DAY, now, 100))
        .unwrap();
    assert_eq!(year[0].width_ms, 2 * HOUR);
    // Every answered bucket is inside the range, oldest first.
    assert!(
        week[0]
            .buckets
            .windows(2)
            .all(|p| p[0].start_ms < p[1].start_ms)
    );
    assert!(
        week[0]
            .buckets
            .iter()
            .all(|b| b.start_ms >= now - 7 * DAY - 15 * MINUTE_MS && b.start_ms < now)
    );
}

#[test]
fn missing_readings_are_gaps_never_filled_in() {
    let mut trends = shipped();
    let base = 50 * DAY;
    trends.observe("a", "p", base, 1.0);
    trends.observe("a", "p", base + 10 * MINUTE_MS, 2.0);
    let answer = trends
        .query(&query(
            vec![signal("a", "p")],
            base,
            base + 11 * MINUTE_MS,
            11,
        ))
        .unwrap();
    assert_eq!(answer[0].width_ms, MINUTE_MS);
    assert_eq!(answer[0].buckets.len(), 2, "nine empty minutes stay empty");
}

#[test]
fn memory_per_signal_is_fixed_by_the_settings_however_long_it_runs() {
    let mut trends = shipped();
    let before = {
        trends.observe("a", "p", 0, 0.0);
        trends.bucket_bytes()
    };
    for minute in 0..(90 * 24 * 60) {
        trends.observe("a", "p", minute * MINUTE_MS, 1.0);
    }
    assert_eq!(
        trends.bucket_bytes(),
        before,
        "a quarter of running grows nothing"
    );
    assert_eq!(before, 2496 * 48);
}

#[test]
fn what_is_not_kept_is_counted_never_dropped_silently() {
    let mut settings = Settings::shipped().unwrap();
    settings.limits.max_signals = 2.try_into().unwrap();
    let mut trends = Trends::new(settings);
    let now = 400 * DAY;
    trends.observe("a", "p", now, 1.0);
    trends.observe("b", "p", now, 1.0);
    trends.observe("c", "p", now, 1.0); // a third signal: over the limit
    trends.observe("a", "p", now - 90 * DAY, 1.0); // older than every ring keeps
    trends.observe("a", "p", now, f64::NAN);
    trends.observe("a", "p", now, f64::INFINITY);
    let counts = trends.counts();
    assert_eq!(counts.kept, 2);
    assert_eq!(counts.signals_over_limit, 1);
    assert_eq!(counts.too_old, 1);
    assert_eq!(counts.not_finite, 2);
    assert_eq!(trends.signals(), 2);
}

#[test]
fn hostile_queries_are_refused_and_nothing_is_run() {
    let mut trends = shipped();
    trends.observe("a", "p", DAY, 1.0);
    let ok = signal("a", "p");
    let limits = trends.settings().limits.clone();
    let many: Vec<Signal> = (0..=limits.max_signals_per_query.get())
        .map(|i| signal("a", &format!("p{i}")))
        .collect();
    let cases = [
        (query(vec![], 0, DAY, 10), Refused::NoSignals),
        (
            query(many, 0, DAY, 10),
            Refused::TooManySignals {
                max: limits.max_signals_per_query.get(),
            },
        ),
        (query(vec![ok.clone()], DAY, DAY, 10), Refused::EmptyRange),
        (query(vec![ok.clone()], DAY, 0, 10), Refused::EmptyRange),
        (
            query(vec![ok.clone()], i64::MIN, i64::MAX, 10),
            Refused::RangeTooLong {
                max_days: limits.max_range_days.get(),
            },
        ),
        (
            query(vec![ok.clone()], 0, DAY, 0),
            Refused::Points {
                max: limits.max_points.get(),
            },
        ),
        (
            query(vec![ok.clone()], 0, DAY, u32::MAX),
            Refused::Points {
                max: limits.max_points.get(),
            },
        ),
        (
            query(vec![signal("a", "other")], 0, DAY, 10),
            Refused::UnknownSignal {
                signal: signal("a", "other"),
            },
        ),
    ];
    for (q, refused) in cases {
        assert_eq!(trends.query(&q), Err(refused.clone()), "{q:?}");
        assert!(!refused.to_string().is_empty());
    }
    for (source, point) in [
        ("", "p"),
        ("a", ""),
        ("a\n", "p"),
        ("../../etc/passwd\u{0}", "p"),
        (&"x".repeat(256 + 1), "p"),
    ] {
        assert_eq!(
            Signal::checked(source, point, 256),
            Err(Refused::BadSignal),
            "{source:?}"
        );
        let raw = Signal {
            source: source.to_owned(),
            point: point.to_owned(),
        };
        assert_eq!(
            trends.query(&query(vec![raw], 0, DAY, 10)),
            Err(Refused::BadSignal)
        );
    }
    // Text aimed at a query language is just an unknown name: never run.
    let sql = signal("a'; DROP TABLE readings; --", "p");
    assert!(matches!(
        trends.query(&query(vec![sql], 0, DAY, 10)),
        Err(Refused::UnknownSignal { .. })
    ));
}

fn reading(
    device: &str,
    address: &str,
    at: i64,
    value: f64,
    quality: Option<QualityClass>,
) -> Record {
    Record::RawPayload(RawReading {
        channel: SourceChannel {
            device: DeviceId::new(device).unwrap(),
            adapter: "simulator".into(),
            address: ChannelAddress::new(address).unwrap(),
            encoding: PayloadEncoding::F64Be,
        },
        payload: value.to_be_bytes().to_vec().into(),
        run: RunId::new(1),
        t_wall: TimestampMs::new(at),
        t_origin: Some(TimestampMs::new(at)),
        t_mono: MonoNs::new(0),
        source_id: None,
        source_quality: quality.map(|class| SourceQuality {
            class,
            native: None,
        }),
        late: None,
    })
}

#[tokio::test]
async fn a_rebuild_from_the_log_equals_the_state_built_while_it_ran() {
    let mut store = InMemoryLogStore::new(LogId {
        edge: EdgeId::new("edge-a").unwrap(),
        kind: LogKind::Raw,
    });
    let mut live = shipped();
    let mut follower = Follower::default();
    let page = Limit::new(700).unwrap();
    // Readings arrive in chunks while the read side follows in small pages, and is queried
    // between steps, as it is while Kyubi runs.
    for chunk in 0..40_i64 {
        let records = (0..500_i64)
            .map(|i| {
                let n = chunk * 500 + i;
                let quality = (n % 97 == 0).then_some(QualityClass::Bad);
                reading(
                    &format!("line-{}", n % 3),
                    &format!("tag-{}", n % 50),
                    n * 7_000,
                    (n % 113) as f64,
                    quality,
                )
            })
            .collect();
        store.append(records).await.unwrap();
        follower.advance(&mut live, &store, page).await.unwrap();
        let _ = live.query(&query(
            vec![signal("line-0", "tag-0")],
            0,
            40 * 500 * 7_000,
            50,
        ));
    }
    while !follower
        .advance(&mut live, &store, page)
        .await
        .unwrap()
        .caught_up
    {}
    // Rebuild: a fresh read side fed from the first record in one large page at a time.
    let mut rebuilt = shipped();
    let mut again = Follower::default();
    while !again
        .advance(&mut rebuilt, &store, Limit::new(10_000).unwrap())
        .await
        .unwrap()
        .caught_up
    {}
    assert_eq!(rebuilt, live);
    assert_eq!(live.signals(), 150);
    // Readings the source marked bad are not trend values.
    let bad = (0..20_000).filter(|n| n % 97 == 0).count() as u64;
    assert_eq!(live.counts().kept, 20_000 - bad);
}

#[test]
fn a_thousand_signals_over_three_days_answer_within_one_ring_each() {
    let mut trends = shipped();
    let now = 30 * DAY;
    for minute in 0..(3 * 24 * 60) {
        for s in 0..1000 {
            trends.observe(
                "line",
                &format!("tag-{s}"),
                now - minute * MINUTE_MS,
                (s + minute as usize) as f64,
            );
        }
    }
    let signals: Vec<Signal> = (0..8)
        .map(|s| signal("line", &format!("tag-{s}")))
        .collect();
    let started = std::time::Instant::now();
    let answer = trends
        .query(&query(signals, now - 3 * DAY, now, 1000))
        .unwrap();
    let took = started.elapsed();
    assert_eq!(answer.len(), 8);
    assert!(answer.iter().all(|a| a.buckets.len() <= 744));
    assert_eq!(trends.bucket_bytes(), 1000 * 2496 * 48);
    eprintln!("1,000 signals x 3 days: 8-signal query took {took:?}");
}

#[test]
fn a_kept_read_side_resumes_to_what_reading_everything_gives() {
    // Audit N11: a start takes up the kept side and reads only what came after it.
    let values: Vec<(i64, f64)> = (0..3 * DAY / MINUTE_MS)
        .map(|i| (i * MINUTE_MS, (i % 97) as f64 * 0.1 + 1e-9))
        .collect();
    let (before, after) = values.split_at(values.len() / 2);
    let mut whole = shipped();
    let mut first = shipped();
    for (at, value) in before {
        whole.observe("example-source", "example-point", *at, *value);
        first.observe("example-source", "example-point", *at, *value);
    }
    let mut resumed = shipped();
    assert!(resumed.resume(&first.save()));
    assert_eq!(resumed, first);
    for (at, value) in after {
        whole.observe("example-source", "example-point", *at, *value);
        resumed.observe("example-source", "example-point", *at, *value);
    }
    assert_eq!(resumed, whole);
    // Kept with other resolutions: not taken up, nothing changed.
    let mut other = Trends::new(Settings::shipped().unwrap());
    let mut saved = first.save();
    saved[0] ^= 0xff;
    assert!(!other.resume(&saved));
    assert_eq!(other, shipped());
}
