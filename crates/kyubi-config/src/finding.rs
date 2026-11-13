//! The signed site setting for finding devices: which no-traffic ways are on, the
//! approved range and pace, and the never-ask list, each with who and when. Without
//! a valid approval no question may leave; the never-ask list always wins.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fmt,
    net::IpAddr,
    num::{NonZeroU64, NonZeroUsize},
    path::Path,
};

/// Compiled default policy data; a site may replace it with its own file.
pub const DEFAULTS: &str = include_str!("../finding.toml");

/// Limits a person cannot sign past. Data, never chosen in code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// Fastest approvable pace, milliseconds between two questions.
    pub fastest_every_ms: NonZeroU64,
    /// Longest approvable wait for one answer, milliseconds.
    pub longest_wait_ms: NonZeroU64,
    /// Most addresses in one approved range.
    pub range_addresses: NonZeroU64,
    /// Most never-ask entries.
    pub never_ask_entries: NonZeroUsize,
    /// Longest listening window, milliseconds.
    pub listen_ms: NonZeroU64,
    /// Most announcements kept from one window.
    pub heard: NonZeroUsize,
    /// Most proposals kept.
    pub proposals: NonZeroUsize,
    /// Setting, proposals and question records read back, bytes.
    pub document_bytes: NonZeroUsize,
}

/// Site replacement if present, else the compiled default data. A broken site file
/// never falls back to the default.
pub fn policy(site: &Path) -> Result<Policy, String> {
    let text = match std::fs::read_to_string(site) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => DEFAULTS.to_owned(),
        Err(e) => {
            return Err(format!(
                "Cannot read finding policy {}: {e}",
                site.display()
            ));
        }
    };
    crate::input::parse_toml(&text).map_err(|e| format!("Finding policy: {e}"))
}

/// An inclusive address range of one family: one address, `first-last` or `base/bits`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Range {
    first: IpAddr,
    last: IpAddr,
}
fn number(address: IpAddr) -> u128 {
    match address {
        IpAddr::V4(a) => u32::from(a).into(),
        IpAddr::V6(a) => a.into(),
    }
}
fn address(like: IpAddr, value: u128) -> IpAddr {
    match like {
        IpAddr::V4(_) => IpAddr::V4(u32::try_from(value).unwrap_or(u32::MAX).into()),
        IpAddr::V6(_) => IpAddr::V6(value.into()),
    }
}
impl Range {
    /// Parse a person's text. Mixed families and reversed ranges are refused.
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim();
        let bad = || format!("{text:?} is not an address, a first-last range or a base/bits range");
        let (first, last) = if let Some((first, last)) = text.split_once('-') {
            let first: IpAddr = first.trim().parse().map_err(|_| bad())?;
            let last: IpAddr = last.trim().parse().map_err(|_| bad())?;
            (first, last)
        } else if let Some((base, bits)) = text.split_once('/') {
            let base: IpAddr = base.trim().parse().map_err(|_| bad())?;
            let width = if base.is_ipv4() { 32 } else { 128 };
            let bits: u32 = bits.trim().parse().map_err(|_| bad())?;
            if bits > width {
                return Err(bad());
            }
            let host = width - bits;
            let mask = if host == 128 {
                u128::MAX
            } else {
                (1_u128 << host) - 1
            };
            let start = number(base) & !mask;
            (address(base, start), address(base, start | mask))
        } else {
            let one: IpAddr = text.parse().map_err(|_| bad())?;
            (one, one)
        };
        if first.is_ipv4() != last.is_ipv4() || number(first) > number(last) {
            return Err(bad());
        }
        Ok(Self { first, last })
    }
    /// Whether `address` lies inside.
    pub fn contains(&self, address: IpAddr) -> bool {
        address.is_ipv4() == self.first.is_ipv4()
            && (number(self.first)..=number(self.last)).contains(&number(address))
    }
    /// The shared part of two ranges, if any.
    pub fn overlap(&self, other: &Self) -> Option<Self> {
        if self.first.is_ipv4() != other.first.is_ipv4() {
            return None;
        }
        let first = number(self.first).max(number(other.first));
        let last = number(self.last).min(number(other.last));
        (first <= last).then(|| Self {
            first: address(self.first, first),
            last: address(self.first, last),
        })
    }
    /// How many addresses it holds, saturating.
    pub fn count(&self) -> u128 {
        (number(self.last) - number(self.first)).saturating_add(1)
    }
    /// Addresses in order. Callers bound the range by policy before walking it.
    pub fn addresses(&self) -> impl Iterator<Item = IpAddr> + '_ {
        (number(self.first)..=number(self.last)).map(|n| address(self.first, n))
    }
}
impl fmt::Display for Range {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.first == self.last {
            write!(f, "{}", self.first)
        } else {
            write!(f, "{}-{}", self.first, self.last)
        }
    }
}
impl Serialize for Range {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}
impl<'de> Deserialize<'de> for Range {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Self::parse(&String::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

/// Who did something and when.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Signature {
    /// Person.
    pub by: String,
    /// Local time, milliseconds.
    pub at_ms: i64,
}
/// One never-ask entry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NeverAsk {
    /// Address or range that is never asked.
    pub range: Range,
    /// Why, in the person's words.
    #[serde(default)]
    pub note: String,
    /// Who added it and when.
    pub signed: Signature,
}
/// A signed approval to ask one range at one pace.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Approval {
    /// Approved range.
    pub range: Range,
    /// At least this many milliseconds between two questions.
    pub every_ms: u64,
    /// Longest wait for one answer.
    pub wait_ms: u64,
    /// Who approved it and when.
    pub signed: Signature,
    /// Seal over every field above; an edited file no longer verifies.
    pub seal: String,
}
impl Approval {
    fn expected(&self) -> String {
        hex(format!(
            "kyubi/finding-approval/v1\0{}\0{}\0{}\0{}\0{}",
            self.range, self.every_ms, self.wait_ms, self.signed.by, self.signed.at_ms
        ))
    }
}
/// The whole site setting.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Setting {
    /// Finding from files is on, by whom.
    #[serde(default)]
    pub files: Option<Signature>,
    /// Listening is on, by whom.
    #[serde(default)]
    pub listen: Option<Signature>,
    /// Never asked, whatever any approval says.
    #[serde(default)]
    pub never_ask: Vec<NeverAsk>,
    /// Current approval to ask; absent means no question may leave.
    #[serde(default)]
    pub approval: Option<Approval>,
    /// Last stop, by whom.
    #[serde(default)]
    pub stopped: Option<Signature>,
}

/// What an asker may do right now, re-read before every question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gate {
    /// Approved range.
    pub range: Range,
    /// Pace, milliseconds between two questions.
    pub every_ms: NonZeroU64,
    /// Longest wait for one answer.
    pub wait_ms: NonZeroU64,
    /// The approval seal this gate came from.
    pub seal: String,
    /// Current never-ask ranges; they always win.
    pub never_ask: Vec<Range>,
}
impl Gate {
    /// The never-ask entry that covers `address`, if any.
    pub fn never(&self, address: IpAddr) -> Option<Range> {
        self.never_ask.iter().copied().find(|r| r.contains(address))
    }
}

fn hex(text: String) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn person(by: &str) -> Result<(), String> {
    if by.trim().is_empty() || by.len() > 128 || by.chars().any(char::is_control) {
        return Err("Say who you are with --by".into());
    }
    Ok(())
}

impl Setting {
    /// Check a proposed approval and return the digest the person confirms.
    /// An overlap with the never-ask list is refused and named.
    pub fn review(
        &self,
        policy: &Policy,
        range: Range,
        every_ms: u64,
        wait_ms: u64,
    ) -> Result<String, String> {
        if range.count() > u128::from(policy.range_addresses.get()) {
            return Err(format!(
                "Range {range} holds {} addresses; the policy allows at most {}",
                range.count(),
                policy.range_addresses
            ));
        }
        if every_ms < policy.fastest_every_ms.get() {
            return Err(format!(
                "A question every {every_ms} ms is faster than the policy allows ({} ms)",
                policy.fastest_every_ms
            ));
        }
        if wait_ms == 0 || wait_ms > policy.longest_wait_ms.get() || wait_ms > every_ms {
            return Err(format!(
                "The wait must be between 1 ms and {} ms and no longer than the pace",
                policy.longest_wait_ms
            ));
        }
        for entry in &self.never_ask {
            if let Some(shared) = range.overlap(&entry.range) {
                return Err(format!(
                    "Range {range} overlaps the never-ask list at {shared} (entry {}{}, added by {}); nothing approved",
                    entry.range,
                    if entry.note.is_empty() {
                        String::new()
                    } else {
                        format!(": {}", entry.note)
                    },
                    entry.signed.by
                ));
            }
        }
        let never: Vec<String> = self.never_ask.iter().map(|n| n.range.to_string()).collect();
        Ok(hex(format!(
            "kyubi/finding-review/v1\0{range}\0{every_ms}\0{wait_ms}\0{}",
            never.join(",")
        )))
    }
    /// Sign the exact reviewed approval. A changed never-ask list changes the digest.
    pub fn approve(
        &mut self,
        policy: &Policy,
        (range, every_ms, wait_ms): (Range, u64, u64),
        confirm: &str,
        signed: Signature,
    ) -> Result<(), String> {
        person(&signed.by)?;
        if self.review(policy, range, every_ms, wait_ms)? != confirm {
            return Err("The digest does not match this review; review again".into());
        }
        let mut approval = Approval {
            range,
            every_ms,
            wait_ms,
            signed,
            seal: String::new(),
        };
        approval.seal = approval.expected();
        self.approval = Some(approval);
        Ok(())
    }
    /// The current gate, or why no question may leave.
    pub fn gate(&self, policy: &Policy) -> Result<Gate, String> {
        let approval = match (&self.approval, &self.stopped) {
            (Some(approval), _) => approval,
            (None, Some(stop)) => {
                return Err(format!(
                    "No signed approval: asking was stopped by {}; approve a range to ask again",
                    stop.by
                ));
            }
            (None, None) => return Err("No signed approval: approve a range before asking".into()),
        };
        if approval.seal != approval.expected() {
            return Err("The approval does not match its seal; approve again".into());
        }
        if approval.range.count() > u128::from(policy.range_addresses.get())
            || approval.every_ms < policy.fastest_every_ms.get()
            || approval.wait_ms > policy.longest_wait_ms.get()
            || approval.wait_ms > approval.every_ms
        {
            return Err("The approval no longer fits the finding policy; approve again".into());
        }
        Ok(Gate {
            range: approval.range,
            every_ms: NonZeroU64::new(approval.every_ms).ok_or("Invalid pace")?,
            wait_ms: NonZeroU64::new(approval.wait_ms).ok_or("Invalid wait")?,
            seal: approval.seal.clone(),
            never_ask: self.never_ask.iter().map(|n| n.range).collect(),
        })
    }
    /// Add a never-ask entry. It wins at once, even inside an approved range.
    pub fn never_add(
        &mut self,
        policy: &Policy,
        range: Range,
        note: String,
        signed: Signature,
    ) -> Result<(), String> {
        person(&signed.by)?;
        if note.len() > 256 || note.chars().any(char::is_control) {
            return Err("Keep the note short and on one line".into());
        }
        if self.never_ask.iter().any(|n| n.range == range) {
            return Err(format!("{range} is already on the never-ask list"));
        }
        if self.never_ask.len() >= policy.never_ask_entries.get() {
            return Err("The never-ask list is full; nothing changed".into());
        }
        self.never_ask.push(NeverAsk {
            range,
            note,
            signed,
        });
        Ok(())
    }
    /// Remove an exact never-ask entry. Any approval is withdrawn, so asking needs a
    /// new signature that sees the shorter list.
    pub fn never_remove(&mut self, range: Range, signed: Signature) -> Result<bool, String> {
        person(&signed.by)?;
        let before = self.never_ask.len();
        self.never_ask.retain(|n| n.range != range);
        if self.never_ask.len() == before {
            return Err(format!("{range} is not on the never-ask list"));
        }
        let withdrawn = self.approval.take().is_some();
        if withdrawn {
            self.stopped = Some(signed);
        }
        Ok(withdrawn)
    }
    /// Stop asking: the approval is withdrawn at once.
    pub fn stop(&mut self, signed: Signature) -> Result<bool, String> {
        person(&signed.by)?;
        let was = self.approval.take().is_some();
        self.stopped = Some(signed);
        Ok(was)
    }
    /// Turn a no-traffic way on (Some) or off (None).
    pub fn turn(&mut self, way: &str, signed: Option<Signature>) -> Result<(), String> {
        if let Some(s) = &signed {
            person(&s.by)?;
        }
        match way {
            "files" => self.files = signed,
            "listen" => self.listen = signed,
            _ => {
                return Err(
                    "Turn on `files` or `listen`; asking is turned on by approving a range".into(),
                );
            }
        }
        Ok(())
    }
}

/// Read the stored setting; absent means nothing is on and nothing is approved.
pub fn load(path: &Path, policy: &Policy) -> Result<Setting, String> {
    match crate::input::read_bounded(path, policy.document_bytes) {
        Ok(bytes) => {
            let text = std::str::from_utf8(&bytes).map_err(|_| "Finding setting is not UTF-8")?;
            crate::input::parse_toml(text).map_err(|e| format!("Finding setting: {e}"))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Setting::default()),
        Err(e) => Err(format!("Cannot read {}: {e}", path.display())),
    }
}
/// Change the stored setting under its lock, replacing the file atomically.
pub fn change<T>(
    path: &Path,
    policy: &Policy,
    edit: impl FnOnce(&mut Setting) -> Result<T, String>,
) -> Result<T, String> {
    let io = |e: std::io::Error| format!("{}: {e}", path.display());
    let parent = path.parent().ok_or("Finding setting has no folder")?;
    kyubi_fs::create_dir_durable(parent).map_err(io)?;
    let _lease = kyubi_fs::FileLease::acquire(path).map_err(io)?;
    let mut setting = load(path, policy)?;
    let result = edit(&mut setting)?;
    let text = toml::to_string(&setting).map_err(|e| e.to_string())?;
    let temporary = path.with_extension("toml.new");
    {
        use std::io::Write as _;
        let mut file = std::fs::File::create(&temporary).map_err(io)?;
        file.write_all(text.as_bytes())
            .and_then(|()| file.sync_all())
            .map_err(io)?;
    }
    kyubi_fs::rename(&temporary, path).map_err(io)?;
    kyubi_fs::sync_dir(parent).map_err(io)?;
    Ok(result)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    fn policy() -> Policy {
        crate::input::parse_toml(DEFAULTS).unwrap()
    }
    fn by(name: &str) -> Signature {
        Signature {
            by: name.into(),
            at_ms: 1,
        }
    }
    #[test]
    fn ranges_parse_overlap_and_refuse_mixed_or_reversed() {
        let r = Range::parse("10.0.0.2-10.0.0.9").unwrap();
        assert_eq!(r.count(), 8);
        assert_eq!(
            Range::parse("10.0.0.0/30").unwrap().to_string(),
            "10.0.0.0-10.0.0.3"
        );
        assert_eq!(
            r.overlap(&Range::parse("10.0.0.9/31").unwrap())
                .unwrap()
                .to_string(),
            "10.0.0.8-10.0.0.9"
        );
        assert!(Range::parse("10.0.0.9-10.0.0.2").is_err());
        assert!(Range::parse("10.0.0.1-::1").is_err());
        assert!(!r.contains("::1".parse().unwrap()));
    }
    #[test]
    fn no_gate_without_a_signed_approval_and_a_tampered_one_is_refused() {
        let p = policy();
        let mut s = Setting::default();
        assert!(s.gate(&p).unwrap_err().contains("No signed approval"));
        let range = Range::parse("10.0.0.2-10.0.0.3").unwrap();
        let digest = s.review(&p, range, 1000, 500).unwrap();
        assert!(
            s.approve(&p, (range, 1000, 500), "wrong", by("Ann"))
                .is_err()
        );
        s.approve(&p, (range, 1000, 500), &digest, by("Ann"))
            .unwrap();
        assert_eq!(s.gate(&p).unwrap().every_ms.get(), 1000);
        s.approval.as_mut().unwrap().every_ms = 1;
        assert!(s.gate(&p).unwrap_err().contains("seal"));
    }
    #[test]
    fn overlap_with_never_ask_is_refused_naming_the_overlap() {
        let p = policy();
        let mut s = Setting::default();
        s.never_add(
            &p,
            Range::parse("10.0.0.4").unwrap(),
            "fragile".into(),
            by("Bo"),
        )
        .unwrap();
        let error = s
            .review(&p, Range::parse("10.0.0.2-10.0.0.9").unwrap(), 1000, 500)
            .unwrap_err();
        assert!(
            error.contains("overlaps the never-ask list at 10.0.0.4"),
            "{error}"
        );
        assert!(error.contains("fragile"), "{error}");
    }
    #[test]
    fn pace_and_size_come_from_policy_and_stop_withdraws() {
        let p = policy();
        let mut s = Setting::default();
        let range = Range::parse("10.0.0.0/16").unwrap();
        assert!(
            s.review(&p, range, 1000, 500)
                .unwrap_err()
                .contains("at most")
        );
        let range = Range::parse("10.0.0.2").unwrap();
        assert!(s.review(&p, range, 10, 5).unwrap_err().contains("faster"));
        assert!(s.review(&p, range, 1000, 2000).is_err());
        let digest = s.review(&p, range, 1000, 500).unwrap();
        s.approve(&p, (range, 1000, 500), &digest, by("Ann"))
            .unwrap();
        assert!(s.stop(by("Cy")).unwrap());
        assert!(s.gate(&p).is_err());
    }
    #[test]
    fn never_ask_added_after_approval_wins_and_removal_withdraws() {
        let p = policy();
        let mut s = Setting::default();
        let range = Range::parse("10.0.0.2-10.0.0.4").unwrap();
        let digest = s.review(&p, range, 1000, 500).unwrap();
        s.approve(&p, (range, 1000, 500), &digest, by("Ann"))
            .unwrap();
        let four = Range::parse("10.0.0.4").unwrap();
        s.never_add(&p, four, String::new(), by("Bo")).unwrap();
        assert_eq!(
            s.gate(&p).unwrap().never("10.0.0.4".parse().unwrap()),
            Some(four)
        );
        assert!(s.never_remove(four, by("Bo")).unwrap());
        assert!(s.gate(&p).is_err());
    }
    #[test]
    fn stored_setting_round_trips_and_absent_means_nothing_on() {
        let p = policy();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("finding").join("setting.toml");
        assert_eq!(load(&path, &p).unwrap(), Setting::default());
        change(&path, &p, |s| s.turn("files", Some(by("Ann")))).unwrap();
        assert!(load(&path, &p).unwrap().files.is_some());
        assert!(change(&path, &p, |s| s.turn("ask", Some(by("Ann")))).is_err());
    }
}
