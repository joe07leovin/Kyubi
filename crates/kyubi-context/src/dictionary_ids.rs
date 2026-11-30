//! Identities declared by the selected dictionary layers.
use std::{collections::BTreeMap, num::NonZeroU32};

/// The dictionary namespace of a legacy term or code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ConceptGroup {
    /// Equipment class name.
    EquipmentClass,
    /// Signal property name.
    SignalProperty,
    /// Unit code.
    Unit,
    /// Kind of link between two things (the key the schema packs and sealed links use).
    LinkKind,
}

impl ConceptGroup {
    /// Whether people's words name this group's meanings in source names, imports and rule
    /// sentences (machine kinds and measures). Units and link kinds have their own fields.
    pub fn named_by_words(self) -> bool {
        matches!(self, Self::EquipmentClass | Self::SignalProperty)
    }
}

/// Bidirectional lookup of permanent IDs and qualified legacy names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConceptIds {
    names: BTreeMap<NonZeroU32, (ConceptGroup, String)>,
    groups: BTreeMap<ConceptGroup, BTreeMap<String, NonZeroU32>>,
}

impl ConceptIds {
    /// Seek past an exclusive permanent ID and stream the remaining concepts in ID order.
    pub fn after(
        &self,
        cursor: Option<NonZeroU32>,
    ) -> impl Iterator<Item = (NonZeroU32, ConceptGroup, &str)> {
        use std::ops::Bound::{Excluded, Unbounded};
        self.names
            .range((cursor.map_or(Unbounded, Excluded), Unbounded))
            .map(|(id, (group, name))| (*id, *group, name.as_str()))
    }

    /// Resolve a published number in the selected dictionary.
    pub fn name(&self, id: NonZeroU32) -> Option<(ConceptGroup, &str)> {
        self.names
            .get(&id)
            .map(|(group, name)| (*group, name.as_str()))
    }

    /// The group a number belongs to.
    pub fn group(&self, id: NonZeroU32) -> Option<ConceptGroup> {
        self.names.get(&id).map(|(group, _)| *group)
    }

    /// Look up the number assigned to a legacy name in its own namespace.
    pub fn id(&self, group: ConceptGroup, name: &str) -> Option<NonZeroU32> {
        self.groups.get(&group)?.get(name).copied()
    }

    pub(crate) fn register(
        &mut self,
        group: ConceptGroup,
        name: &str,
        id: Option<NonZeroU32>,
        source: &str,
    ) -> Result<(), String> {
        let Some(id) = id else { return Ok(()) };
        if let Some((owner, alias)) = self.name(id) {
            if (owner, alias) == (group, name) {
                return Ok(());
            }
            return Err(format!(
                "{source}: concept ID {id} already belongs to {owner:?} {alias}"
            ));
        }
        if let Some(old) = self.id(group, name) {
            return Err(format!(
                "{source}: {group:?} {name} changes concept ID {old} to {id}"
            ));
        }
        self.names.insert(id, (group, name.to_owned()));
        self.groups
            .entry(group)
            .or_default()
            .insert(name.to_owned(), id);
        Ok(())
    }
}
