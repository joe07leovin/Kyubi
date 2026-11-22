#[cfg(test)]
mod bench;
mod draft;
mod guard;
mod slice;
#[cfg(test)]
mod tests;

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use kyubi_context::shape::{ProjectionRule, Scope};
use kyubi_context_contract::context_rows::Snapshot;
use kyubi_credentials::CredentialProvider;
use kyubi_rules_lang::pack::Pack;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroUsize,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
struct SiteFile {
    ask: Option<toml::Table>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ask {
    provider: String,
    /// The provider asked once more when the first still has no checked answer.
    #[serde(default)]
    fallback: Option<String>,
    /// A folder of the site's approved rules (JSON or YAML), the examples Ask sends.
    #[serde(default)]
    examples: Option<PathBuf>,
    limits: slice::Limits,
    rules_pack: PathBuf,
    context_scope: Option<ContextScope>,
    #[serde(default)]
    settings_file: Option<PathBuf>,
    #[serde(default)]
    actions: BTreeSet<slice::Action>,
    providers: BTreeMap<String, Reviewed>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ContextScope {
    field: String,
    value: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reviewed {
    file: PathBuf,
    sha256: String,
    network: Network,
}
#[derive(Deserialize)]
#[serde(untagged)]
enum Profile {
    Http(kyubi_ask::http::Profile),
    Process(Process),
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Process {
    /// Which slice the program gets.
    #[serde(default)]
    slice: kyubi_ask::http::SliceScope,
    executable: PathBuf,
    executable_sha256: String,
    executable_bytes: NonZeroUsize,
    capacity: NonZeroUsize,
    network: Network,
}
#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Network {
    None,
    Loopback,
    ExternalHttps,
}

/// Everything a draft needs, read from the site's Ask settings and the site's model.
pub(crate) struct Prepared {
    providers: Vec<(Box<dyn kyubi_ask::Drafter>, kyubi_ask::http::SliceScope)>,
    context: slice::Slice,
    limits: slice::Limits,
    pack: Pack,
    examples: Vec<serde_json::Value>,
}

impl Prepared {
    /// How deep a rule document may nest.
    pub(crate) fn depth(&self) -> usize {
        self.limits.document_depth
    }
    /// The site's rules pack.
    pub(crate) fn pack(&self) -> &Pack {
        &self.pack
    }
}

/// `kyubi rules draft`: draft, check and print a rule for `sentence`.
pub fn run(config: &Path, sentence: &str, credentials: &dyn CredentialProvider) -> Result<()> {
    let prepared = prepare(config, sentence, credentials)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let asked = runtime.block_on(ask(&prepared, sentence, &|_: &str| {}))?;
    print!(
        "{}",
        output(asked.value, &prepared.pack, prepared.limits.document_depth)
    );
    Ok(())
}

/// Ask the prepared providers for a checked rule.
pub(crate) async fn ask(
    prepared: &Prepared,
    sentence: &str,
    partial: kyubi_ask::Partial<'_>,
) -> Result<kyubi_ask::Asked<draft::Checked>> {
    let asking: Vec<&dyn kyubi_ask::Drafter> = prepared
        .providers
        .iter()
        .map(|(provider, _)| provider.as_ref())
        .collect();
    draft::draft(
        &asking,
        &prepared.context,
        sentence,
        &prepared.limits,
        &prepared.pack,
        &prepared.examples,
        partial,
    )
    .await
}

/// Read the site's Ask settings, its model and its approved examples for `sentence`.
pub(crate) fn prepare(
    config: &Path,
    sentence: &str,
    credentials: &dyn CredentialProvider,
) -> Result<Prepared> {
    let base = config.parent().unwrap_or(Path::new("."));
    let limit = kyubi_collector::settings::bootstrap()
        .runtime
        .runtime_input_max_bytes;
    let bytes = match kyubi_fs::read_bounded(&base.join("site.toml"), limit) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            bail!("Ask is not set up here");
        }
        Err(error) => return Err(error.into()),
    };
    let site: SiteFile = toml::from_str(std::str::from_utf8(&bytes)?)
        .map_err(|_| anyhow!("Invalid Ask site settings"))?;
    let table = site
        .ask
        .filter(|table| {
            table
                .get("provider")
                .and_then(toml::Value::as_str)
                .is_some_and(|id| !id.is_empty())
        })
        .context("Ask is not set up here")?;
    let ask: Ask = toml::Value::Table(table)
        .try_into()
        .map_err(|_| anyhow!("Invalid Ask site settings"))?;
    let limits = ask.limits;
    ensure!(
        sentence.len() <= limits.sentence_bytes,
        "Enter a sentence within the configured byte limit"
    );

    let store = kyubi_collector::state::store(config);
    let bundle = kyubi_collector::mapping_bundle::current(&store)?;
    let channels = kyubi_collector::workspace::load(config)?;
    let schema = channels.context.mapping_schema()?;
    let mut stored = kyubi_base::mapping_view::load_captured(&bundle.mapping, &schema, limit)?;
    ensure!(
        bundle == kyubi_collector::mapping_bundle::current(&store)?,
        "Site context changed while drafting. Try again."
    );

    if let Some(scope) = &ask.context_scope {
        ensure!(
            !scope.value.is_empty()
                && channels
                    .context
                    .columns()
                    .any(|column| column.name == scope.field),
            "Ask site context scope must use a declared mapping field and a site value"
        );
        stored
            .rows
            .retain(|row| !row.is_guess(&scope.field) && row.cell(&scope.field) == scope.value);
    }
    let configured = kyubi_base::mapping_import::configured_channels(&channels, false)?;
    let snapshot = kyubi_context::context_mapping::snapshot(
        &channels.context,
        &configured,
        &stored.rows,
        "ask".into(),
        0,
    )
    .map_err(anyhow::Error::msg)?;
    let things = project(&snapshot, &channels.context.pack.projection);
    let mut aliases = BTreeMap::new();
    if let Some(dictionary) = &channels.ontology {
        for term in dictionary.ontology.classes() {
            for synonym in &term.synonyms {
                aliases.insert(synonym.to_lowercase(), term.name.to_lowercase());
            }
        }
    }
    let pack = load_pack(base, &ask.rules_pack, limit)?;
    let settings = setting_names(base, ask.settings_file.as_deref(), limit, &limits, &pack)?;
    let mut providers = vec![drafter(
        &ask.providers,
        &ask.provider,
        base,
        limit,
        credentials,
        &limits,
    )?];
    if let Some(fallback) = ask.fallback.as_deref().filter(|name| *name != ask.provider) {
        providers.push(drafter(
            &ask.providers,
            fallback,
            base,
            limit,
            credentials,
            &limits,
        )?);
    }
    // The first provider's file says which slice it gets: the whole site (cached per site) or
    // only what the sentence needs (a small local model).
    let context = match providers[0].1 {
        kyubi_ask::http::SliceScope::Site => slice::site(
            sentence,
            &things,
            &aliases,
            settings,
            ask.actions.clone(),
            &limits,
        )?,
        kyubi_ask::http::SliceScope::Sentence => slice::select(
            sentence,
            &things,
            &aliases,
            settings,
            ask.actions.clone(),
            &limits,
        )?,
    };
    let examples = match &ask.examples {
        Some(folder) => examples(base, folder, limit, &limits, &pack, sentence)?,
        None => Vec::new(),
    };
    Ok(Prepared {
        providers,
        context,
        limits,
        pack,
        examples,
    })
}

/// The provider `name` of the site's Ask settings: its reviewed file, checked against its
/// digest and network declaration, as a drafter, with the slice scope its file asks for.
fn drafter(
    reviewed: &BTreeMap<String, Reviewed>,
    name: &str,
    base: &Path,
    limit: NonZeroUsize,
    credentials: &dyn CredentialProvider,
    limits: &slice::Limits,
) -> Result<(Box<dyn kyubi_ask::Drafter>, kyubi_ask::http::SliceScope)> {
    let reviewed = reviewed
        .get(name)
        .context("The selected Ask provider has no reviewed package")?;
    let bytes = kyubi_fs::read_bounded(&base.join(&reviewed.file), limit)?;
    let actual = kyubi_core::Hash32::from_bytes(Sha256::digest(&bytes).into()).to_string();
    ensure!(
        actual == reviewed.sha256,
        "The Ask provider package differs from its reviewed digest"
    );
    let profile: Profile = toml::from_str(std::str::from_utf8(&bytes)?)
        .map_err(|_| anyhow!("Invalid Ask provider package"))?;
    Ok(match profile {
        Profile::Http(profile) => {
            let expected = match profile {
                kyubi_ask::http::Profile::Messages { .. } => Network::ExternalHttps,
                kyubi_ask::http::Profile::Chat { .. } => Network::Loopback,
            };
            ensure!(
                expected == reviewed.network,
                "The Ask provider network declaration does not match its package"
            );
            let scope = profile.slice();
            let drafter = kyubi_ask::http::HttpDrafter::new(
                name,
                profile,
                credentials,
                limits.request_bytes,
                limits.response_bytes,
            )?;
            (Box::new(drafter), scope)
        }
        Profile::Process(package) => {
            ensure!(
                package.network == reviewed.network,
                "The Ask provider network declaration does not match its package"
            );
            let executable = std::path::absolute(base.join(package.executable))?;
            let bytes = kyubi_fs::read_bounded(&executable, package.executable_bytes)?;
            ensure!(
                kyubi_core::Hash32::from_bytes(Sha256::digest(&bytes).into()).to_string()
                    == package.executable_sha256,
                "The Ask provider executable differs from its reviewed digest"
            );
            let drafter = kyubi_ask::package::PackageDrafter {
                name: name.to_owned(),
                spec: kyubi_process::ProcessSpec {
                    executable,
                    arguments: Vec::new(),
                    environment: BTreeMap::new(),
                },
                admission: kyubi_process::Admission::new(package.capacity)?,
                request_bytes: limits.request_bytes,
                response_bytes: limits.response_bytes,
            };
            (Box::new(drafter), package.slice)
        }
    })
}

/// The site's approved rules in `folder` most like `sentence`, at most `limits.examples`, as the
/// provider sees them. A file that is not a valid rule is skipped and said once.
fn examples(
    base: &Path,
    folder: &Path,
    limit: NonZeroUsize,
    limits: &slice::Limits,
    pack: &Pack,
    sentence: &str,
) -> Result<Vec<serde_json::Value>> {
    use kyubi_rules_lang::document::{Document, Kind, Limits as DocumentLimits};
    let folder = base.join(folder);
    let mut found = Vec::new();
    let mut entries: Vec<PathBuf> = match std::fs::read_dir(&folder) {
        Ok(entries) => entries.filter_map(|e| e.ok().map(|e| e.path())).collect(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    entries.sort();
    for path in entries.into_iter().take(limits.items) {
        let is_rule = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| matches!(e, "json" | "yaml" | "yml"));
        if !is_rule {
            continue;
        }
        let Ok(bytes) = kyubi_fs::read_bounded(&path, limit) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        let document_limits = DocumentLimits {
            bytes: limits.response_bytes,
            depth: limits.document_depth,
        };
        match Document::parse(Kind::Rule, &text, document_limits, pack) {
            Ok(rule) => {
                let value = rule.value().clone();
                let words = format!(
                    "{} {}",
                    value["about"].as_str().unwrap_or_default(),
                    value["id"].as_str().unwrap_or_default()
                );
                found.push(kyubi_ask::examples::Example {
                    words,
                    draft: value,
                });
            }
            Err(_) => eprintln!(
                "Ask: {} is not a valid rule; not used as an example",
                path.display()
            ),
        }
    }
    Ok(kyubi_ask::examples::pick(sentence, &found, limits.examples))
}

fn output(checked: draft::Checked, pack: &Pack, depth: usize) -> String {
    use std::fmt::Write as _;

    let mut text = summary(checked.rule.value(), pack, depth);
    text.push('\n');
    if checked.assumptions.is_empty() {
        text.push_str("Assumptions: none reported\n");
    }
    for assumption in checked.assumptions {
        let _ = writeln!(text, "Assumption: {assumption}");
    }
    text.push_str("Check passed. This is a draft for review.\n");
    // Replay evidence can be rendered here once a read-only evaluator is available.
    text.push_str("Replay is pending evaluator support.\n");
    text
}

fn load_pack(base: &Path, file: &Path, limit: NonZeroUsize) -> Result<Pack> {
    let bytes = kyubi_fs::read_bounded(&base.join(file), limit)?;
    Ok(Pack::parse(&bytes, limit.get())?)
}

fn setting_names(
    base: &Path,
    file: Option<&Path>,
    limit: NonZeroUsize,
    limits: &slice::Limits,
    pack: &Pack,
) -> Result<BTreeSet<String>> {
    let Some(file) = file else {
        return Ok(BTreeSet::new());
    };
    use kyubi_rules_lang::document::{Document, Kind, Limits};
    let bytes = kyubi_fs::read_bounded(&base.join(file), limit)?;
    let document = Document::parse(
        Kind::Settings,
        std::str::from_utf8(&bytes)?,
        Limits {
            bytes: limit.get(),
            depth: limits.document_depth,
        },
        pack,
    )
    .map_err(|_| anyhow!("Invalid rule site settings"))?;
    Ok(document
        .value()
        .as_object()
        .into_iter()
        .flat_map(|settings| settings.keys().filter(|name| name.as_str() != "schema"))
        .cloned()
        .collect())
}

fn project(snapshot: &Snapshot, rules: &BTreeMap<String, ProjectionRule>) -> Vec<slice::Thing> {
    let mut things = Vec::new();
    let mut indices = BTreeMap::new();
    for row in &snapshot.things {
        let Some(rule) = rules.get(&row.entity) else {
            continue;
        };
        if !matches!(rule.scope, Scope::Owner | Scope::Hierarchy) {
            continue;
        }
        let get = |source: &str| projected(row, rule, source);
        let name = get("$segment").or_else(|| get("$label"));
        let kind = get("$kind").or_else(|| get("$level"));
        let (Some(name), Some(kind)) = (name, kind) else {
            continue;
        };
        indices.insert((row.entity.as_str(), row.id.as_str()), things.len());
        things.push(slice::Thing {
            names: vec![name.into()],
            kind: kind.into(),
            readings: Vec::new(),
            relations: Vec::new(),
        });
    }
    for row in &snapshot.things {
        let (Some(rule), Some(definition)) =
            (rules.get(&row.entity), snapshot.schema.get(&row.entity))
        else {
            continue;
        };
        let target = |field: &str| {
            let entity = definition.references.get(field)?;
            let id = row.fields.get(field)?.as_deref()?;
            indices.get(&(entity.as_str(), id)).copied()
        };
        if matches!(rule.scope, Scope::Member) {
            let (Some(measure), Some(unit), Some(sort)) = (
                projected(row, rule, "$measure"),
                projected(row, rule, "$unit"),
                projected(row, rule, "$sort"),
            ) else {
                continue;
            };
            for field in definition.references.keys() {
                if let Some(index) = target(field) {
                    let thing = &mut things[index];
                    thing.readings.push(slice::Reading {
                        kind: thing.kind.clone(),
                        path: vec![],
                        measure: measure.into(),
                        sort: sort.into(),
                        unit: unit.into(),
                    });
                }
            }
        } else if let [from, to] = definition.endpoints.as_slice()
            && let (Some(from), Some(to)) = (target(from), target(to))
        {
            let name = things[to].names.first().cloned().unwrap_or_default();
            things[from]
                .relations
                .push((vec![row.entity.clone(), name], to));
        }
    }
    things
}

fn projected<'a>(
    row: &'a kyubi_context_contract::context_rows::Thing,
    rule: &ProjectionRule,
    source: &str,
) -> Option<&'a str> {
    rule.fields.iter().find_map(|(field, input)| {
        (input == source)
            .then(|| row.fields.get(field)?.as_deref())
            .flatten()
    })
}

/// The cards of a checked rule: For each / When / Only if / Do, in the words of the summary.
pub(crate) fn cards(
    rule: &serde_json::Value,
    pack: &Pack,
    depth: usize,
) -> kyubi_base::role::RuleCards {
    let scope = &rule["scope"];
    let (every, selected) = match scope.get("for_each") {
        Some(each) => ("every", each),
        None => ("across all", &scope["across"]),
    };
    let result = &rule["result"];
    let mut then: Vec<String> = Vec::new();
    match result["kind"].as_str() {
        Some("value") => then.push("Calculate a value".into()),
        Some("event") => then.push("Report an event".into()),
        _ => then.push(format!(
            "Raise the flag \"{}\"",
            result["name"].as_str().unwrap_or("flag")
        )),
    }
    for action in rule["actions"].as_array().into_iter().flatten() {
        if let Some((operation, args)) = action["do"].as_object().and_then(|map| map.iter().next())
        {
            then.push(format!(
                "propose {} for {}",
                operation.replace('_', " "),
                args["target"].as_str().unwrap_or_default()
            ));
        }
    }
    kyubi_base::role::RuleCards {
        for_each: selected["kind"]
            .as_str()
            .map(|kind| format!("{every} {kind}")),
        // Every number with its unit: the units the rule reads in, as the pack shows them.
        when: result["condition"].as_str().map(|condition| {
            let units: Vec<String> = rule["inputs"]
                .as_object()
                .into_iter()
                .flat_map(|inputs| inputs.values())
                .filter_map(|input| {
                    let (measure, code) = (input["measure"].as_str()?, input["unit"].as_str()?);
                    let unit = pack
                        .resolve(code)
                        .ok()
                        .and_then(|(_, unit)| unit.display.clone())
                        .unwrap_or_else(|| code.to_owned());
                    Some(format!("{measure} in {unit}"))
                })
                .collect();
            let text = describe(condition, rule, depth);
            if units.is_empty() {
                text
            } else {
                format!("{text} ({})", units.join(", "))
            }
        }),
        only_if: selected["where"]
            .as_str()
            .map(|filter| describe(filter, rule, depth)),
        then: Some(then.join("; ")),
    }
}

/// The cards known so far from an answer still streaming in: the kind, the condition with its
/// inputs named by what they measure, and the flag, as soon as each is complete.
pub(crate) fn partial_cards(text: &str) -> kyubi_base::role::RuleCards {
    fn string_after<'a>(text: &'a str, key: &str) -> Option<&'a str> {
        let at = text.find(&format!("\"{key}\""))?;
        let rest = text[at + key.len() + 2..].trim_start().strip_prefix(':')?;
        let rest = rest.trim_start().strip_prefix('"')?;
        let end = rest.find('"')?;
        Some(&rest[..end])
    }
    let scope = text.find("\"scope\"").map(|at| &text[at..]);
    let kind = scope.and_then(|s| string_after(s, "kind"));
    let result = text.find("\"result\"").map(|at| &text[at..]);
    let inputs = text.find("\"inputs\"").map(|at| &text[at..]);
    // Each word of the condition that names an input reads as what that input measures.
    let measure_of = |word: &str| {
        let inputs = inputs?;
        let at = inputs.find(&format!("\"{word}\":"))?;
        string_after(&inputs[at..], "measure")
    };
    let unit = inputs.and_then(|i| string_after(i, "unit"));
    let condition = result.and_then(|r| string_after(r, "condition")).map(|c| {
        let text = c
            .split(' ')
            .map(|word| measure_of(word).unwrap_or(word))
            .collect::<Vec<_>>()
            .join(" ");
        // A number never shows without its unit, once the unit has arrived.
        match unit {
            Some(unit) => format!("{text} ({unit})"),
            None => text,
        }
    });
    let flag = result.and_then(|r| string_after(r, "name"));
    kyubi_base::role::RuleCards {
        for_each: kind.map(|kind| format!("every {kind}")),
        when: condition,
        only_if: None,
        then: flag.map(|name| format!("Raise the flag \"{name}\"")),
    }
}

pub(crate) fn summary(rule: &serde_json::Value, pack: &Pack, depth: usize) -> String {
    let scope = &rule["scope"];
    let (quantifier, selected) = if let Some(each) = scope.get("for_each") {
        ("For each", each)
    } else {
        ("Across all", &scope["across"])
    };
    let result = &rule["result"];
    let kind = selected["kind"].as_str().unwrap_or_default();
    let outcome = match result["kind"].as_str() {
        Some("value") => "calculate a value",
        Some("event") => "report an event",
        _ => "raise a flag",
    };
    let mut text = format!("{quantifier} {kind}, {outcome}");
    if let Some(condition) = result["condition"].as_str() {
        text.push_str(&format!(" when {}", describe(condition, rule, depth)));
    }
    if let Some(filter) = selected["where"].as_str() {
        text.push_str(&format!(
            ", limited to equipment where {}",
            describe(filter, rule, depth)
        ));
    }
    if let Some(value) = result["value"].as_str() {
        text.push_str(&format!(". Calculate {}", describe(value, rule, depth)));
    }
    text.push('.');
    for input in rule["inputs"]
        .as_object()
        .into_iter()
        .flat_map(|inputs| inputs.values())
    {
        if let (Some(measure), Some(code)) = (input["measure"].as_str(), input["unit"].as_str()) {
            let unit = pack
                .resolve(code)
                .ok()
                .and_then(|(_, unit)| unit.display.as_deref())
                .unwrap_or(code);
            text.push_str(&format!(" Read {measure} in {unit}."));
        }
    }
    for action in rule["actions"].as_array().into_iter().flatten() {
        if let Some((operation, args)) = action["do"].as_object().and_then(|map| map.iter().next())
        {
            let target = args["target"].as_str().unwrap_or_default();
            let phase = if action["on"] == "enter" {
                "starts"
            } else {
                "ends"
            };
            text.push_str(&format!(
                " Propose {} for {target} when the condition {phase}.",
                operation.replace('_', " ")
            ));
        }
    }
    text
}

pub(crate) fn describe(source: &str, rule: &serde_json::Value, depth: usize) -> String {
    use kyubi_rules_lang::expression::{Expression, parse};
    fn render(expression: &Expression, rule: &serde_json::Value) -> String {
        match expression {
            Expression::Atom(name) => rule["inputs"][name.as_str()]["measure"]
                .as_str()
                .unwrap_or_else(|| {
                    if name == "this.name" {
                        "the equipment name"
                    } else {
                        name
                    }
                })
                .into(),
            Expression::Unary(operator, term) => format!("{operator} {}", render(term, rule)),
            Expression::Binary(operator, left, right) => {
                let phrase = match operator.as_str() {
                    ">" => "is above",
                    "<" => "is below",
                    ">=" => "is at least",
                    "<=" => "is at most",
                    "==" => "equals",
                    "!=" => "differs from",
                    _ => operator,
                };
                format!("{} {phrase} {}", render(left, rule), render(right, rule))
            }
            // held(c, 5m): "c for 5 minutes".
            Expression::Call(name, args)
                if name == "held"
                    && let [(_, condition), (_, Expression::Atom(duration))] = args.as_slice() =>
            {
                format!("{} for {}", render(condition, rule), spoken(duration))
            }
            Expression::Call(name, args) => format!(
                "{} of ({})",
                name.replace('_', " "),
                args.iter()
                    .map(|(_, term)| render(term, rule))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }
    parse(source, source.len(), depth).map_or_else(|_| source.into(), |ast| render(&ast, rule))
}

/// A duration as said: "5m" is "5 minutes".
fn spoken(duration: &str) -> String {
    let split = duration.len().saturating_sub(1);
    let (number, unit) = duration.split_at(split);
    let word = match unit {
        "s" => "second",
        "m" => "minute",
        "h" => "hour",
        "d" => "day",
        _ => return duration.into(),
    };
    if number.is_empty() || !number.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return duration.into();
    }
    format!("{number} {word}{}", if number == "1" { "" } else { "s" })
}
