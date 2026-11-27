use crate::{Central, Direction, Library, Refused};
use serde::Deserialize;
use std::collections::BTreeSet;

#[derive(Deserialize)]
struct Card {
    #[serde(default)]
    edge_schema: Option<String>,
    #[serde(default)]
    target: Option<Target>,
}

/// What an output card says it can carry: the central groups it accepts, its shape, and the edge
/// schema it uses by default (the owner can swap it).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    /// The central groups the output accepts.
    pub accepts: BTreeSet<String>,
    /// Its shape (`tables`, `topic`, `path`, `series`, `cards`).
    pub style: String,
    /// The edge schema it uses by default (filled from the card's top-level `edge_schema`).
    #[serde(skip)]
    pub edge_schema: String,
}

impl Target {
    /// A card's `[target]`, if it has one, checked against the central schema and the library.
    /// A card with no `[target]` is `None`: its fit is unknown, never "takes everything".
    ///
    /// # Errors
    /// Not a card, an unknown group, no or an unknown edge schema, or one whose shape or
    /// direction does not match.
    pub fn of_card(
        text: &str,
        central: &Central,
        library: &Library,
    ) -> Result<Option<Self>, Refused> {
        let card: Card = toml::from_str(text).map_err(|e| Refused::new(format!("card: {e}")))?;
        let Some(mut target) = card.target else {
            return Ok(None);
        };
        if target.accepts.is_empty() {
            return Err(Refused::new("card target: accepts nothing"));
        }
        for group in &target.accepts {
            if !central.has_group(group) {
                return Err(Refused::new(format!(
                    "card target: {group} is not a central group"
                )));
            }
        }
        let id = card
            .edge_schema
            .ok_or_else(|| Refused::new("card target: no edge_schema"))?;
        let schema = library
            .get(&id)
            .ok_or_else(|| Refused::new(format!("card target: no edge schema {id}")))?;
        if !schema.directions.contains(&Direction::Out) {
            return Err(Refused::new(format!(
                "card target: {id} is not an outbound schema"
            )));
        }
        if schema.style != target.style {
            return Err(Refused::new(format!(
                "card target: style {} but {id} is {}",
                target.style, schema.style
            )));
        }
        target.edge_schema = id;
        Ok(Some(target))
    }

    /// The edge schema an inbound card names, if any, checked to be an inbound schema.
    ///
    /// # Errors
    /// Not a card, or it names an unknown or outbound-only schema.
    pub fn inbound_of_card(text: &str, library: &Library) -> Result<Option<String>, Refused> {
        let card: Card = toml::from_str(text).map_err(|e| Refused::new(format!("card: {e}")))?;
        let Some(id) = card.edge_schema else {
            return Ok(None);
        };
        if card.target.is_some() {
            return Ok(None);
        }
        let schema = library
            .get(&id)
            .ok_or_else(|| Refused::new(format!("card: no edge schema {id}")))?;
        if !schema.directions.contains(&Direction::In) {
            return Err(Refused::new(format!("card: {id} is not an inbound schema")));
        }
        Ok(Some(id))
    }
}
