//! The proposal a whole-site Ask drafted, and the plan item each of its edits answers, which
//! lets the engine apply each item once. The engine issues the Ask job and holds its plan; a person's edit is marked "from Ask"
//! only when it is one the plan of an Ask job the caller owns proposes, never because the
//! caller says so.
use crate::{Direction, Error, SetupEdit};
use serde::{Deserialize, Serialize};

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

    /// The plan item an edit answers, whatever ids or spacing the edit carries: the site name,
    /// the template, the schema, or an adapter in a direction. One job applies an item once, so
    /// a new connection id or a padded name is the same item. `None` for an edit no plan holds.
    #[must_use]
    pub fn item(edit: &SetupEdit) -> Option<String> {
        match edit {
            SetupEdit::SiteName { .. } => Some("name".to_owned()),
            SetupEdit::Template { id, .. } => Some(format!("template:{id}")),
            SetupEdit::Schema { pack } => Some(format!("schema:{pack}")),
            SetupEdit::Add {
                direction, adapter, ..
            } => Some(format!(
                "{}:{adapter}",
                match direction {
                    Direction::In => "in",
                    Direction::Out => "out",
                }
            )),
            _ => None,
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
    fn an_item_ignores_the_ids_and_spacing_of_the_edit() {
        let same = |a: &SetupEdit, b: &SetupEdit| SitePlan::item(a) == SitePlan::item(b);
        let name = |n: &str| SetupEdit::SiteName { name: n.into() };
        assert!(same(&name("East plant"), &name("  East plant ")));
        let mut other_id = add(Direction::In, "reader");
        if let SetupEdit::Add { id, .. } = &mut other_id {
            *id = "press-2".into();
        }
        assert!(same(&add(Direction::In, "reader"), &other_id));
        assert!(!same(
            &add(Direction::In, "reader"),
            &add(Direction::Out, "reader")
        ));
        assert!(!same(
            &add(Direction::In, "reader"),
            &add(Direction::In, "other")
        ));
        assert_eq!(SitePlan::item(&SetupEdit::Remove { id: "x".into() }), None);
    }
}
