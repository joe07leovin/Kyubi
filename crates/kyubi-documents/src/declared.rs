//! Declared items: an item of a confirmed document that no machine of the plant was matched to
//! is in the model because the document says so (docs/designs/declared-items.md). A declaration
//! is a sealed record; nothing edits it. A later one with the same id supersedes it (a new
//! version of the document, a move) and a `DeclarationClosed` ends it (the source withdrawn,
//! the item given to a machine). Nothing here knows what kind of document declared an item:
//! any reader that gives its items an identifier and a name declares the same way. Where an
//! item sits and which concept its type word names are the model's to say ([`Placing`]).
use crate::side::{Documents, Kept};
use crate::{DocumentRecord, settings};
use kyubi_core::{DecodeError, Decoder, Encoder};
use sha2::{Digest as _, Sha256};
use std::collections::{BTreeMap, BTreeSet};

/// One declared item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declaration {
    /// Its stable identity: the same through every version of its document.
    pub id: String,
    /// The document version that declared it.
    pub version: String,
    /// The source's identifier for the item within that version.
    pub item: String,
    /// The item's name as the source wrote it.
    pub name: String,
    /// The reader whose words `name` and `word` are.
    pub reader: String,
    /// The source's own word for the item's type (empty when it gives none).
    pub word: String,
    /// The dictionary concept that word named when the item was declared; none when it named
    /// none. Never guessed.
    pub concept: Option<u32>,
    /// Its place in the plant tree: level and segment pairs from the top to the item itself.
    pub place: Vec<(String, String)>,
    /// Who confirmed the document.
    pub by: String,
    /// When.
    pub at_ms: i64,
}

/// A declaration that ended, with who ended it and when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Closed {
    /// What was declared.
    pub declaration: Declaration,
    /// Who made the change that closed it.
    pub by: String,
    /// When.
    pub at_ms: i64,
}

/// The identity of the item `item` of the document named `document`.
pub fn id(document: &str, item: &str) -> String {
    let named = serde_json::json!([document, item]).to_string();
    format!(
        "i{}",
        kyubi_fs::hex::encode(&Sha256::digest(named.as_bytes())[..12])
    )
}

/// Whether `text` has the form of a declaration's identity.
pub fn is_id(text: &str) -> bool {
    text.len() == 25
        && text.starts_with('i')
        && text[1..]
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A place as an item link names a machine (`item-machine:[item, owner]`): its segments from
/// the top, joined with `/`.
pub fn owner(place: &[(String, String)]) -> String {
    place
        .iter()
        .map(|(_, segment)| segment.as_str())
        .collect::<Vec<_>>()
        .join("/")
}

fn plain(text: &str) -> bool {
    !text.trim().is_empty() && !text.chars().any(char::is_control)
}

impl Declaration {
    pub(crate) fn encode(&self, enc: &mut Encoder) {
        enc.text(&self.id)
            .text(&self.version)
            .text(&self.item)
            .text(&self.name)
            .text(&self.reader)
            .text(&self.word);
        enc.u8(u8::from(self.concept.is_some()));
        if let Some(concept) = self.concept {
            enc.u32(concept);
        }
        enc.u32(u32::try_from(self.place.len()).unwrap_or(u32::MAX));
        for (level, segment) in &self.place {
            enc.text(level).text(segment);
        }
        enc.text(&self.by).i64(self.at_ms);
    }

    pub(crate) fn decode(dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        let id = dec.text()?.to_owned();
        let version = dec.text()?.to_owned();
        let item = dec.text()?.to_owned();
        let name = dec.text()?.to_owned();
        let reader = dec.text()?.to_owned();
        let word = dec.text()?.to_owned();
        let concept = if crate::present(dec)? {
            Some(dec.u32()?)
        } else {
            None
        };
        // The count is only believed as far as the record's own bytes go: a pair that is not
        // there ends the read with an error, and nothing is reserved ahead of it.
        let levels = dec.u32()?;
        let mut place = Vec::new();
        for _ in 0..levels {
            place.push((dec.text()?.to_owned(), dec.text()?.to_owned()));
        }
        Ok(Self {
            id,
            version,
            item,
            name,
            reader,
            word,
            concept,
            place,
            by: dec.text()?.to_owned(),
            at_ms: dec.i64()?,
        })
    }

    pub(crate) fn check(&self) -> Result<(), String> {
        if !is_id(&self.id) {
            return Err("a declaration has an identity".into());
        }
        if !plain(&self.item) || !plain(&self.name) || !plain(&self.reader) {
            return Err(
                "a declared item has an identifier, a name and a reader, in plain text".into(),
            );
        }
        if self.word.chars().any(char::is_control) || self.concept == Some(0) {
            return Err("a declared item's type is plain text and a concept number".into());
        }
        if self.place.is_empty() || self.place.iter().any(|(l, s)| !plain(l) || !plain(s)) {
            return Err("a declared item has a place in the plant".into());
        }
        if self.by.is_empty() {
            return Err("a declaration names who confirmed its document".into());
        }
        Ok(())
    }
}

/// What the model answers for the document engine when an item is declared. The document
/// engine knows no level, no schema and no dictionary; it asks.
pub trait Placing {
    /// Where the item `item` of the document `document` sits when its source gives no place:
    /// level and segment pairs from the top to the item itself.
    ///
    /// # Errors
    /// Why it has no place (said to a person, the item is not declared).
    fn place(&self, document: &str, item: &str) -> Result<Vec<(String, String)>, String>;
    /// The concept number the `reader`'s `word` names, if it names exactly one.
    fn concept(&self, reader: &str, word: &str) -> Option<u32>;
    /// Whether tags are mapped to the machine an item link names (`owner`, as [`owner`]
    /// writes a place): a machine that is there whatever the documents say.
    fn measured(&self, owner: &str) -> bool;
}

/// An item that was not declared, with why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// The document version.
    pub version: String,
    /// The source's identifier for the item.
    pub item: String,
    /// Why, in words.
    pub why: String,
}

/// What brings the declarations in line with the confirmed documents.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Outcome {
    /// The records to seal, in order.
    pub records: Vec<DocumentRecord>,
    /// Items that are not declared, with why.
    pub refused: Vec<Refusal>,
}

fn group(template: &str, document: &str) -> String {
    template.replace("{document}", document)
}

impl Documents {
    /// The open declarations, in identity order.
    pub fn declared(&self) -> impl Iterator<Item = &Declaration> {
        self.declared.values()
    }

    /// One open declaration.
    pub fn declaration(&self, id: &str) -> Option<&Declaration> {
        self.declared.get(id)
    }

    /// The latest closed declarations the read side keeps, oldest first, and how many older
    /// ones it no longer holds (they stay sealed).
    pub fn closed_declarations(&self) -> (impl Iterator<Item = &Closed>, u64) {
        (self.closed.iter(), self.closed_not_kept)
    }

    /// How many times what the documents say exists changed since this read side was built
    /// (a declaration, a decision, a link): a reader that holds a copy of [`Self::declared`]
    /// and [`Self::matched`] asks this before it reads them again.
    pub fn declared_changes(&self) -> u64 {
        self.declared_changes
    }

    /// The machines of the plant that items of confirmed documents were matched to: the
    /// item's identity and the machine as its link names it ([`owner`]). Such a machine is
    /// named by a source as much as a declared one is. An item with an open declaration of
    /// its own is not here; it is in [`Self::declared`].
    pub fn matched(&self) -> Vec<(String, String)> {
        let mut found = Vec::new();
        for kept in self.confirmed() {
            for (item, machine) in crate::filing::confirmed_item_owners(kept) {
                let id = id(&kept.name, &item);
                if !self.declared.contains_key(&id) {
                    found.push((id, machine));
                }
            }
        }
        found.sort();
        found
    }

    /// Declarations sealed beyond the read side's bound: not held here.
    pub fn declared_not_kept(&self) -> u64 {
        self.declared_not_kept
    }

    pub(crate) fn take_declared(&mut self, declaration: Declaration) {
        if !self.declared.contains_key(&declaration.id) && self.declared.len() >= self.declared_most
        {
            self.declared_not_kept += 1;
            return;
        }
        self.declared.insert(declaration.id.clone(), declaration);
        self.declared_changes += 1;
    }

    pub(crate) fn take_closed(&mut self, id: &str, version: &str, by: String, at_ms: i64) {
        // A close of another version than the open one came late: the newer one stands.
        if self.declared.get(id).is_none_or(|d| d.version != version) {
            return;
        }
        if let Some(declaration) = self.declared.remove(id) {
            self.declared_changes += 1;
            self.closed.push_back(Closed {
                declaration,
                by,
                at_ms,
            });
            while self.closed.len() > self.closed_most {
                self.closed.pop_front();
                self.closed_not_kept += 1;
            }
        }
    }

    fn confirmed(&self) -> impl Iterator<Item = &Kept> {
        self.kept
            .values()
            .filter(|k| k.decision.as_ref().is_some_and(|d| d.0))
    }

    /// The items that are to be declared, by identity, when the open declarations in `ending`
    /// are no machines to be matched to.
    fn wanted(
        &self,
        placing: &dyn Placing,
        ending: &BTreeSet<&str>,
    ) -> BTreeMap<String, (&Kept, crate::filing::Item<'_>)> {
        // Where the standing declarations are, as item links name a machine, and whose.
        let mut places: BTreeMap<String, Vec<&str>> = BTreeMap::new();
        for open in self
            .declared
            .values()
            .filter(|open| !ending.contains(open.id.as_str()))
        {
            places
                .entry(owner(&open.place))
                .or_default()
                .push(open.id.as_str());
        }
        let mut wanted: BTreeMap<String, (&Kept, crate::filing::Item<'_>)> = BTreeMap::new();
        for kept in self.confirmed() {
            let owners = crate::filing::confirmed_item_owners(kept);
            for item in crate::filing::items(kept).0 {
                let id = id(&kept.name, item.id);
                let matched = owners.get(item.id).is_some_and(|machine| {
                    placing.measured(machine)
                        || places
                            .get(machine)
                            .is_some_and(|ids| ids.iter().any(|other| *other != id))
                });
                if matched {
                    continue;
                }
                let newer = |held: &(&Kept, crate::filing::Item<'_>)| {
                    (kept.at_ms, &kept.version) > (held.0.at_ms, &held.0.version)
                };
                if wanted.get(&id).is_none_or(newer) {
                    wanted.insert(id, (kept, item));
                }
            }
        }
        wanted
    }

    /// The records that bring the declarations in line with the confirmed documents: the same
    /// function after a confirmation, a withdrawal and a restart, and it seals nothing when
    /// they are in line already. Wanted is every item of every confirmed version whose
    /// identifier the document uses once and that no sealed link gives to a machine of the
    /// plant; when several confirmed versions of one document hold the item, the newest. A
    /// link gives an item to a machine only while that machine is there without the item:
    /// tags are mapped to it, or another item's open declaration is at that place. So an item
    /// linked to the machine its own declaration made stays declared, and one linked to a
    /// machine another source declared becomes declared itself when that source is withdrawn.
    /// `by` and `at_ms` are who made the change that led here and when: they date a close
    /// that no decision on the document explains.
    pub fn reconcile(
        &self,
        limits: &settings::Declared,
        placing: &dyn Placing,
        by: &str,
        at_ms: i64,
    ) -> Outcome {
        let mut out = Outcome::default();
        // A declaration that this pass ends is no machine to be matched to. Which ones end
        // depends on what is matched, so it is settled in two steps: first with every open
        // declaration standing, then without the ones the first step ends. Two declarations
        // that each lean on the other both stay.
        let first = self.wanted(placing, &BTreeSet::new());
        let ending: BTreeSet<&str> = self
            .declared
            .keys()
            .filter(|id| !first.contains_key(*id))
            .map(String::as_str)
            .collect();
        let wanted = self.wanted(placing, &ending);
        for kept in self.confirmed() {
            out.refused.extend(
                crate::filing::items(kept)
                    .1
                    .into_iter()
                    .map(|item| Refusal {
                        version: kept.version.clone(),
                        item: item.to_owned(),
                        why: "the document uses this identifier for more than one item".into(),
                    }),
            );
        }
        for (id, open) in &self.declared {
            if wanted.contains_key(id) {
                continue;
            }
            // Dated by the decision that withdrew its document, else by the change at hand.
            let (who, when) = match self
                .kept
                .get(&open.version)
                .and_then(|k| k.decision.as_ref())
            {
                Some((false, who, when)) => (who.clone(), *when),
                _ => (by.to_owned(), at_ms),
            };
            out.records.push(DocumentRecord::DeclarationClosed {
                id: id.clone(),
                version: open.version.clone(),
                by: who,
                at_ms: when,
            });
        }
        let mut open = self.declared.len() - out.records.len();
        for (id, (kept, item)) in wanted {
            let held = self.declared.get(&id);
            if held.is_some_and(|d| d.version == kept.version) {
                continue;
            }
            let mut refuse = |why: String| {
                out.refused.push(Refusal {
                    version: kept.version.clone(),
                    item: item.id.to_owned(),
                    why,
                });
            };
            if [item.id, item.name]
                .iter()
                .any(|text| !plain(text) || text.len() > limits.name_bytes)
            {
                refuse(format!(
                    "its name and identifier are plain text of at most {} bytes",
                    limits.name_bytes
                ));
                continue;
            }
            if item.word.chars().any(char::is_control) || item.word.len() > limits.name_bytes {
                refuse("its type is not plain text".into());
                continue;
            }
            if held.is_none() && open >= limits.items {
                refuse(format!(
                    "the plant holds {} declared items, its limit",
                    limits.items
                ));
                continue;
            }
            // A place a person or an earlier version gave stands; else the model's rule.
            let place = match held {
                Some(held) => held.place.clone(),
                None => match placing.place(&group(&limits.group, &kept.name), item.name) {
                    Ok(place) => place,
                    Err(why) => {
                        refuse(why);
                        continue;
                    }
                },
            };
            let (confirmed_by, confirmed_at) = kept
                .decision
                .as_ref()
                .map_or((by.to_owned(), at_ms), |d| (d.1.clone(), d.2));
            let declaration = Declaration {
                id,
                version: kept.version.clone(),
                item: item.id.to_owned(),
                name: item.name.to_owned(),
                reader: item.reader.to_owned(),
                word: item.word.to_owned(),
                concept: (!item.word.is_empty())
                    .then(|| placing.concept(item.reader, item.word))
                    .flatten(),
                place,
                by: confirmed_by,
                at_ms: confirmed_at,
            };
            match declaration.check() {
                Ok(()) => {
                    if held.is_none() {
                        open += 1;
                    }
                    out.records.push(DocumentRecord::ItemDeclared(declaration));
                }
                Err(why) => refuse(why),
            }
        }
        out
    }
}

#[cfg(test)]
#[path = "declared_tests.rs"]
mod tests;
