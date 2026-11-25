//! Row 5, conservation: balances declared as data. Per time window, what flows in equals what
//! flows out plus what is stored (the rate of change of a level or a stock), within the
//! declarer's tolerance. Windows are by reading time, closed a settle time after their end so a
//! late source still counts; a reading for a window already closed is counted, never reopens a
//! sealed verdict. A term without a reading is a gap naming it, never a made-up value.
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Row 5's numbers, from `[balances]` in config/maths.toml.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BalanceSettings {
    /// Balances declared at most.
    pub max_balances: usize,
    /// Terms in one balance at most.
    pub max_terms: usize,
    /// Characters in a balance's name at most.
    pub name_chars: usize,
    /// Windows of one balance open at once (waiting for late readings) at most; a reading that
    /// would open one more is counted as late.
    pub max_open_windows: usize,
    /// A window closes once a reading of its balance is this long past its end.
    pub settle_ms: i64,
    /// Shortest window a balance may declare.
    pub min_window_ms: i64,
}

impl BalanceSettings {
    /// Refuse numbers the balances cannot work with.
    ///
    /// # Errors
    /// The setting that is out of range, in words.
    pub fn check(&self) -> Result<(), String> {
        let limit = super::fit_limits()?.max_terms;
        if self.max_terms < 2 || self.max_terms > limit {
            return Err(format!("balances.max_terms is 2 to {limit}"));
        }
        if self.name_chars == 0 || self.max_open_windows == 0 {
            return Err("balances: name_chars and max_open_windows at least 1".into());
        }
        if self.settle_ms < 0 || self.min_window_ms <= 0 {
            return Err("balances: settle_ms 0 or more, min_window_ms more than 0".into());
        }
        Ok(())
    }
}

/// What a term is in its balance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// Flows in: its mean over the window, times its scale.
    In,
    /// Flows out: its mean over the window, times its scale.
    Out,
    /// A level or stock: its change over the window per second, times its scale.
    Store,
}

/// One term of a balance, as declared.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Term {
    /// In, out or store.
    pub role: Role,
    /// The tag's source.
    pub device: String,
    /// Its address there.
    pub address: String,
    /// The tag's unit, as it is mapped; a tag mapped in another unit makes the window a gap.
    pub unit: String,
    /// Tag unit (store: tag unit per second) to the balance's unit.
    #[serde(default = "one")]
    pub scale: f64,
}

fn one() -> f64 {
    1.0
}

/// One balance, as declared.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Balance {
    /// Its name, unique.
    pub name: String,
    /// The balance's unit (what every term is scaled to).
    pub unit: String,
    /// Window length.
    pub window_ms: i64,
    /// Residual allowed, in the balance's unit.
    pub tolerance: f64,
    /// Residual allowed as a share of what flows in (the larger of the two applies).
    #[serde(default)]
    pub relative: f64,
    /// The terms.
    #[serde(rename = "term")]
    pub terms: Vec<Term>,
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default, rename = "balance")]
    balances: Vec<Balance>,
}

/// Parse and check a balances file.
///
/// # Errors
/// The first thing wrong with it, in words; nothing is taken from a file that is refused.
pub fn parse(text: &str, settings: &BalanceSettings) -> Result<Vec<Balance>, String> {
    let file: File = toml::from_str(text).map_err(|e| format!("balances: {}", e.message()))?;
    if file.balances.len() > settings.max_balances {
        return Err(format!(
            "balances: {} declared, at most {}",
            file.balances.len(),
            settings.max_balances
        ));
    }
    let mut names = BTreeSet::new();
    for b in &file.balances {
        check(b, settings)?;
        if !names.insert(b.name.as_str()) {
            return Err(format!("balance {}: declared twice", b.name));
        }
    }
    Ok(file.balances)
}

fn check(b: &Balance, settings: &BalanceSettings) -> Result<(), String> {
    let name = &b.name;
    if name.trim().is_empty()
        || name.chars().count() > settings.name_chars
        || name.chars().any(char::is_control)
    {
        return Err(format!(
            "a balance needs a name of 1 to {} plain characters",
            settings.name_chars
        ));
    }
    if b.unit.trim().is_empty() {
        return Err(format!("balance {name}: no unit"));
    }
    if b.window_ms < settings.min_window_ms {
        return Err(format!(
            "balance {name}: window_ms at least {}",
            settings.min_window_ms
        ));
    }
    if !(b.tolerance.is_finite() && b.tolerance >= 0.0) {
        return Err(format!("balance {name}: tolerance is a number, 0 or more"));
    }
    if !(b.relative.is_finite() && (0.0..=1.0).contains(&b.relative)) {
        return Err(format!("balance {name}: relative is 0 to 1"));
    }
    if b.terms.len() < 2 || b.terms.len() > settings.max_terms {
        return Err(format!("balance {name}: 2 to {} terms", settings.max_terms));
    }
    if !b.terms.iter().any(|t| t.role == Role::In) {
        return Err(format!("balance {name}: nothing flows in"));
    }
    let mut tags = BTreeSet::new();
    for t in &b.terms {
        if t.device.is_empty() || t.address.is_empty() || t.unit.trim().is_empty() {
            return Err(format!("balance {name}: a term names its tag and its unit"));
        }
        if !(t.scale.is_finite() && t.scale != 0.0) {
            return Err(format!(
                "balance {name}: {}/{}: scale is a number other than 0",
                t.device, t.address
            ));
        }
        if !tags.insert((t.device.as_str(), t.address.as_str())) {
            return Err(format!(
                "balance {name}: {}/{} is a term twice",
                t.device, t.address
            ));
        }
    }
    Ok(())
}

/// What a closed window says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BalanceState {
    /// Residual within tolerance.
    Holds,
    /// Residual past tolerance.
    Off,
    /// A term could not be computed (its reason is given).
    Gap,
}

impl BalanceState {
    /// The byte it is sealed as.
    pub fn code(self) -> u8 {
        match self {
            Self::Holds => 0,
            Self::Off => 1,
            Self::Gap => 2,
        }
    }
    /// From the sealed byte; an unknown byte reads as a gap (nothing is claimed).
    pub fn from_code(code: u8) -> Self {
        match code {
            0 => Self::Holds,
            1 => Self::Off,
            _ => Self::Gap,
        }
    }
}

/// One closed window of one balance.
#[derive(Debug, Clone, PartialEq)]
pub struct Closed {
    /// Window start.
    pub from_ms: i64,
    /// Window end (exclusive).
    pub to_ms: i64,
    /// First record read for it (0 when none).
    pub from_seq: u64,
    /// Last record read for it (0 when none).
    pub to_seq: u64,
    /// What flows in, balance unit.
    pub inflow: f64,
    /// What flows out.
    pub outflow: f64,
    /// What is stored, per second.
    pub stored: f64,
    /// in - out - stored.
    pub residual: f64,
    /// Residual allowed for this window.
    pub allowed: f64,
    /// What it says.
    pub state: BalanceState,
    /// Why it is a gap; empty otherwise.
    pub reason: String,
    /// The state of the window before (holds when there was none).
    pub before: BalanceState,
}

#[derive(Debug, Clone, Copy, Default)]
struct Acc {
    sum: f64,
    count: u64,
    first: (f64, i64),
    last: (f64, i64),
}

#[derive(Debug, Clone)]
struct Open {
    terms: Vec<Acc>,
    from_seq: u64,
    to_seq: u64,
}

/// One declared balance and its open windows.
#[derive(Debug, Clone)]
pub struct Follow {
    /// As declared.
    pub balance: Balance,
    open: BTreeMap<i64, Open>,
    closed_through: Option<i64>,
    last_state: BalanceState,
    last: Option<Closed>,
}

impl Follow {
    /// Follow `balance`.
    pub fn new(balance: Balance) -> Self {
        Self {
            balance,
            open: BTreeMap::new(),
            closed_through: None,
            last_state: BalanceState::Holds,
            last: None,
        }
    }

    /// The last closed window, for the Look.
    pub fn last(&self) -> Option<&Closed> {
        self.last.as_ref()
    }

    /// Windows waiting for late readings.
    pub fn open_windows(&self) -> usize {
        self.open.len()
    }

    /// Bytes it holds at most.
    pub fn bytes(&self, settings: &BalanceSettings) -> usize {
        std::mem::size_of::<Self>()
            + settings.max_open_windows
                * (std::mem::size_of::<Open>()
                    + self.balance.terms.len() * std::mem::size_of::<Acc>())
    }

    /// Take one reading of term `term`; `false` when it came too late to count.
    pub fn take(
        &mut self,
        settings: &BalanceSettings,
        term: usize,
        seq: u64,
        at_ms: i64,
        value: f64,
    ) -> bool {
        let index = at_ms.div_euclid(self.balance.window_ms);
        if self.closed_through.is_some_and(|done| index <= done) || !value.is_finite() {
            return false;
        }
        if !self.open.contains_key(&index) && self.open.len() >= settings.max_open_windows {
            return false;
        }
        let terms = self.balance.terms.len();
        let open = self.open.entry(index).or_insert_with(|| Open {
            terms: vec![Acc::default(); terms],
            from_seq: seq,
            to_seq: seq,
        });
        open.from_seq = open.from_seq.min(seq);
        open.to_seq = open.to_seq.max(seq);
        let acc = &mut open.terms[term];
        if acc.count == 0 || at_ms < acc.first.1 {
            acc.first = (value, at_ms);
        }
        if acc.count == 0 || at_ms >= acc.last.1 {
            acc.last = (value, at_ms);
        }
        acc.sum += value;
        acc.count += 1;
        true
    }

    /// Close every window that ended `settle_ms` before `now_ms`; `units` holds the tags'
    /// mapped units.
    pub fn close(
        &mut self,
        settings: &BalanceSettings,
        now_ms: i64,
        units: &HashMap<(String, String), String>,
    ) -> Vec<Closed> {
        let window = self.balance.window_ms;
        let mut out = Vec::new();
        while let Some((&index, _)) = self.open.first_key_value() {
            let end = (i128::from(index) + 1) * i128::from(window);
            if end + i128::from(settings.settle_ms) > i128::from(now_ms) {
                break;
            }
            let Some(open) = self.open.remove(&index) else {
                break;
            };
            let closed = self.judge(index, &open, units);
            self.closed_through = Some(index);
            self.last_state = closed.state;
            self.last = Some(closed.clone());
            out.push(closed);
        }
        out
    }

    fn judge(&self, index: i64, open: &Open, units: &HashMap<(String, String), String>) -> Closed {
        let window = self.balance.window_ms;
        let (mut inflow, mut outflow, mut stored) = (0.0, 0.0, 0.0);
        let mut reason = String::new();
        for (term, acc) in self.balance.terms.iter().zip(&open.terms) {
            let tag = format!("{}/{}", term.device, term.address);
            if let Some(mapped) = units.get(&(term.device.clone(), term.address.clone()))
                && *mapped != term.unit
            {
                reason = format!(
                    "{tag} is mapped in {mapped}, the balance expects {}",
                    term.unit
                );
                break;
            }
            match term.role {
                Role::In | Role::Out if acc.count == 0 => {
                    reason = format!("no good reading of {tag} in the window");
                    break;
                }
                Role::Store if acc.count < 2 || acc.last.1 <= acc.first.1 => {
                    reason = format!("{tag} needs two readings at different times in the window");
                    break;
                }
                Role::In => inflow += term.scale * acc.sum / acc.count as f64,
                Role::Out => outflow += term.scale * acc.sum / acc.count as f64,
                Role::Store => {
                    let seconds = (acc.last.1 - acc.first.1) as f64 / 1000.0;
                    stored += term.scale * (acc.last.0 - acc.first.0) / seconds;
                }
            }
        }
        let residual = inflow - outflow - stored;
        let allowed = self
            .balance
            .tolerance
            .max(self.balance.relative * inflow.abs());
        let state = if !reason.is_empty() {
            BalanceState::Gap
        } else if !residual.is_finite() || !allowed.is_finite() {
            reason = "the terms do not add up to a number".into();
            BalanceState::Gap
        } else if residual.abs() > allowed {
            BalanceState::Off
        } else {
            BalanceState::Holds
        };
        let gap = state == BalanceState::Gap;
        Closed {
            from_ms: index.saturating_mul(window),
            to_ms: index.saturating_add(1).saturating_mul(window),
            from_seq: open.from_seq,
            to_seq: open.to_seq,
            inflow: if gap { 0.0 } else { inflow },
            outflow: if gap { 0.0 } else { outflow },
            stored: if gap { 0.0 } else { stored },
            residual: if gap { 0.0 } else { residual },
            allowed: if allowed.is_finite() { allowed } else { 0.0 },
            state,
            reason,
            before: self.last_state,
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn settings() -> BalanceSettings {
        BalanceSettings {
            max_balances: 4,
            max_terms: 4,
            name_chars: 40,
            max_open_windows: 2,
            settle_ms: 1_000,
            min_window_ms: 1_000,
        }
    }

    #[test]
    fn hostile_files_are_refused_with_their_reason() {
        let s = settings();
        for (text, why) in [
            (
                "[[balance]]\nname=\"\"\nunit=\"kg\"\nwindow_ms=60000\ntolerance=1\n[[balance.term]]\nrole=\"in\"\ndevice=\"a\"\naddress=\"b\"\nunit=\"kg\"",
                "name",
            ),
            (
                "[[balance]]\nname=\"x\"\nunit=\"kg\"\nwindow_ms=10\ntolerance=1\nterm=[]",
                "window_ms",
            ),
            (
                "[[balance]]\nname=\"x\"\nunit=\"kg\"\nwindow_ms=60000\ntolerance=nan\nterm=[]",
                "tolerance",
            ),
            (
                "[[balance]]\nname=\"x\"\nunit=\"kg\"\nwindow_ms=60000\ntolerance=1\n[[balance.term]]\nrole=\"out\"\ndevice=\"a\"\naddress=\"b\"\nunit=\"kg\"\n[[balance.term]]\nrole=\"out\"\ndevice=\"a\"\naddress=\"c\"\nunit=\"kg\"",
                "nothing flows in",
            ),
            (
                "[[balance]]\nname=\"x\"\nunit=\"kg\"\nwindow_ms=60000\ntolerance=1\n[[balance.term]]\nrole=\"in\"\ndevice=\"a\"\naddress=\"b\"\nunit=\"kg\"\n[[balance.term]]\nrole=\"out\"\ndevice=\"a\"\naddress=\"b\"\nunit=\"kg\"",
                "twice",
            ),
            (
                "[[balance]]\nname=\"x\"\nunit=\"kg\"\nwindow_ms=60000\ntolerance=1\n[[balance.term]]\nrole=\"in\"\ndevice=\"a\"\naddress=\"b\"\nunit=\"kg\"\nscale=0\n[[balance.term]]\nrole=\"out\"\ndevice=\"a\"\naddress=\"c\"\nunit=\"kg\"",
                "scale",
            ),
            (
                "[[balance]]\nname=\"x\"\nunit=\"kg\"\nwindow_ms=60000\ntolerance=1\nmystery=1\nterm=[]",
                "mystery",
            ),
        ] {
            let err = parse(text, &s).unwrap_err();
            assert!(err.contains(why), "{err} does not say {why}");
        }
    }
}
