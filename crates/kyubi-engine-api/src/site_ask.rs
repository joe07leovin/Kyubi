//! The proposal a whole-site Ask drafted, and the ledger that lets each of its edits be applied
//! once. The engine issues the Ask job and holds its plan; a person's edit is marked "from Ask"
//! only when it is one the plan of an Ask job the caller owns proposes, never because the
//! caller says so.
use crate::{Direction, Error, SetupEdit};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, sync::Mutex};

/// What a whole-site Ask proposed: choices by id, never settings, credentials or a signature.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SitePlan {
    pub name: Option<String>,
    pub template: Option<String>,
    pub schema: Option<String>,
    pub sources: Vec<String>,
    pub outputs: Vec<String>,
}

impl SitePlan {
    /// Read the plan the engine kept for an Ask job.
    ///
    /// # Errors
    /// The text is not a plan.
    pub fn parse(text: &str) -> Result<Self, Error> {
        serde_json::from_str(text).map_err(|_| Error::InvalidRequest)
    }

    /// Whether this edit is one the plan proposes: the site name as given, the template or
    /// schema it names, or an offered adapter it lists in the edit's direction.
    #[must_use]
    pub fn permits(&self, edit: &SetupEdit) -> bool {
        match edit {
            SetupEdit::SiteName { name } => self
                .name
                .as_deref()
                .is_some_and(|proposed| proposed.trim() == name.trim()),
            SetupEdit::Template { id, .. } => self.template.as_ref() == Some(id),
            SetupEdit::Schema { pack } => self.schema.as_ref() == Some(pack),
            SetupEdit::Add {
                direction, adapter, ..
            } => match direction {
                Direction::In => &self.sources,
                Direction::Out => &self.outputs,
            }
            .contains(adapter),
            _ => false,
        }
    }
}

/// The edits already applied from each Ask job: one job proposes an edit once.
#[derive(Debug, Default)]
pub struct AskLedger {
    spent: Mutex<BTreeSet<(String, String)>>,
}

impl AskLedger {
    fn key(job: &str, edit: &SetupEdit) -> Result<(String, String), Error> {
        let edit = serde_json::to_string(edit).map_err(|_| Error::InvalidRequest)?;
        Ok((job.to_owned(), edit))
    }

    /// Whether this job's edit was already applied.
    ///
    /// # Errors
    /// The ledger is unavailable.
    pub fn is_spent(&self, job: &str, edit: &SetupEdit) -> Result<bool, Error> {
        let key = Self::key(job, edit)?;
        Ok(self
            .spent
            .lock()
            .map_err(|_| Error::Unavailable)?
            .contains(&key))
    }

    /// Record the edit as applied; `Conflict` when it already was. Entries of jobs that are no
    /// longer held (`live` says false) are dropped, so the ledger stays as small as the jobs.
    ///
    /// # Errors
    /// Already applied, or the ledger is unavailable.
    pub fn spend(
        &self,
        job: &str,
        edit: &SetupEdit,
        live: impl Fn(&str) -> bool,
    ) -> Result<(), Error> {
        let key = Self::key(job, edit)?;
        let mut spent = self.spent.lock().map_err(|_| Error::Unavailable)?;
        spent.retain(|(id, _)| live(id));
        if !spent.insert(key) {
            return Err(Error::Conflict);
        }
        Ok(())
    }
}

impl AskLedger {
    /// Give an edit back when storing it failed, so the same proposal can be tried again.
    pub fn release(&self, job: &str, edit: &SetupEdit) {
        if let (Ok(key), Ok(mut spent)) = (Self::key(job, edit), self.spent.lock()) {
            spent.remove(&key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan() -> SitePlan {
        SitePlan {
            name: Some("East plant".into()),
            template: None,
            schema: Some("isa88".into()),
            sources: vec!["reader".into()],
            outputs: vec![],
        }
    }

    fn add(direction: Direction, adapter: &str) -> SetupEdit {
        SetupEdit::Add {
            direction,
            id: "press-1".into(),
            adapter: adapter.into(),
            version: "1".into(),
        }
    }

    #[test]
    fn a_plan_permits_only_what_it_proposes() {
        let plan = plan();
        assert!(plan.permits(&SetupEdit::SiteName {
            name: " East plant ".into()
        }));
        assert!(plan.permits(&SetupEdit::Schema {
            pack: "isa88".into()
        }));
        assert!(plan.permits(&add(Direction::In, "reader")));
        for other in [
            SetupEdit::SiteName {
                name: "West plant".into(),
            },
            SetupEdit::Schema {
                pack: "other".into(),
            },
            SetupEdit::Template {
                id: "any".into(),
                schema: None,
            },
            add(Direction::Out, "reader"),
            add(Direction::In, "sender"),
        ] {
            assert!(!plan.permits(&other), "{other:?}");
        }
    }

    #[test]
    fn an_edit_is_spent_once_and_forgotten_with_its_job() {
        let ledger = AskLedger::default();
        let edit = SetupEdit::Schema {
            pack: "isa88".into(),
        };
        assert!(!ledger.is_spent("job-1", &edit).unwrap_or(true));
        assert_eq!(ledger.spend("job-1", &edit, |_| true), Ok(()));
        assert!(ledger.is_spent("job-1", &edit).unwrap_or(false));
        assert_eq!(
            ledger.spend("job-1", &edit, |_| true),
            Err(Error::Conflict)
        );
        // The job is gone: its entries go, and the id could not be used again anyway.
        assert_eq!(ledger.spend("job-2", &edit, |id| id == "job-2"), Ok(()));
        assert!(!ledger.is_spent("job-1", &edit).unwrap_or(true));
    }
}
