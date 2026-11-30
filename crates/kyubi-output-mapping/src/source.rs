//! Inbound (docs/designs/output-mapping.md, section 2c): a source's names mapped into the
//! central schema through the same [`Contract`] an output uses, read the other way. The source's
//! edge schema says how its names read as levels ([`Address`]); each line maps a level (a source
//! field) to a central part; a pin maps one value of a level to one value of a part (the names
//! a person confirmed, `device=D7` to `machine=P-101`). A level mapped into a closed group (the
//! tree) places only the values pinned in the contract: a renamed device waits unplaced with
//! "contract broken: ..." instead of making a new machine. A name with another shape (a new
//! level) waits the same way. Every other tag keeps flowing.
//!
//! Kyubi proposes the contract ([`propose_source`]) from the naming pattern a person sees on
//! Tags, the source's own edge schema, the places already confirmed and the guesses from naming
//! packs and documents; a person confirms it through review, apply and seal. Nothing here names
//! a protocol, a level or a word: they are the packs' and the site's.
use crate::{
    Address, Central, Contract, Direction, EdgeField, EdgeSchema, Line, Refused, Settings,
};
use std::collections::{BTreeMap, BTreeSet};

/// One source's signed inbound contract with its own edge schema (its shape), kept where the
/// engine reads it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Signed {
    /// The source's own edge schema.
    pub schema: EdgeSchema,
    /// The contract in force.
    pub contract: Contract,
}

/// Where one tag goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Placed {
    /// Placed: each central part and its value.
    At(BTreeMap<String, String>),
    /// Waits unplaced, never mis-placed: why, `contract broken: ...` or `refused: ...`.
    Waits(String),
}

/// One tag of a source, as a proposal reads it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourceTag {
    /// The source's own name (its address).
    pub name: String,
    /// Its confirmed place, central part to value, when a person placed it.
    pub placed: Option<BTreeMap<String, String>>,
    /// Kyubi's guess of its place from naming packs and documents, central part to value.
    pub guess: BTreeMap<String, String>,
}

/// A naming pattern as a person sees it on Tags: the separator, each position's level (empty
/// for none) and each position's meanings (a value to what it means).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shape {
    /// The separator between positions.
    pub split: String,
    /// Each position's level, in order (a level of the site's schema); empty for none.
    pub roles: Vec<String>,
    /// Each position's meanings.
    pub meanings: Vec<BTreeMap<String, String>>,
}

/// What Kyubi proposes for one source: the source's own edge schema (its shape, saved as an
/// edge schema), the contract into the central schema, and the placed tags the contract cannot
/// reproduce: they stay placed exactly as they are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceProposal {
    /// The source's edge schema.
    pub schema: EdgeSchema,
    /// The proposed contract (version 0 until reviewed).
    pub contract: Contract,
    /// Placed tags the contract does not reproduce; their places are kept as they are.
    pub kept: Vec<String>,
    /// Placed tags the contract reproduces.
    pub reproduced: usize,
}

/// Tags sorted by a contract: how many it places, and the ones that wait, with why.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sorted {
    /// Tags placed.
    pub placed: usize,
    /// Tags that wait, with why.
    pub waiting: Vec<(String, String)>,
}

fn plain(text: &str, max: usize) -> bool {
    !text.is_empty() && text.len() <= max && !text.chars().any(char::is_control)
}

fn level_name(name: &str, max: usize) -> bool {
    plain(name, max) && !name.contains('=')
}

/// A pin side: `name=value`, or just `name`.
fn pin(text: &str) -> (&str, Option<&str>) {
    match text.split_once('=') {
        Some((name, value)) => (name, Some(value)),
        None => (text, None),
    }
}

/// Check an edge schema's `[address]`: one way to read names, plain level names, bounded.
pub(crate) fn check_address(
    schema: &EdgeSchema,
    address: &Address,
    settings: &Settings,
) -> Result<(), Refused> {
    let id = &schema.id;
    let max = settings.source.max_name_bytes;
    if address.split.is_empty() == address.marks.is_empty() {
        return Err(Refused::new(format!(
            "edge schema {id}: its address reads by a separator or by marks, one of them"
        )));
    }
    let names = address
        .head
        .iter()
        .chain(&address.tail)
        .chain(&address.levels)
        .chain(address.between.iter())
        .chain(address.marks.values())
        .chain(address.fixed.keys())
        .chain(std::iter::once(&address.whole));
    for name in names {
        if !level_name(name, max)
            || (!address.split.is_empty() && name.contains(address.split.as_str()))
        {
            return Err(Refused::new(format!(
                "edge schema {id}: a level name is empty, too long, or holds = or the separator"
            )));
        }
    }
    if address.marks.keys().any(|m| !plain(m, max)) {
        return Err(Refused::new(format!("edge schema {id}: an empty mark")));
    }
    if address.levels.len() > settings.source.max_levels
        || address.head.len() + address.tail.len() > settings.source.max_levels
    {
        return Err(Refused::new(format!(
            "edge schema {id}: more levels than max_levels"
        )));
    }
    let unique: BTreeSet<&String> = address.levels.iter().collect();
    if unique.len() != address.levels.len() {
        return Err(Refused::new(format!("edge schema {id}: a level twice")));
    }
    for level in address.levels.iter().chain(std::iter::once(&address.whole)) {
        if schema.field(level).is_none() {
            return Err(Refused::new(format!(
                "edge schema {id}: level {level} is not one of its fields"
            )));
        }
    }
    Ok(())
}

/// Check an inbound contract: the schema is used inbound, every field is the schema's (a pin's
/// value plain and bounded), every part central, a pin maps to a pinned part, types fit, no
/// line twice, structure within `max_lines` and pins within `max_values`.
pub(crate) fn check_in(
    contract: &Contract,
    schema: &EdgeSchema,
    central: &Central,
    settings: &Settings,
) -> Result<(), Refused> {
    let who = &contract.output;
    let max = settings.source.max_name_bytes;
    if !schema.directions.contains(&Direction::In) || schema.address.is_none() {
        return Err(Refused::new(format!(
            "contract for {who}: {} is not an inbound schema",
            schema.id
        )));
    }
    if contract.base != schema.cite() {
        return Err(Refused::new(format!(
            "contract for {who}: made for {}, not {}; the edge schema changed, re-sign the contract",
            contract.base,
            schema.cite()
        )));
    }
    let pins = contract
        .line
        .iter()
        .filter(|l| l.field.contains('='))
        .count();
    if contract.line.len() - pins > settings.max_lines || pins > settings.source.max_values {
        return Err(Refused::new(format!(
            "contract for {who}: more lines than max_lines or more names than max_values"
        )));
    }
    let mut seen = BTreeSet::new();
    let mut fed = BTreeSet::new();
    for l in &contract.line {
        let (field, value) = pin(&l.field);
        let (part, part_value) = pin(&l.part);
        let edge: &EdgeField = schema
            .field(field)
            .filter(|f| f.faces(Direction::In))
            .ok_or_else(|| {
                Refused::new(format!(
                    "contract for {who}: {field} is not a field of {}",
                    schema.id
                ))
            })?;
        let central_part = central.part(part).ok_or_else(|| {
            Refused::new(format!("contract for {who}: {part} is not a central part"))
        })?;
        if value.is_some() != part_value.is_some()
            || value.is_some_and(|v| !plain(v, max))
            || part_value.is_some_and(|v| !plain(v, max))
        {
            return Err(Refused::new(format!(
                "contract for {who}: a name of {field} must map to a name of {part}, each plain"
            )));
        }
        if !Central::fits(&edge.kind, &central_part.kind) {
            return Err(Refused::new(format!(
                "contract for {who}: {field} is {} but {part} is {}",
                edge.kind, central_part.kind
            )));
        }
        if !seen.insert((l.field.as_str(), part)) {
            return Err(Refused::new(format!(
                "contract for {who}: {} to {part} twice",
                l.field
            )));
        }
        if value.is_none() && !fed.insert(part) {
            return Err(Refused::new(format!(
                "contract for {who}: {part} is mapped from two fields"
            )));
        }
    }
    for g in &contract.losses {
        if !central.has_group(g) {
            return Err(Refused::new(format!(
                "contract for {who}: loses unknown {g}"
            )));
        }
    }
    Ok(())
}

/// A checked inbound contract, ready to place tags: built once, used for every name.
#[derive(Debug, Clone)]
pub struct Inbound<'a> {
    address: &'a Address,
    structural: BTreeMap<&'a str, Vec<&'a str>>,
    pins: BTreeMap<(&'a str, &'a str), Vec<(&'a str, &'a str)>>,
    closed: BTreeSet<&'a str>,
    max_name_bytes: usize,
    max_levels: usize,
}

impl<'a> Inbound<'a> {
    /// Ready an inbound contract (checked) over its edge schema.
    ///
    /// # Errors
    /// The contract is refused by its check, or the schema's address names no levels.
    pub fn new(
        contract: &'a Contract,
        schema: &'a EdgeSchema,
        central: &Central,
        settings: &Settings,
    ) -> Result<Self, Refused> {
        if contract.direction != Direction::In {
            return Err(Refused::new("not an inbound contract"));
        }
        check_in(contract, schema, central, settings)?;
        let address = schema
            .address
            .as_ref()
            .ok_or_else(|| Refused::new("not an inbound schema"))?;
        if address.marks.is_empty() && address.levels.is_empty() {
            return Err(Refused::new(format!(
                "{}: its address names no levels in order",
                schema.id
            )));
        }
        let mut structural: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        let mut pins: BTreeMap<(&str, &str), Vec<(&str, &str)>> = BTreeMap::new();
        let mut closed = BTreeSet::new();
        for l in &contract.line {
            match (pin(&l.field), pin(&l.part)) {
                ((field, Some(value)), (part, Some(part_value))) => {
                    pins.entry((field, value))
                        .or_default()
                        .push((part, part_value));
                    if central.closed(part) {
                        closed.insert(field);
                    }
                }
                ((field, _), (part, _)) => {
                    structural.entry(field).or_default().push(part);
                    if central.closed(part) {
                        closed.insert(field);
                    }
                }
            }
        }
        Ok(Self {
            address,
            structural,
            pins,
            closed,
            max_name_bytes: settings.source.max_name_bytes,
            max_levels: settings.source.max_levels,
        })
    }

    /// Where one tag goes: by a pin on its whole name (a messy name a person confirmed), else
    /// level by level. A name that does not read as the contract's shape, or a closed level's
    /// value no pin names, waits with "contract broken: ..."; a name too large, too deep or with
    /// a control character waits with "refused: ...". Nothing is ever guessed here.
    #[must_use]
    pub fn place(&self, name: &str) -> Placed {
        if name.is_empty() {
            return Placed::Waits("refused: an empty name".into());
        }
        if name.len() > self.max_name_bytes {
            return Placed::Waits(format!(
                "refused: a name of {} bytes, more than max_name_bytes",
                name.len()
            ));
        }
        if name.chars().any(char::is_control) {
            return Placed::Waits("refused: a name with a control character".into());
        }
        if let Some(parts) = self.pins.get(&(self.address.whole.as_str(), name)) {
            return Placed::At(
                parts
                    .iter()
                    .map(|(p, v)| ((*p).to_owned(), (*v).to_owned()))
                    .collect(),
            );
        }
        let levels = match self.read(name) {
            Ok(levels) => levels,
            Err(why) => return Placed::Waits(format!("contract broken: `{name}` {why}")),
        };
        let mut at = BTreeMap::new();
        for (level, value) in levels {
            if let Some(fixed) = self.address.fixed.get(level)
                && fixed != value
            {
                return Placed::Waits(format!(
                    "contract broken: `{name}`: {level} is `{value}`, the contract has `{fixed}`"
                ));
            }
            if let Some(parts) = self.pins.get(&(level, value)) {
                for (p, v) in parts {
                    at.insert((*p).to_owned(), (*v).to_owned());
                }
                continue;
            }
            if self.closed.contains(level) {
                return Placed::Waits(format!(
                    "contract broken: `{name}`: {level} `{value}` is not in the contract"
                ));
            }
            for p in self.structural.get(level).into_iter().flatten() {
                at.insert((*p).to_owned(), value.to_owned());
            }
        }
        if at.is_empty() {
            return Placed::Waits(format!(
                "contract broken: `{name}`: the contract maps none of its levels"
            ));
        }
        Placed::At(at)
    }

    /// A name as received, in pieces: each level's value marked with the source field (level)
    /// the contract reads it as, the marks and separators between them unmarked. A name the
    /// contract cannot read is one unmarked piece; nothing is guessed.
    #[must_use]
    pub fn segments(&self, name: &str) -> Vec<(String, Option<String>)> {
        let whole = || vec![(name.to_owned(), None)];
        if name.len() > self.max_name_bytes || name.chars().any(char::is_control) {
            return whole();
        }
        if self.pins.contains_key(&(self.address.whole.as_str(), name)) {
            return vec![(name.to_owned(), Some(self.address.whole.clone()))];
        }
        let Ok(levels) = self.read(name) else {
            return whole();
        };
        let mut out: Vec<(String, Option<String>)> = Vec::new();
        let mut at = 0;
        for (level, value) in levels {
            let Some(found) = name[at..].find(value) else {
                return whole();
            };
            if found > 0 {
                out.push((name[at..at + found].to_owned(), None));
            }
            out.push((value.to_owned(), Some(level.to_owned())));
            at += found + value.len();
        }
        if at < name.len() {
            out.push((name[at..].to_owned(), None));
        }
        out
    }

    /// A name's levels with their values, read as the contract's shape.
    fn read<'n>(&self, name: &'n str) -> Result<Vec<(&'a str, &'n str)>, String> {
        let a = self.address;
        if a.marks.is_empty() {
            let parts: Vec<&str> = name.split(a.split.as_str()).collect();
            if parts.len() > self.max_levels {
                return Err(format!("has more than {} levels", self.max_levels));
            }
            if parts.iter().any(|p| p.is_empty()) {
                return Err("has an empty level".into());
            }
            if parts.len() != a.levels.len() {
                return Err(format!(
                    "has {} levels, the contract has {}",
                    parts.len(),
                    a.levels.len()
                ));
            }
            return Ok(a.levels.iter().map(String::as_str).zip(parts).collect());
        }
        let mut out: Vec<(&'a str, &'n str)> = Vec::new();
        let mut rest = name;
        let starts = |text: &str| {
            a.marks
                .iter()
                .filter(|(m, _)| text.starts_with(m.as_str()))
                .max_by_key(|(m, _)| m.len())
                .map(|(m, l)| (m.len(), l.as_str()))
        };
        while !rest.is_empty() {
            let (len, level) = starts(rest).ok_or("does not start with a mark of the contract")?;
            let after = &rest[len..];
            let end = after
                .char_indices()
                .find(|(i, _)| starts(&after[*i..]).is_some())
                .map_or(after.len(), |(i, _)| i);
            let value = &after[..end];
            if value.is_empty() {
                return Err("has an empty level".into());
            }
            if out.iter().any(|(l, _)| *l == level) {
                return Err(format!("has {level} twice"));
            }
            if !a.levels.is_empty() && !a.levels.iter().any(|l| l == level) {
                return Err(format!("has a level {level} the contract does not"));
            }
            if out.len() >= self.max_levels {
                return Err(format!("has more than {} levels", self.max_levels));
            }
            out.push((level, value));
            rest = &after[end..];
        }
        Ok(out)
    }

    /// Sort many tags: how many are placed, and each one that waits, with why.
    pub fn sort<'n>(&self, names: impl IntoIterator<Item = &'n str>) -> Sorted {
        let mut sorted = Sorted::default();
        for name in names {
            match self.place(name) {
                Placed::At(_) => sorted.placed += 1,
                Placed::Waits(why) => sorted.waiting.push((name.to_owned(), why)),
            }
        }
        sorted
    }
}

/// A received name in pieces, as the source's contract reads it (the signed one, else Kyubi's
/// proposal): each level's value marked with its source field. Without a contract that reads,
/// the name is one unmarked piece.
#[must_use]
pub fn came_in_name(
    name: &str,
    signed: Option<&Signed>,
    proposal: Option<&SourceProposal>,
    central: &Central,
    settings: &Settings,
) -> Vec<(String, Option<String>)> {
    let read = signed
        .map(|s| (&s.contract, &s.schema))
        .or_else(|| proposal.map(|p| (&p.contract, &p.schema)));
    match read.and_then(|(c, schema)| Inbound::new(c, schema, central, settings).ok()) {
        Some(inbound) => inbound.segments(name),
        None => vec![(name.to_owned(), None)],
    }
}

/// A site's own levels (schema columns, `equipment`) as central parts (`machine`), through the
/// fields of the edge schemas given, first match wins: cells with no such field are left out.
#[must_use]
pub fn parts_of(cells: &[(String, String)], schemas: &[&EdgeSchema]) -> BTreeMap<String, String> {
    cells
        .iter()
        .filter_map(|(column, value)| {
            schemas
                .iter()
                .find_map(|s| s.field(column).and_then(|f| f.from.clone()))
                .map(|part| (part, value.clone()))
        })
        .collect()
}

/// The id of a source's own edge schema: `source-` and its name in letters, digits and `-`.
#[must_use]
pub fn schema_id(source: &str) -> String {
    let mut id = String::from("source");
    let mut dash = true;
    for c in source.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            if dash {
                id.push('-');
            }
            id.push(c);
            dash = false;
        } else {
            dash = true;
        }
    }
    id
}

/// Each position's level name: the pattern's level where it names one, else from the edge
/// schema's address, the tail from the right, the head from the left, the rest numbered.
fn level_names(depth: usize, address: &Address, roles: &[String]) -> Vec<String> {
    let mut names: Vec<Option<String>> = vec![None; depth];
    for (slot, role) in names.iter_mut().zip(roles) {
        if !role.is_empty() {
            *slot = Some(role.clone());
        }
    }
    if roles.iter().all(String::is_empty) {
        let tail = address.tail.len().min(depth);
        for j in 0..tail {
            names[depth - 1 - j] = Some(address.tail[address.tail.len() - 1 - j].clone());
        }
        for (slot, head) in names[..depth - tail].iter_mut().zip(&address.head) {
            *slot = Some(head.clone());
        }
    }
    let mut taken = BTreeSet::new();
    let mut between = 0usize;
    names
        .into_iter()
        .enumerate()
        .map(|(i, name)| {
            let name = name.unwrap_or_else(|| {
                between += 1;
                address
                    .between
                    .as_ref()
                    .map_or_else(|| (i + 1).to_string(), |b| format!("{b}{between}"))
            });
            if taken.insert(name.clone()) {
                name
            } else {
                let unique = format!("{name}{}", i + 1);
                taken.insert(unique.clone());
                unique
            }
        })
        .collect()
}

/// Propose the contract of one source: its shape from the naming pattern (else from the first
/// edge schema in `schemas` that says how names read, at the depth most of its names have), a
/// line from each level to the central part an edge schema maps it from, every value of a level
/// that names things pinned (the meanings the pattern gives, else the value itself), each placed
/// tag's place reproduced by a pin where it can be (else kept as it is), and a messy name Kyubi
/// guessed a place for pinned whole. `previous` is the source's edge schema in force: the same
/// shape keeps its version.
///
/// # Errors
/// No edge schema says how names read, no name to read a shape from, or more names than
/// `max_values`.
pub fn propose_source(
    source: &str,
    tags: &[SourceTag],
    schemas: &[&EdgeSchema],
    shape: Option<&Shape>,
    previous: Option<&EdgeSchema>,
    central: &Central,
    settings: &Settings,
) -> Result<SourceProposal, Refused> {
    let (vocab, vocab_address) = schemas
        .iter()
        .find_map(|s| s.address.as_ref().map(|a| (*s, a)))
        .ok_or_else(|| Refused::new(format!("{source}: no edge schema says how names read")))?;
    let max = settings.source.max_name_bytes;
    let readable = |name: &&str| plain(name, max);
    let mut address = Address {
        whole: vocab_address.whole.clone(),
        ..Address::default()
    };
    if let Some(shape) = shape.filter(|s| !s.split.is_empty()) {
        address.split.clone_from(&shape.split);
        address.levels = level_names(shape.roles.len(), vocab_address, &shape.roles);
    } else if vocab_address.marks.is_empty() {
        address.split.clone_from(&vocab_address.split);
        let mut depths: BTreeMap<usize, usize> = BTreeMap::new();
        for name in tags.iter().map(|t| t.name.as_str()).filter(readable) {
            let parts: Vec<&str> = name.split(address.split.as_str()).collect();
            if parts.len() <= settings.source.max_levels && parts.iter().all(|p| !p.is_empty()) {
                *depths.entry(parts.len()).or_default() += 1;
            }
        }
        let depth = depths
            .iter()
            .max_by_key(|(d, n)| (**n, **d))
            .map(|(d, _)| *d)
            .ok_or_else(|| Refused::new(format!("{source}: no name to read a shape from")))?;
        address.levels = level_names(depth, vocab_address, &[]);
    } else {
        address.marks.clone_from(&vocab_address.marks);
        let mut seen = Vec::new();
        for name in tags.iter().map(|t| t.name.as_str()).filter(readable) {
            for (mark, level) in &address.marks {
                if name.contains(mark.as_str()) && !seen.contains(level) {
                    seen.push(level.clone());
                }
            }
        }
        address.levels = address
            .marks
            .values()
            .filter(|l| seen.contains(l))
            .cloned()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
    }
    address.fixed = vocab_address
        .fixed
        .iter()
        .filter(|(l, _)| address.levels.contains(l))
        .map(|(l, v)| (l.clone(), v.clone()))
        .collect();
    let from_of = |level: &str| {
        schemas
            .iter()
            .find_map(|s| s.field(level).and_then(|f| f.from.clone()))
    };
    let mut field: Vec<EdgeField> = vec![EdgeField {
        name: address.whole.clone(),
        kind: "text".into(),
        from: None,
        required: false,
        direction: Some(Direction::In),
        object: None,
        guess: None,
        layout_column: false,
        described: None,
    }];
    for level in &address.levels {
        field.push(EdgeField {
            name: level.clone(),
            kind: "text".into(),
            from: from_of(level).filter(|p| {
                central
                    .part(p)
                    .is_some_and(|part| Central::fits("text", &part.kind))
            }),
            required: false,
            direction: Some(Direction::In),
            object: None,
            guess: None,
            layout_column: false,
            described: None,
        });
    }
    let mut schema = EdgeSchema {
        id: schema_id(source),
        version: 1,
        title: format!("{} ({source})", vocab.title),
        directions: BTreeSet::from([Direction::In]),
        style: "path".into(),
        template: None,
        native: BTreeMap::new(),
        discover: None,
        address: Some(address),
        field,
        table: Vec::new(),
        object: Vec::new(),
        fields_from: None,
    };
    if let Some(prev) = previous {
        schema.version = if prev.address == schema.address && prev.field == schema.field {
            prev.version
        } else {
            prev.version.saturating_add(1)
        };
    }
    schema.check(central, settings)?;
    let whole = schema
        .address
        .as_ref()
        .map(|a| a.whole.clone())
        .unwrap_or_default();
    let empty = |lines: Vec<Line>| Contract {
        output: source.into(),
        direction: Direction::In,
        version: 0,
        languages: Vec::new(),
        language: None,
        base: schema.cite(),
        losses: BTreeSet::new(),
        line: lines,
        table: Vec::new(),
    };
    // Each level a part is mapped from, and the pattern's meanings of that level.
    let levels = schema
        .address
        .as_ref()
        .map(|a| a.levels.clone())
        .unwrap_or_default();
    let part_of: BTreeMap<String, String> = levels
        .iter()
        .filter_map(|l| {
            schema
                .field(l)
                .and_then(|f| f.from.clone())
                .map(|p| (l.clone(), p))
        })
        .collect();
    let mut lines: BTreeMap<(String, String), Line> = BTreeMap::new();
    let put = |lines: &mut BTreeMap<(String, String), Line>, field: String, part: String| {
        lines
            .entry((field.clone(), pin(&part).0.to_owned()))
            .or_insert(Line {
                part,
                field,
                by: "proposed".into(),
            });
    };
    for (level, part) in &part_of {
        put(&mut lines, level.clone(), part.clone());
    }
    let probe_contract = empty(Vec::new());
    let probe = Inbound::new(&probe_contract, &schema, central, settings)?;
    let read = |name: &str| -> Option<Vec<(String, String)>> {
        if !plain(name, max) {
            return None;
        }
        probe.read(name).ok().map(|levels| {
            levels
                .into_iter()
                .map(|(l, v)| (l.to_owned(), v.to_owned()))
                .collect()
        })
    };
    let placed: Vec<(&SourceTag, &BTreeMap<String, String>)> = tags
        .iter()
        .filter_map(|t| t.placed.as_ref().map(|p| (t, p)))
        .collect();
    // 1. Places already confirmed: a pin wherever the place is not the name's own value.
    for (tag, want) in &placed {
        for (level, value) in read(&tag.name).unwrap_or_default() {
            let Some(part) = part_of.get(&level) else {
                continue;
            };
            if let Some(wanted) = want.get(part).filter(|w| plain(w, max))
                && (wanted != &value || central.closed(part))
            {
                put(
                    &mut lines,
                    format!("{level}={value}"),
                    format!("{part}={wanted}"),
                );
            }
        }
    }
    // 2. What the pattern on Tags says each value means.
    if let Some(shape) = shape {
        for (level, meanings) in levels.iter().zip(&shape.meanings) {
            let Some(part) = part_of.get(level) else {
                continue;
            };
            for (value, meaning) in meanings {
                if plain(value, max)
                    && plain(meaning, max)
                    && (meaning != value || central.closed(part))
                {
                    put(
                        &mut lines,
                        format!("{level}={value}"),
                        format!("{part}={meaning}"),
                    );
                }
            }
        }
    }
    // 3. Every other value of a level that names things: itself, for a person to confirm.
    for t in tags {
        for (level, value) in read(&t.name).unwrap_or_default() {
            if let Some(part) = part_of.get(&level).filter(|p| central.closed(p)) {
                put(
                    &mut lines,
                    format!("{level}={value}"),
                    format!("{part}={value}"),
                );
            }
        }
    }
    drop(probe);
    let draft = empty(lines.values().cloned().collect());
    let (kept, reproduced, messy) = {
        let inbound = Inbound::new(&draft, &schema, central, settings)?;
        let mut kept = Vec::new();
        let mut reproduced = 0usize;
        for (tag, want) in &placed {
            match inbound.place(&tag.name) {
                Placed::At(at) if want.iter().all(|(p, v)| at.get(p).is_none_or(|x| x == v)) => {
                    reproduced += 1;
                }
                _ => kept.push(tag.name.clone()),
            }
        }
        let messy: Vec<&SourceTag> = tags
            .iter()
            .filter(|t| t.placed.is_none() && !t.guess.is_empty() && plain(&t.name, max))
            .filter(|t| matches!(inbound.place(&t.name), Placed::Waits(_)))
            .collect();
        (kept, reproduced, messy)
    };
    // 4. Messy names Kyubi guessed a place for (naming packs, documents): pinned whole.
    for t in messy {
        for (part, value) in &t.guess {
            if central.part(part).is_some() && plain(value, max) {
                put(
                    &mut lines,
                    format!("{whole}={}", t.name),
                    format!("{part}={value}"),
                );
            }
        }
    }
    let contract = empty(lines.into_values().collect());
    check_in(&contract, &schema, central, settings)?;
    Ok(SourceProposal {
        schema,
        contract,
        kept,
        reproduced,
    })
}
