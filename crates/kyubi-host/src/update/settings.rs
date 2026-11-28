//! update.toml: the update's settings, all data (source, trusted keys, caps, health window,
//! schedule window, restart commands).

use std::num::{NonZeroU64, NonZeroUsize};
use std::path::Path;

use anyhow::Context as _;
use serde::Deserialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Form {
    Service,
    Container,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Window {
    pub days: Vec<String>,
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Restart {
    pub linux: Vec<String>,
    pub windows: Vec<String>,
}

/// Captured download policy; no health-probe clock is reused for fetching.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fetch {
    pub connect_ms: NonZeroU64,
    pub idle_ms: NonZeroU64,
    pub total_ms: NonZeroU64,
    pub buffer_bytes: NonZeroUsize,
    pub storage_queue: NonZeroUsize,
}
impl Fetch {
    fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.connect_ms <= self.idle_ms && self.idle_ms <= self.total_ms,
            "fetch budgets must satisfy connect_ms <= idle_ms <= total_ms"
        );
        anyhow::ensure!(
            std::time::Instant::now()
                .checked_add(std::time::Duration::from_millis(self.total_ms.get()))
                .is_some(),
            "fetch.total_ms cannot be represented by this platform clock"
        );
        anyhow::ensure!(
            self.storage_queue.get() <= tokio::sync::Semaphore::MAX_PERMITS,
            "fetch.storage_queue exceeds the runtime's representable capacity"
        );
        anyhow::ensure!(
            self.buffer_bytes
                .get()
                .checked_mul(self.storage_queue.get())
                .and_then(|n| n.checked_add(self.buffer_bytes.get()))
                .is_some(),
            "fetch storage buffering cannot be represented"
        );
        Ok(())
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub form: Form,
    pub source: String,
    pub keys: Vec<String>,
    pub manifest_bytes: u64,
    pub program_bytes: u64,
    pub health_seconds: u64,
    pub probe_every_seconds: u64,
    pub probe_output_bytes: NonZeroUsize,
    pub probe: Vec<String>,
    pub keep_versions: usize,
    pub window: Option<Window>,
    pub restart: Restart,
    pub fetch: Fetch,
}

const DAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

impl Settings {
    /// The installed update.toml in the program folder, else the shipped one; the form may be
    /// set by the image (KYUBI_UPDATE_FORM=container).
    pub fn load(program_folder: &Path) -> anyhow::Result<Self> {
        let mut settings = Self::read(program_folder)?;
        match std::env::var("KYUBI_UPDATE_FORM").ok().as_deref() {
            None | Some("") => {}
            Some("container") => settings.form = Form::Container,
            Some("service") => settings.form = Form::Service,
            Some(other) => {
                anyhow::bail!("KYUBI_UPDATE_FORM must be service or container, not {other:?}")
            }
        }
        Ok(settings)
    }

    fn read(program_folder: &Path) -> anyhow::Result<Self> {
        let installed = program_folder.join("update.toml");
        match std::fs::read_to_string(&installed) {
            Ok(text) => {
                Self::parse(&text).with_context(|| format!("{} is not valid", installed.display()))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                Self::parse(include_str!("../../update.toml"))
            }
            Err(e) => Err(e).with_context(|| format!("cannot read {}", installed.display())),
        }
    }

    pub fn parse(text: &str) -> anyhow::Result<Self> {
        let mut table: toml::Table = toml::from_str(text)?;
        let shipped: toml::Table = toml::from_str(include_str!("../../update.toml"))?;
        for key in ["fetch", "probe_output_bytes"] {
            if !table.contains_key(key) {
                let value = shipped
                    .get(key)
                    .ok_or_else(|| anyhow::anyhow!("shipped {key} is missing"))?;
                table.insert(key.into(), value.clone());
            }
        }
        let s: Self = toml::Value::Table(table).try_into()?;
        s.fetch.validate()?;
        anyhow::ensure!(
            s.probe_output_bytes.checked_add(1).is_some(),
            "probe_output_bytes cannot represent an overflow sentinel"
        );
        anyhow::ensure!(
            s.keep_versions >= 2,
            "keep_versions must be at least 2: the active version and the one to go back to"
        );
        anyhow::ensure!(
            s.health_seconds > 0
                && s.probe_every_seconds > 0
                && s.probe_every_seconds <= s.health_seconds,
            "health_seconds and probe_every_seconds must be set, the second within the first"
        );
        anyhow::ensure!(
            s.manifest_bytes > 0 && s.program_bytes > 0,
            "manifest_bytes and program_bytes must be set"
        );
        anyhow::ensure!(
            !s.probe.is_empty(),
            "probe must name the arguments of the health probe"
        );
        anyhow::ensure!(
            s.source.is_empty() || s.source.starts_with("https://") || !s.source.contains("://"),
            "source must be a folder or an https address"
        );
        if let Some(w) = &s.window {
            anyhow::ensure!(
                w.days.iter().all(|d| DAYS.contains(&d.as_str())),
                "window.days must be among {DAYS:?}"
            );
            minute_of_day(&w.from)?;
            minute_of_day(&w.to)?;
        }
        Ok(s)
    }

    /// The restart command for this platform.
    pub fn restart_command(&self) -> &[String] {
        if cfg!(windows) {
            &self.restart.windows
        } else {
            &self.restart.linux
        }
    }

    /// Whether a scheduled update may run at `now_ms` (UTC): inside the window, never without one.
    pub fn in_window(&self, now_ms: i64) -> bool {
        let Some(w) = &self.window else { return false };
        let minutes = now_ms.div_euclid(60_000);
        let minute = minutes.rem_euclid(24 * 60);
        // 1970-01-01 was a Thursday.
        let day =
            DAYS[usize::try_from((minutes.div_euclid(24 * 60) + 3).rem_euclid(7)).unwrap_or(0)];
        let (Ok(from), Ok(to)) = (minute_of_day(&w.from), minute_of_day(&w.to)) else {
            return false;
        };
        let inside = if from <= to {
            (from..to).contains(&minute)
        } else {
            minute >= from || minute < to
        };
        inside && w.days.iter().any(|d| d == day)
    }
}

fn minute_of_day(text: &str) -> anyhow::Result<i64> {
    let (h, m) = text.split_once(':').context("a window time is HH:MM")?;
    let (h, m): (i64, i64) = (h.parse()?, m.parse()?);
    anyhow::ensure!(
        (0..24).contains(&h) && (0..60).contains(&m) && text.len() == 5,
        "a window time is HH:MM"
    );
    Ok(h * 60 + m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_settings_load_and_trust_no_key() {
        let s = Settings::parse(include_str!("../../update.toml")).unwrap();
        assert!(
            s.keys.is_empty(),
            "no key is built in: a box trusts the owner's key only"
        );
        assert!(s.source.is_empty(), "no update address is built in");
        assert!(!s.in_window(0), "no window: scheduled updates never run");
    }

    #[test]
    fn unsafe_settings_are_refused() {
        let shipped = include_str!("../../update.toml");
        for (from, to) in [
            ("keep_versions = 2", "keep_versions = 1"),
            ("health_seconds = 120", "health_seconds = 0"),
            ("source = \"\"", "source = \"http://plain.example/kyubi\""),
            ("probe = [\"status\", \"--json\"]", "probe = []"),
        ] {
            assert!(shipped.contains(from), "{from}");
            assert!(Settings::parse(&shipped.replace(from, to)).is_err(), "{to}");
        }
    }

    #[test]
    fn the_window_is_kept_in_utc_across_midnight() {
        let shipped = include_str!("../../update.toml");
        let text = shipped.replace(
            "[restart]",
            "[window]\ndays = [\"sat\"]\nfrom = \"23:00\"\nto = \"01:00\"\n\n[restart]",
        );
        let s = Settings::parse(&text).unwrap();
        // 2026-11-21 is a Saturday: 23:30 UTC is inside, 22:59 is not; Sunday 00:30 is outside
        // (only Saturday is listed).
        let saturday = 1_795_219_200_000_i64; // 2026-11-21 00:00 UTC
        assert!(s.in_window(saturday + (23 * 60 + 30) * 60_000));
        assert!(!s.in_window(saturday + (22 * 60 + 59) * 60_000));
        assert!(!s.in_window(saturday + (24 * 60 + 30) * 60_000));
    }
    #[test]
    fn fetch_policy_uses_owned_defaults_and_refuses_zero_unknown_overflow_or_invalid_order() {
        let shipped: toml::Table = toml::from_str(include_str!("../../update.toml")).unwrap();
        let expected = Settings::parse(include_str!("../../update.toml")).unwrap();
        let mut legacy = shipped.clone();
        legacy.remove("fetch");
        let old = Settings::parse(&toml::to_string(&legacy).unwrap()).unwrap();
        assert_eq!(old.fetch.total_ms, expected.fetch.total_ms);
        assert_eq!(old.fetch.buffer_bytes, expected.fetch.buffer_bytes);
        for key in [
            "connect_ms",
            "idle_ms",
            "total_ms",
            "buffer_bytes",
            "storage_queue",
        ] {
            let mut bad = shipped.clone();
            bad["fetch"][key] = toml::Value::Integer(0);
            assert!(
                Settings::parse(&toml::to_string(&bad).unwrap()).is_err(),
                "zero {key} admitted"
            );
        }
        let mut bad = shipped.clone();
        bad.get_mut("fetch")
            .unwrap()
            .as_table_mut()
            .unwrap()
            .insert("surprise".into(), toml::Value::Integer(1));
        assert!(Settings::parse(&toml::to_string(&bad).unwrap()).is_err());
        let mut bad = shipped.clone();
        bad["fetch"]["connect_ms"] = bad["fetch"]["total_ms"].clone();
        assert!(Settings::parse(&toml::to_string(&bad).unwrap()).is_err());
        let mut bad = shipped.clone();
        bad["fetch"]["idle_ms"] = toml::Value::Integer(expected.fetch.total_ms.get() as i64 + 1);
        assert!(Settings::parse(&toml::to_string(&bad).unwrap()).is_err());
        let mut bad = shipped.clone();
        bad["fetch"]["storage_queue"] =
            toml::Value::Integer(i64::try_from(tokio::sync::Semaphore::MAX_PERMITS).unwrap() + 1);
        assert!(Settings::parse(&toml::to_string(&bad).unwrap()).is_err());
        let mut bad = shipped.clone();
        bad["fetch"]["buffer_bytes"] = toml::Value::Integer(i64::MAX);
        bad["fetch"]["storage_queue"] = toml::Value::Integer(2);
        assert!(Settings::parse(&toml::to_string(&bad).unwrap()).is_err());
    }
}
