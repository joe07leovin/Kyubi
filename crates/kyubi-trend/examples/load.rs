//! Load measurement: 10,000 signals x 30 days, one reading a signal a minute (432 million
//! readings), then queries over an hour, a day and the whole month.
//!
//!     cargo run --release -p kyubi-trend --example load [signals] [days]
//!
//! Prints feed time, readings a second, bucket memory, peak process memory (Linux) and query
//! times; the lane's Result quotes them.
#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]
use kyubi_fs::calendar::MINUTE_MS;
use kyubi_trend::{Query, Settings, Signal, Trends};
use std::time::Instant;

fn peak_memory() -> String {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmHWM"))
                .map(|l| l.split_whitespace().nth(1).unwrap_or("?").to_owned())
        })
        .map_or("n/a".into(), |kb| {
            format!("{} MB", kb.parse::<u64>().unwrap_or(0) / 1024)
        })
}

fn main() {
    let mut args = std::env::args().skip(1);
    let signals: usize = args.next().and_then(|a| a.parse().ok()).unwrap_or(10_000);
    let days: i64 = args.next().and_then(|a| a.parse().ok()).unwrap_or(30);
    let end = 1_800_000_000_000_i64;
    let start = end - days * 86_400_000;
    let names: Vec<String> = (0..signals).map(|s| format!("tag-{s:05}")).collect();
    let mut trends = Trends::new(Settings::shipped().unwrap());
    let fed = Instant::now();
    let mut readings = 0_u64;
    let mut at = start;
    while at < end {
        for (s, name) in names.iter().enumerate() {
            trends.observe(
                "line-1",
                name,
                at,
                ((at / MINUTE_MS) as f64 * 0.01 + s as f64).sin(),
            );
            readings += 1;
        }
        at += MINUTE_MS;
    }
    let feed = fed.elapsed();
    println!("signals {signals}, days {days}, readings {readings}");
    println!(
        "feed {:.1} s, {:.1} million readings/s",
        feed.as_secs_f64(),
        readings as f64 / feed.as_secs_f64() / 1e6
    );
    println!(
        "bucket memory {} MB, peak process memory {}",
        trends.bucket_bytes() / 1_000_000,
        peak_memory()
    );
    let wanted: Vec<Signal> = (0..16)
        .map(|s| Signal::checked("line-1", &names[s * 7 % signals], 256).unwrap())
        .collect();
    for (label, span, points) in [
        ("1 hour, 300 points", 3_600_000, 300),
        ("1 day, 1000 points", 86_400_000, 1000),
        ("30 days, 1000 points", days * 86_400_000, 1000),
        ("30 days, 1000 points, again", days * 86_400_000, 1000),
    ] {
        let q = Query {
            signals: wanted.clone(),
            from_ms: end - span,
            to_ms: end,
            points,
        };
        let mut best = f64::MAX;
        let mut answer = Vec::new();
        for _ in 0..20 {
            let t = Instant::now();
            answer = trends.query(&q).unwrap();
            best = best.min(t.elapsed().as_secs_f64() * 1000.0);
        }
        let buckets: usize = answer.iter().map(|a| a.buckets.len()).sum();
        println!(
            "query 8 signals, {label}: {best:.2} ms, width {} s, {buckets} buckets",
            answer[0].width_ms / 1000
        );
    }
    println!("counts {:?}", trends.counts());
}
