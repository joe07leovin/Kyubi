//! Rule-based pre-fill of a mapping row from the PLC tag's name (ADR 0009, "Tag splitting"). Pure
//! and without any model: the tag is split on `/ . _ -` and each piece is read through ISA-5.1
//! letter codes, equipment codes, unit and area names, ONT-001 words, and the engineer's own
//! site rules and confirmed rows. A cell stays blank when nothing is sure. A pre-filled cell is a
//! guess (see [`RawMappingRow::record_guesses`]); it never confirms a row.

/// Existing naming-rule file format, preserved across context migration.
pub const RULES_FILE: &str = "site-rules.csv";
use std::collections::{BTreeMap, HashMap};

use crate::mapping_ontology::Ontology;
use crate::mapping_rules::{MappingStatus, RawMappingRow};
use crate::mapping_schema::{MappingSchema, col};
use crate::mapping_suggest::{
    looks_like_area, looks_like_unit, strip_parent_prefix, suggest_segment,
};

/// What a site rule says a tag means.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum RuleMeans {
    /// The equipment's class (ONT-001), e.g. `tank`.
    EquipmentClass(String),
    /// What the tag measures (ONT-001), e.g. `level`.
    Measures(String),
    /// The engineering unit, e.g. `m3/h`.
    EngUnits(String),
    /// The ISA-95 area.
    Area(String),
    /// The process unit.
    ProcessUnit(String),
}

impl RuleMeans {
    /// The name shown in the "means" column of the Site rules sheet.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::EquipmentClass(_) => "equipment class",
            Self::Measures(_) => "measures",
            Self::EngUnits(_) => "eng. units",
            Self::Area(_) => "area",
            Self::ProcessUnit(_) => "process unit",
        }
    }

    /// The value the rule gives.
    pub fn value(&self) -> &str {
        match self {
            Self::EquipmentClass(v)
            | Self::Measures(v)
            | Self::EngUnits(v)
            | Self::Area(v)
            | Self::ProcessUnit(v) => v,
        }
    }

    /// Builds a rule's meaning from the kind's name (any case) and a value.
    pub fn from_kind(kind: &str, value: &str) -> Option<Self> {
        let value = value.trim().to_owned();
        match kind.trim().to_ascii_lowercase().as_str() {
            "equipment class" => Some(Self::EquipmentClass(value)),
            "measures" => Some(Self::Measures(value)),
            "eng. units" => Some(Self::EngUnits(value)),
            "area" => Some(Self::Area(value)),
            "process unit" => Some(Self::ProcessUnit(value)),
            _ => None,
        }
    }
}

/// Existing naming-rule vocabulary, offered only for declared destination fields.
pub fn rule_kinds(schema: &MappingSchema) -> Vec<&'static str> {
    [
        ("equipment class", "equipment_class"),
        ("measures", "signal_property"),
        ("eng. units", "uom"),
        ("area", "area"),
        ("process unit", "unit"),
    ]
    .into_iter()
    .filter(|(_, key)| schema.naming().contains_key(*key))
    .map(|(label, _)| label)
    .collect()
}

/// "A tag that contains this means that": one line of the Site rules sheet.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct SiteRule {
    /// The text a tag contains, matched without regard to case.
    pub contains: String,
    /// What it means.
    pub means: RuleMeans,
}

/// Splits a tag on `/`, `.`, `_`, `-` and spaces; empty pieces are dropped.
pub fn split_tag(text: &str) -> Vec<String> {
    text.split(['/', '.', '_', '-', ' '])
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .collect()
}

/// What the confirmed rows already say, so a new tag next to a known piece of equipment gets the
/// same place.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Known {
    equipment_place: HashMap<String, (String, String)>,
    unit_area: HashMap<String, String>,
}

impl Known {
    /// Learns from the rows an engineer has confirmed.
    pub fn from_rows(rows: &[RawMappingRow], schema: &MappingSchema) -> Self {
        let cell = |row: &RawMappingRow, key: &str| {
            schema
                .naming()
                .get(key)
                .map_or(String::new(), |name| row.cell(name).to_owned())
        };
        let mut known = Self::default();
        for row in rows {
            if MappingStatus::parse(&row.status) != Some(MappingStatus::Confirmed) {
                continue;
            }
            if !cell(row, "equipment").is_empty()
                && (!cell(row, "unit").is_empty() || !cell(row, "area").is_empty())
            {
                known
                    .equipment_place
                    .entry(cell(row, "equipment").to_lowercase())
                    .or_insert_with(|| (cell(row, "area").clone(), cell(row, "unit").clone()));
            }
            if !cell(row, "unit").is_empty() && !cell(row, "area").is_empty() {
                known
                    .unit_area
                    .entry(cell(row, "unit").to_lowercase())
                    .or_insert_with(|| cell(row, "area").clone());
            }
        }
        known
    }
}

/// The cells guessed for one tag; empty text where nothing is sure.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TagGuess {
    /// ISA-95 area.
    pub area: String,
    /// The process unit.
    pub unit: String,
    /// The equipment's name, e.g. `tk-201`.
    pub equipment: String,
    /// The equipment's class (ONT-001).
    pub equipment_class: String,
    /// What the tag is on the machine, e.g. `temperature`, `agitator-running`.
    pub signal: String,
    /// The instrument tag (ISA-5.1), as written in the PLC tag, e.g. `LT-201`; empty if the PLC
    /// tag has none.
    pub instrument: String,
    /// What it measures (ONT-001).
    pub measures: String,
    /// The engineering unit, from a site rule.
    pub eng_units: String,
    /// The ISA-88 role, `None` unless the name says so.
    pub batch_role: Option<String>,
    /// Why the tag is not a process signal (a diagnostic, a spare); the row is then set to No.
    pub ignore_reason: Option<String>,
}

/// The pre-fill: ontology, the site's rules and what the confirmed rows say.
#[derive(Debug, Clone, Copy)]
pub struct Prefill<'a> {
    ontology: &'a Ontology,
    rules: &'a [SiteRule],
    known: &'a Known,
    schema: &'a MappingSchema,
}

/// Succeeding letters of an ISA-5.1 tag: alarm, controller, differential, element, glass, high,
/// indicate, control station, low, orifice, totalizer, record, switch, transmit, valve, unclassified,
/// relay, drive.
const ISA_FUNCTION_LETTERS: &str = "ACDEGHIKLOQRSTVXYZ";

/// A token that is an ISA-5.1 function code: two to four capitals, the first a measured variable
/// (the ontology's property for that letter), the rest function letters (`LT`, `FIC`, `PSH`);
/// digits may follow in the same token (`LT201`). Returns the measured variable and the digits
/// that followed.
fn isa_code<'t>(ontology: &Ontology, token: &'t str) -> Option<(String, &'t str)> {
    let letters = token.chars().take_while(char::is_ascii_uppercase).count();
    let digits = &token[letters..];
    if !(2..=4).contains(&letters) || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let mut chars = token[..letters].chars();
    let first = chars.next()?;
    chars
        .all(|c| ISA_FUNCTION_LETTERS.contains(c))
        .then(|| ontology.measure_of_isa_letter(first))
        .flatten()
        .map(|m| (m.to_owned(), digits))
}

fn is_number_token(token: &str) -> bool {
    let digits = token.chars().take_while(char::is_ascii_digit).count();
    digits > 0
        && token[digits..].chars().all(|c| c.is_ascii_alphabetic())
        && token.len() - digits <= 1
}

/// Lowercase words of a name, split at the separators, at CamelCase and at letter/digit edges.
fn words(name: &str) -> Vec<String> {
    let mut out = Vec::new();
    for token in split_tag(name) {
        let mut word = String::new();
        let mut previous: Option<char> = None;
        for c in token.chars() {
            let boundary = previous.is_some_and(|p| {
                (p.is_ascii_lowercase() && c.is_ascii_uppercase())
                    || (p.is_ascii_alphabetic() != c.is_ascii_alphabetic())
            });
            if boundary && !word.is_empty() {
                out.push(std::mem::take(&mut word));
            }
            word.push(c.to_ascii_lowercase());
            previous = Some(c);
        }
        if !word.is_empty() {
            out.push(word);
        }
    }
    out
}

fn batch_role_of(words: &[String]) -> Option<String> {
    words.iter().find_map(|w| match w.as_str() {
        "batch" | "batchid" => Some("batch_id".to_owned()),
        "recipe" => Some("recipe".to_owned()),
        "phase" => Some("phase".to_owned()),
        "operation" => Some("operation".to_owned()),
        "procedure" => Some("procedure".to_owned()),
        _ => None,
    })
}

impl<'a> Prefill<'a> {
    /// A pre-fill over `ontology`, the site's `rules` and what `known` rows say.
    pub fn new(
        ontology: &'a Ontology,
        rules: &'a [SiteRule],
        known: &'a Known,
        schema: &'a MappingSchema,
    ) -> Self {
        Self {
            ontology,
            rules,
            known,
            schema,
        }
    }

    /// Guesses the cells for a tag: its browse names (root first, the variable last), its adapter-supplied name
    /// and, if the server gave one, its engineering unit. `base` is what is already known (the
    /// browse tree's suggestions): a heuristic fills only what is blank, except that an equipment
    /// code in the name beats the folder the tree suggested. Site rules beat everything.
    pub fn guess<S: AsRef<str>>(
        &self,
        names: &[S],
        tag_name: &str,
        uom: Option<&str>,
        base: TagGuess,
    ) -> TagGuess {
        let names: Vec<&str> = names.iter().map(AsRef::as_ref).collect();
        let own = names.last().copied().unwrap_or(tag_name);
        if self.schema.naming().is_empty() {
            return TagGuess::default();
        }
        let mut guess = base;
        let mut equipment_found = false;
        // Tokens of the variable's own name that an equipment code or instrument tag used up.
        let mut used: Vec<usize> = Vec::new();

        // From the variable's own name outward: the nearest wins.
        for (depth, name) in names.iter().rev().enumerate() {
            let tokens = split_tag(name);
            if guess.instrument.is_empty()
                && let Some((tag, measure, span)) = self.instrument_in(&tokens)
            {
                guess.instrument = tag;
                guess.measures = measure;
                if depth == 0 {
                    used.extend(span);
                }
            }
            if !equipment_found && let Some((equipment, class, span)) = self.equipment_in(&tokens) {
                equipment_found = true;
                guess.equipment = equipment;
                guess.equipment_class = class;
                if depth == 0 {
                    used.extend(span);
                }
            }
            for window in windows(&tokens) {
                if guess.unit.is_empty() && looks_like_unit(&window) {
                    guess.unit = window.clone();
                }
                if guess.area.is_empty() && looks_like_area(&window) {
                    guess.area = window;
                }
            }
        }
        // A folder (Instruments, Diag, Reactors) or a unit (U300) is not a machine.
        if !equipment_found && is_folder(&guess.equipment) {
            guess.equipment.clear();
            guess.equipment_class.clear();
        }
        // The signal: the variable's name without the equipment code or instrument tag in it.
        let parent = names.len().checked_sub(2).map_or("", |i| names[i]);
        let own_tokens = split_tag(strip_parent_prefix(own, parent).unwrap_or(own));
        let rest: Vec<String> = own_tokens
            .iter()
            .enumerate()
            .filter(|(i, _)| !used.contains(i))
            .map(|(_, t)| t.clone())
            .collect();
        if used.is_empty() {
            let named = slug(&own_tokens);
            if !named.is_empty() {
                guess.signal = named;
            }
        } else if rest.is_empty() {
            guess.signal.clone_from(&guess.measures);
        } else {
            guess.signal = slug(&rest);
        }
        // An abbreviation of a property (Temp -> temperature) is written out. Any other synonym
        // (Running -> state) sets Measures only; the Signal keeps the PLC's own word.
        let single = if used.is_empty() { &own_tokens } else { &rest };
        if let [only] = single.as_slice()
            && let Some(property) = self.ontology.suggest_property(None, only)
            && property.starts_with(&only.to_lowercase())
        {
            guess.signal = property;
        }
        if guess.measures.is_empty()
            && let Some(found) = self.ontology.suggest_property(uom, own).or_else(|| {
                split_tag(own)
                    .iter()
                    .find_map(|t| self.ontology.suggest_property(None, t))
            })
        {
            guess.measures = found;
        }
        let all_words: Vec<String> = names.iter().flat_map(|n| words(n)).collect();
        guess.batch_role = batch_role_of(&words(own)).or_else(|| batch_role_of(&all_words));
        guess.ignore_reason = ignore_reason_of(&all_words);

        // What the confirmed rows already say about this equipment.
        if let Some((area, unit)) = self
            .known
            .equipment_place
            .get(&guess.equipment.to_lowercase())
        {
            if guess.unit.is_empty() {
                guess.unit.clone_from(unit);
            }
            if guess.area.is_empty() {
                guess.area.clone_from(area);
            }
        }
        if guess.area.is_empty()
            && let Some(area) = self.known.unit_area.get(&guess.unit.to_lowercase())
        {
            guess.area.clone_from(area);
        }

        // The site's own rules beat the built-in guesses.
        let tag = [names.join("/"), tag_name.to_owned()]
            .join("/")
            .to_lowercase();
        for rule in self.rules {
            if rule.contains.is_empty() || !tag.contains(&rule.contains.to_lowercase()) {
                continue;
            }
            let value = rule.means.value().to_owned();
            match &rule.means {
                RuleMeans::EquipmentClass(_) => guess.equipment_class = value,
                RuleMeans::Measures(_) => guess.measures = value,
                RuleMeans::EngUnits(_) => guess.eng_units = value,
                RuleMeans::Area(_) => guess.area = value,
                RuleMeans::ProcessUnit(_) => guess.unit = value,
            }
        }
        if let Some(limit) = self.schema.segment_limit()
            && let Some(normalized) =
                crate::mapping_suggest::suggest_segment_with_limit(&guess.signal, limit)
        {
            guess.signal = normalized;
        }
        if guess
            .batch_role
            .as_ref()
            .is_some_and(|role| !self.schema.roles().iter().any(|r| r.id == *role))
        {
            guess.batch_role = None;
        }
        guess
    }

    /// Apply naming results only to columns explicitly bound by the selected pack.
    pub fn fill_row(
        &self,
        row: &mut RawMappingRow,
        variable: &kyubi_core::discovery::BrowseVariable,
        properties: Option<&kyubi_core::discovery::EngineeringProperties>,
    ) {
        if self.schema.naming().is_empty() {
            return;
        }
        let parts = crate::mapping_suggest::suggest_parts(
            &variable.path,
            self.schema.segment_limit().unwrap_or(usize::MAX),
        );
        let text = |p: &Option<crate::mapping_suggest::SuggestedPart>| {
            p.as_ref().map_or_else(String::new, |p| p.original.clone())
        };
        let uom = properties
            .and_then(|p| p.unit.as_ref())
            .map_or_else(String::new, ToString::to_string);
        let parent = variable
            .path
            .len()
            .checked_sub(2)
            .map_or("", |i| variable.path[i].as_str());
        let own = variable.path.last().map_or("", String::as_str);
        let base = TagGuess {
            area: text(&parts.area),
            unit: text(&parts.unit),
            equipment: text(&parts.equipment),
            equipment_class: self
                .ontology
                .suggest_class(variable.parent_type.as_deref(), parent)
                .unwrap_or_default(),
            signal: parts
                .signal
                .as_ref()
                .map_or_else(String::new, |p| p.segment.clone()),
            measures: self
                .ontology
                .suggest_property((!uom.is_empty()).then_some(uom.as_str()), own)
                .unwrap_or_default(),
            ..TagGuess::default()
        };
        let guess = self.guess(
            &variable.path,
            &variable.name,
            (!uom.is_empty()).then_some(uom.as_str()),
            base,
        );
        let uom = crate::mapping_ontology::unit_code(
            self.ontology.units(),
            if uom.is_empty() {
                &guess.eng_units
            } else {
                &uom
            },
        )
        .to_owned();
        let values = [
            ("area", guess.area),
            ("unit", guess.unit),
            ("equipment", guess.equipment),
            ("signal", guess.signal),
            ("instrument_tag", guess.instrument),
            ("equipment_class", guess.equipment_class),
            ("signal_property", guess.measures),
            ("batch_role", guess.batch_role.unwrap_or_default()),
            ("uom", uom),
        ];
        for (key, value) in values {
            if let Some(field) = self.schema.naming().get(key) {
                row.set_cell(field, value);
                if key != "uom" {
                    row.record_guess(field);
                }
            }
        }
        if let Some(why) = guess.ignore_reason {
            row.reason = format!("Suggest No: {why}");
        }
        if let Some(range) = properties.and_then(|p| p.range) {
            if self.schema.column(col::MIN, None).is_some() {
                row.min = range.min().to_string();
            }
            if self.schema.column(col::MAX, None).is_some() {
                row.max = range.max().to_string();
            }
        }
    }

    /// An ISA-5.1 tag among `tokens`: `(instrument tag, measured variable)`.
    fn instrument_in(&self, tokens: &[String]) -> Option<(String, String, Vec<usize>)> {
        for (i, token) in tokens.iter().enumerate() {
            let Some((measure, digits)) = isa_code(self.ontology, token) else {
                continue;
            };
            // `TK201` is a tank, not a temperature transmitter.
            if self
                .ontology
                .suggest_class(None, &format!("{token}-1"))
                .is_some()
            {
                continue;
            }
            if !self.ontology.has_property(&measure) {
                continue;
            }
            let (tag, span) = if digits.is_empty() {
                match tokens.get(i + 1).filter(|n| is_number_token(n)) {
                    Some(number) => (format!("{token}-{number}"), vec![i, i + 1]),
                    None => continue,
                }
            } else {
                (token.clone(), vec![i])
            };
            return Some((tag, measure, span));
        }
        None
    }

    /// An equipment code among `tokens` (`TK` `201`, `P205`): `(name, class)`.
    fn equipment_in(&self, tokens: &[String]) -> Option<(String, String, Vec<usize>)> {
        for (i, token) in tokens.iter().enumerate() {
            let letters = token.chars().take_while(char::is_ascii_alphabetic).count();
            let rest = &token[letters..];
            let (text, span) = if letters > 0 && letters <= 3 && is_number_token(rest) {
                (format!("{}-{}", &token[..letters], rest), vec![i])
            } else if letters == token.len() && (1..=3).contains(&letters) {
                match tokens.get(i + 1).filter(|n| is_number_token(n)) {
                    Some(number) => (format!("{token}-{number}"), vec![i, i + 1]),
                    None => continue,
                }
            } else {
                continue;
            };
            if let Some(class) = self.ontology.suggest_class(None, &text) {
                return Some((text, class, span));
            }
        }
        None
    }
}

/// The words of `tokens` as one signal name: `current-phase`, `agitator-running`.
fn slug(tokens: &[String]) -> String {
    let all: Vec<String> = tokens.iter().flat_map(|t| words(t)).collect();
    suggest_segment(&all.join("-")).unwrap_or_default()
}

/// Whether a name is a folder, not a machine: a unit or an area, a plural (`Reactors`), or a
/// word that groups tags (`Instruments`, `Diag`, `Batch`).
fn is_folder(name: &str) -> bool {
    const GROUPS: [&str; 12] = [
        "instruments",
        "instrument",
        "diag",
        "diagnostics",
        "batch",
        "io",
        "plant",
        "system",
        "spare",
        "spares",
        "misc",
        "general",
    ];
    let lower = name.to_lowercase();
    !name.is_empty()
        && (looks_like_unit(name)
            || looks_like_area(name)
            || GROUPS.contains(&lower.as_str())
            || (lower.ends_with('s') && !lower.chars().any(|c| c.is_ascii_digit())))
}

/// Why a tag is not a process signal, from the words of its names: diagnostics and spares.
fn ignore_reason_of(words: &[String]) -> Option<String> {
    words
        .iter()
        .find_map(|w| {
            Some(match w.as_str() {
                "diag" | "diagnostic" | "diagnostics" => {
                    "Looks like a diagnostic tag, not a process signal."
                }
                "spare" => "Looks like a spare tag with nothing connected.",
                "counter" => "Looks like a counter, not a process signal.",
                "heartbeat" => "Looks like a heartbeat tag, not a process signal.",
                "watchdog" => "Looks like a watchdog tag, not a process signal.",
                _ => return None,
            })
        })
        .map(str::to_owned)
}

/// Each token alone and each pair of neighbours joined by a space (`Unit 2`).
fn windows(tokens: &[String]) -> Vec<String> {
    let mut out: Vec<String> = tokens.to_vec();
    out.extend(tokens.windows(2).map(|w| format!("{} {}", w[0], w[1])));
    out
}

impl RawMappingRow {
    /// Remembers the current text of the `columns` as guesses, so a later reader can tell a guess
    /// from something a person typed: a cell is still a guess while it holds what was recorded.
    pub fn record_guesses(&mut self, columns: &[&str]) {
        let mut pairs: Vec<String> = Vec::new();
        for name in columns {
            let value = self.cell(name).to_owned();
            if !value.is_empty() && !value.contains([';', '=']) {
                pairs.push(format!("{name}={value}"));
            }
        }
        self.guessed = pairs.join(";");
    }

    /// Remembers the current text of one `column` as a guess, keeping the other recorded guesses.
    pub fn record_guess(&mut self, column: &str) {
        let value = self.cell(column).to_owned();
        if value.is_empty() || value.contains([';', '=']) {
            return;
        }
        let mut pairs: Vec<String> = self
            .guessed
            .split(';')
            .filter(|pair| {
                !pair.is_empty() && pair.split_once('=').is_none_or(|(name, _)| name != column)
            })
            .map(str::to_owned)
            .collect();
        pairs.push(format!("{column}={value}"));
        self.guessed = pairs.join(";");
    }

    /// Whether the cell of `column` is still a guess: the export wrote it and nobody changed it.
    pub fn is_guess(&self, column: &str) -> bool {
        let value = self.cell(column);
        !value.is_empty()
            && self.guessed.split(';').any(|pair| {
                pair.split_once('=')
                    .is_some_and(|(name, guessed)| name == column && guessed == value)
            })
    }
}

/// A site rule the engineers' corrections suggest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleProposal {
    /// The rule to add.
    pub rule: SiteRule,
    /// How many corrected rows follow it.
    pub rows: usize,
}

/// How many corrected rows make a pattern.
pub const PATTERN_MIN_ROWS: usize = 5;

/// Proposes site rules from the corrections in `rows`: confirmed rows whose `area`, `unit`,
/// `equipment_class` or `signal_property` an engineer typed or changed (the cell is not the guess
/// the export recorded). When at least [`PATTERN_MIN_ROWS`] rows share a word of their tag and the
/// same corrected value, nearly every pre-filled row with that word is one of them (at least four
/// in five), and no corrected row with that word says otherwise, the word becomes a
/// proposal, unless a rule already has it. Rows the export never pre-filled are not looked at.
pub fn propose_rules(
    rows: &[RawMappingRow],
    existing: &[SiteRule],
    schema: &MappingSchema,
) -> Vec<RuleProposal> {
    type Key = (String, String);
    // (column, value) -> word -> rows; and (column, word) -> distinct values.
    let mut counts: BTreeMap<Key, BTreeMap<String, usize>> = BTreeMap::new();
    let mut values_of_word: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    // word -> pre-filled, confirmed rows that contain it, corrected or not.
    let mut rows_with_word: BTreeMap<String, usize> = BTreeMap::new();
    for row in rows {
        if MappingStatus::parse(&row.status) != Some(MappingStatus::Confirmed)
            || row.guessed.is_empty()
        {
            continue;
        }
        let tag = row.source_name();
        let mut tokens: Vec<String> = split_tag(tag)
            .into_iter()
            .map(|t| t.to_lowercase())
            .filter(|t| t.len() >= 2 && !t.chars().all(|c| c.is_ascii_digit()))
            .collect();
        tokens.sort();
        tokens.dedup();
        for token in &tokens {
            *rows_with_word.entry(token.clone()).or_insert(0) += 1;
        }
        for key in ["area", "unit", "equipment_class", "signal_property"] {
            let Some(column) = schema.naming().get(key) else {
                continue;
            };
            let value = row.cell(column);
            if value.is_empty() || row.is_guess(column) {
                continue;
            }
            for token in &tokens {
                *counts
                    .entry((key.to_owned(), value.to_owned()))
                    .or_default()
                    .entry(token.clone())
                    .or_insert(0) += 1;
                let values = values_of_word
                    .entry((key.to_owned(), token.clone()))
                    .or_default();
                if !values.iter().any(|v| v == value) {
                    values.push(value.to_owned());
                }
            }
        }
    }
    let mut proposals = Vec::new();
    for ((column, value), words) in &counts {
        // The word most rows share; the longer word on a tie.
        let best = words
            .iter()
            .filter(|(word, n)| {
                **n >= PATTERN_MIN_ROWS
                    && **n * 5 >= rows_with_word.get(*word).copied().unwrap_or(usize::MAX) * 4
                    && values_of_word
                        .get(&(column.clone(), (*word).clone()))
                        .is_some_and(|v| v.len() == 1)
            })
            .max_by_key(|(word, n)| (**n, word.len()));
        let Some((word, rows)) = best else { continue };
        let means = match column.as_str() {
            "area" => RuleMeans::Area(value.clone()),
            "unit" => RuleMeans::ProcessUnit(value.clone()),
            col::EQUIPMENT_CLASS => RuleMeans::EquipmentClass(value.clone()),
            _ => RuleMeans::Measures(value.clone()),
        };
        let rule = SiteRule {
            contains: word.clone(),
            means,
        };
        let known = existing
            .iter()
            .any(|r| r.contains.eq_ignore_ascii_case(word) && r.means.kind() == rule.means.kind());
        if !known {
            proposals.push(RuleProposal { rule, rows: *rows });
        }
    }
    proposals
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ontology() -> Ontology {
        crate::mapping_ontology::fixture::ontology()
    }

    fn guess_with(
        rules: &[SiteRule],
        known: &Known,
        names: &[&str],
        uom: Option<&str>,
    ) -> TagGuess {
        let ontology = ontology();
        let address = names.join(".");
        Prefill::new(&ontology, rules, known, &crate::test_schema::schema()).guess(
            names,
            &address,
            uom,
            TagGuess::default(),
        )
    }

    fn guess(names: &[&str]) -> TagGuess {
        guess_with(&[], &Known::default(), names, None)
    }

    #[test]
    fn a_tag_is_split_on_the_four_separators() {
        assert_eq!(
            split_tag("TK-201/LT_01.PV"),
            ["TK", "201", "LT", "01", "PV"]
        );
        assert!(split_tag("--//").is_empty());
    }

    #[test]
    fn isa_letter_codes_give_what_is_measured() {
        for (tag, measure) in [
            ("LT-201", "level"),
            ("TT-201", "temperature"),
            ("FT-110", "flow"),
            ("PT-300", "pressure"),
            ("FIC201", "flow"),
            ("PSH-12", "pressure"),
        ] {
            let g = guess(&["Plant", tag]);
            assert_eq!(g.measures, measure, "{tag}");
            assert!(!g.instrument.is_empty(), "{tag}");
        }
        assert_eq!(guess(&["LT-201"]).instrument, "LT-201");
        assert_eq!(guess(&["LT201"]).instrument, "LT201");
        assert_eq!(guess(&["LT-201"]).signal, "level");
    }

    #[test]
    fn ordinary_words_are_not_instrument_tags() {
        for word in ["Level", "TEMP", "FLOW", "TANK", "PUMP", "Batch"] {
            assert_eq!(guess(&[word]).instrument, "", "{word}");
        }
    }

    #[test]
    fn equipment_codes_give_name_and_class() {
        let g = guess(&["TK-201", "Level"]);
        assert_eq!(
            (g.equipment.as_str(), g.equipment_class.as_str()),
            ("TK-201", "tank")
        );
        let g = guess(&["P205_Speed"]);
        assert_eq!(
            (g.equipment.as_str(), g.equipment_class.as_str()),
            ("P-205", "pump")
        );
        let g = guess(&["R_103_Temp"]);
        assert_eq!(
            (g.equipment.as_str(), g.equipment_class.as_str()),
            ("R-103", "reactor")
        );
        assert_eq!(guess(&["Level"]).equipment, "");
    }

    #[test]
    fn unit_and_area_names_and_ontology_words() {
        let g = guess(&["Zone B", "U200", "TK201", "Level"]);
        assert_eq!((g.area.as_str(), g.unit.as_str()), ("Zone B", "U200"));
        assert_eq!(g.measures, "level");
        assert_eq!(guess(&["X", "Temp"]).measures, "temperature");
        assert_eq!(guess(&["X", "FlowRate"]).measures, "flow");
    }

    #[test]
    fn the_servers_unit_gives_what_is_measured() {
        let g = guess_with(&[], &Known::default(), &["Thing"], Some("bar"));
        assert_eq!(g.measures, "pressure");
    }

    #[test]
    fn batch_words_give_a_batch_role() {
        for (name, role) in [
            ("BatchId", "batch_id".to_owned()),
            ("Batch_No", "batch_id".to_owned()),
            ("CurrentPhase", "phase".to_owned()),
            ("Recipe-Name", "recipe".to_owned()),
        ] {
            assert_eq!(guess(&["U200", name]).batch_role, Some(role), "{name}");
        }
        assert_eq!(guess(&["TK-201", "Level"]).batch_role, None);
    }

    #[test]
    fn nothing_is_invented_when_unsure() {
        assert_eq!(
            guess(&["Foo", "Bar"]),
            TagGuess {
                signal: "bar".to_owned(),
                ..TagGuess::default()
            }
        );
    }

    #[test]
    fn confirmed_rows_place_new_tags_next_to_known_equipment() {
        let rows = [RawMappingRow {
            equipment: "tk-201".into(),
            status: "confirmed".into(),
            ..RawMappingRow::default()
        }
        .with_cells([("unit", "u200".into()), ("area", "salts".into())])];
        let known = Known::from_rows(&rows, &crate::test_schema::schema());
        let g = guess_with(&[], &known, &["TK-201", "Temp"], None);
        assert_eq!((g.area.as_str(), g.unit.as_str()), ("salts", "u200"));
        // A suggested row teaches nothing.
        let mut suggested = rows.clone();
        suggested[0].status = "suggested".into();
        assert_eq!(
            Known::from_rows(&suggested, &crate::test_schema::schema()),
            Known::default()
        );
    }

    #[test]
    fn site_rules_beat_the_built_in_guesses() {
        let rules = [
            SiteRule {
                contains: "tk".into(),
                means: RuleMeans::EquipmentClass("vessel".into()),
            },
            SiteRule {
                contains: "SALZ".into(),
                means: RuleMeans::Area("salts".into()),
            },
        ];
        let g = guess_with(
            &rules,
            &Known::default(),
            &["Salz", "TK-201", "Level"],
            None,
        );
        assert_eq!(g.equipment_class, "vessel");
        assert_eq!(g.area, "salts");
    }

    #[test]
    fn a_guess_is_a_guess_only_while_unchanged() {
        let mut row = RawMappingRow {
            ..RawMappingRow::default()
        }
        .with_cells([("area", "salts".into()), ("unit", "u200".into())]);
        row.record_guesses(&["area", "unit", col::EQUIPMENT]);
        assert!(row.is_guess("area") && row.is_guess("unit"));
        assert!(!row.is_guess(col::EQUIPMENT), "blank is nothing to show");
        row.set_cell("unit", "u300".into());
        assert!(row.is_guess("area") && !row.is_guess("unit"));
    }

    fn corrected(address: &str, class: &str) -> RawMappingRow {
        let mut row = RawMappingRow {
            address: format!("nsu=x;s={address}"),
            tag_name: address.into(),
            equipment_class: "tank".into(),
            status: "confirmed".into(),
            ..RawMappingRow::default()
        };
        row.record_guesses(&[col::EQUIPMENT_CLASS]);
        row.equipment_class = class.into();
        row
    }

    #[test]
    fn five_corrections_that_follow_a_word_propose_a_site_rule() {
        let mut rows: Vec<RawMappingRow> = (1..=5)
            .map(|n| corrected(&format!("Salz.V{n}.Level"), "vessel"))
            .collect();
        // Other tanks keep their guess, so a word they share ("level") is not the pattern.
        rows.extend((1..=5).map(|n| corrected(&format!("Other.T{n}.Level"), "tank")));
        let proposals = propose_rules(&rows, &[], &crate::test_schema::schema());
        assert_eq!(proposals.len(), 1, "{proposals:?}");
        assert_eq!(proposals[0].rows, 5);
        assert_eq!(proposals[0].rule.contains, "salz");
        assert_eq!(
            proposals[0].rule.means,
            RuleMeans::EquipmentClass("vessel".into())
        );
        // Four are not a pattern.
        assert!(propose_rules(&rows[..4], &[], &crate::test_schema::schema()).is_empty());
        // A rule that is already there is not proposed again.
        assert!(
            propose_rules(
                &rows,
                &[proposals[0].rule.clone()],
                &crate::test_schema::schema()
            )
            .is_empty()
        );
    }

    #[test]
    fn a_word_with_mixed_corrections_or_unconfirmed_rows_proposes_nothing() {
        let mut rows: Vec<RawMappingRow> = (1..=5)
            .map(|n| corrected(&format!("Salz.V{n}.Level"), "vessel"))
            .collect();
        rows[0].equipment_class = "reactor".into();
        assert!(propose_rules(&rows, &[], &crate::test_schema::schema()).is_empty());
        let mut unconfirmed: Vec<RawMappingRow> = (1..=5)
            .map(|n| corrected(&format!("Salz.V{n}.Level"), "vessel"))
            .collect();
        for r in &mut unconfirmed {
            r.status = "suggested".into();
        }
        assert!(propose_rules(&unconfirmed, &[], &crate::test_schema::schema()).is_empty());
        // A row the export never pre-filled has nothing to be corrected against.
        let mut plain: Vec<RawMappingRow> = (1..=5)
            .map(|n| corrected(&format!("Salz.V{n}.Level"), "vessel"))
            .collect();
        for r in &mut plain {
            r.guessed.clear();
        }
        assert!(propose_rules(&plain, &[], &crate::test_schema::schema()).is_empty());
    }
}
