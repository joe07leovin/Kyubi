//! The packages that came with the program, in the simulator: EXAMPLE cards, installs held from
//! review to apply, each package's result. No file, catalogue or install.
use kyubi_engine_api::*;
use sha2::{Digest as _, Sha256};
use std::{collections::BTreeMap, sync::Mutex};

/// EXAMPLE packages: id, group, one line, tags.
const EXAMPLE: [(&str, &str, &str, &[&str]); 3] = [
    (
        "simulated-mqtt-in",
        "plant",
        "Reads JSON readings from an MQTT broker.",
        &["Plant", "MQTT"],
    ),
    (
        "simulated-opcua-in",
        "plant",
        "Reads an OPC UA server's variables.",
        &["Plant", "OPC UA"],
    ),
    (
        "simulated-sql-out",
        "out",
        "Sends sealed readings to a SQL table.",
        &["Out", "SQL"],
    ),
];
const ICON: &str = "M3 8h10";

pub(crate) struct PackagesSim {
    at_ms: i64,
    state: Mutex<State>,
}

struct State {
    installed: Vec<String>,
    last: Vec<InstallResultView>,
    reviews: BTreeMap<[u8; 32], (Caller, Vec<String>, Digest)>,
}

impl PackagesSim {
    pub(crate) fn new(at_ms: i64) -> Self {
        Self {
            at_ms,
            state: Mutex::new(State {
                installed: Vec::new(),
                last: Vec::new(),
                reviews: BTreeMap::new(),
            }),
        }
    }

    fn view_of(state: &State) -> PackagesView {
        let bundled: Vec<BundledPackageView> = EXAMPLE
            .iter()
            .map(|(id, group, line, tags)| BundledPackageView {
                id: (*id).to_owned(),
                title: (*tags).first().map(|t| (*t).to_owned()).unwrap_or_default(),
                version: "1.0.0".into(),
                group: (*group).to_owned(),
                description: (*line).to_owned(),
                icon: vec![ICON.to_owned()],
                tags: tags.iter().map(|t| (*t).to_owned()).collect(),
                suggested: false,
                installed: state.installed.iter().any(|i| i == id),
            })
            .collect();
        let mut hasher = Sha256::new();
        for b in &bundled {
            hasher.update(b.id.as_bytes());
            hasher.update([u8::from(b.installed)]);
        }
        PackagesView {
            view: Digest(kyubi_core::Hash32::from_bytes(hasher.finalize().into())),
            bundled,
            installing: false,
            last: state.last.clone(),
        }
    }

    pub(crate) fn view(&self) -> Result<PackagesView, Error> {
        Ok(Self::view_of(
            &*self.state.lock().map_err(|_| Error::Unavailable)?,
        ))
    }

    pub(crate) fn review(
        &self,
        caller: &Caller,
        change: &PackagesChange,
    ) -> Result<ReviewResult, Error> {
        caller.person.as_ref().ok_or(Error::Unauthorized)?;
        let mut state = self.state.lock().map_err(|_| Error::Unavailable)?;
        let view = Self::view_of(&state).view;
        if change.view != view {
            return Err(Error::Conflict);
        }
        let mut seen = std::collections::BTreeSet::new();
        if change.install.is_empty()
            || !change
                .install
                .iter()
                .all(|id| seen.insert(id) && EXAMPLE.iter().any(|(offered, ..)| offered == id))
        {
            return Err(Error::InvalidRequest);
        }
        let mut hasher = Sha256::new();
        hasher.update(serde_json::to_vec(caller).map_err(|_| Error::InvalidRequest)?);
        hasher.update(serde_json::to_vec(&change.install).map_err(|_| Error::InvalidRequest)?);
        hasher.update((state.reviews.len() as u64).to_be_bytes());
        let id: [u8; 32] = hasher.finalize().into();
        state
            .reviews
            .insert(id, (caller.clone(), change.install.clone(), view));
        Ok(ReviewResult::Ready(Review {
            digest: Digest(kyubi_core::Hash32::from_bytes(id)),
            expires_at_ms: self.at_ms.saturating_add(600_000),
            approval_required: false,
        }))
    }

    /// Apply a review: every chosen package installed at once; the progress it ended with.
    pub(crate) fn apply(&self, caller: &Caller, reviewed: &Apply) -> Result<Progress, Error> {
        let mut state = self.state.lock().map_err(|_| Error::Unavailable)?;
        let id = *reviewed.digest.0.as_bytes();
        match state.reviews.get(&id) {
            Some((owner, ..)) if owner == caller && reviewed.approvals.is_empty() => {}
            _ => return Err(Error::UnknownReview),
        }
        let (_, ids, view) = state.reviews.remove(&id).ok_or(Error::UnknownReview)?;
        if view != Self::view_of(&state).view {
            return Ok(Progress::Failed {
                error: Error::Conflict,
            });
        }
        state.last = ids
            .iter()
            .map(|id| {
                let before = state.installed.contains(id);
                InstallResultView {
                    id: id.clone(),
                    result: if before {
                        InstallOutcome::AlreadyInstalled
                    } else {
                        InstallOutcome::Installed
                    },
                    reason: None,
                }
            })
            .collect();
        for id in ids {
            if !state.installed.contains(&id) {
                state.installed.push(id);
            }
        }
        Ok(Progress::Complete { result: None })
    }
}
