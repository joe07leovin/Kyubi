//! Offline measurement, never linked into the collector. Truth and surface styles
//! are independent inputs; only the predictor sees the selected context packs.
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    num::NonZeroUsize,
    path::{Path, PathBuf},
};

mod generate;
mod predict;
mod source_files;
pub use generate::{generate, generate_role};
pub use source_files::files_baseline;

/// Checked-in inputs for the development fixture suites, independent of their working directory.
/// The executable requires an explicit `--root` and never calls this fixture helper.
pub fn default_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../context/bench")
}

pub(crate) fn read<T: DeserializeOwned>(path: &Path) -> Result<T> {
    toml::from_str(&fs::read_to_string(path).with_context(|| path.display().to_string())?)
        .with_context(|| path.display().to_string())
}

pub(crate) fn files(dir: &Path, extension: &str) -> Result<Vec<PathBuf>> {
    let mut paths = fs::read_dir(dir)?
        .map(|entry| entry.map(|e| e.path()))
        .collect::<std::io::Result<Vec<_>>>()?;
    paths.retain(|p| p.is_file() && p.extension().is_some_and(|e| e == extension));
    paths.sort();
    Ok(paths)
}

/// Every immediate public-set directory is admitted, or fails visibly if incomplete.
pub fn public_sets(root: &Path) -> Result<Vec<PathBuf>> {
    let mut sets = fs::read_dir(root.join("public"))?
        .map(|entry| entry.map(|e| e.path()))
        .collect::<std::io::Result<Vec<_>>>()?;
    sets.retain(|p| p.is_dir());
    sets.sort();
    for set in &sets {
        for file in ["tags.csv", "answers.csv", "SOURCE.md", "LICENSE"] {
            ensure!(set.join(file).is_file(), "{} missing {file}", set.display());
        }
        ensure!(
            fs::read_to_string(set.join("SOURCE.md"))?.contains("DRAFT"),
            "public key must be DRAFT"
        );
    }
    Ok(sets)
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
/// A truth field and the real pre-fill output cell to evaluate.
pub struct Field {
    /// Independent answer-key field identifier.
    pub id: String,
    /// Pack-declared output column.
    pub column: String,
    /// Whether truth names a vocabulary concept or a shown source identity.
    #[serde(default)]
    pub comparison: Comparison,
    /// Template variable providing a labelled identity segment, when applicable.
    pub source: Option<String>,
}

/// Independent vocabulary coverage and shown identity are different questions.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Comparison {
    /// Compare the world's meaning through the selected vocabulary coverage.
    #[default]
    Concept,
    /// Compare the source's shown identity using mapping-owned normalization.
    Identity,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
/// Measurement configuration; no domain field list is compiled into the scorer.
pub struct Config {
    /// Explicit scored field projections.
    pub fields: Vec<Field>,
    /// Default profile directory, relative to this configuration.
    pub shipped: PathBuf,
    /// Context pack parser budget in bytes.
    pub pack_budget: NonZeroUsize,
    /// Role used by ordinary generation and external sets without metadata.
    pub default_role: String,
    /// Data-defined evaluation roles and their visibility policy.
    pub roles: BTreeMap<String, Role>,
    /// Explicit profiles included in the baseline.
    pub profiles: BTreeMap<String, Profile>,
}

/// A frozen input group, with gap visibility independent of its name.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Role {
    /// World/style input directory relative to the benchmark root.
    pub directory: PathBuf,
    /// Reproducible seed for this input group.
    pub seed: u64,
    /// Whether diagnostic tokens and concepts may be exposed.
    pub gaps: bool,
    /// Whether discovered public sets belong to this role.
    #[serde(default)]
    pub public: bool,
}

/// Explicit pack selection for one baseline profile.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// Profile directory; absent only for all-empty evaluation.
    pub packs: Option<PathBuf>,
    /// Whether all context inputs are empty.
    #[serde(default)]
    pub empty: bool,
}

/// Role policy carried separately from observations and truth.
#[derive(Clone, Debug)]
pub struct Assignment {
    /// Configured role identity.
    pub role: String,
    /// Whether diagnostic gaps may be collected.
    pub gaps: bool,
}

#[derive(Deserialize, Serialize)]
pub(crate) struct SetRole {
    pub role: String,
}

impl Config {
    fn assignment(&self, root: &Path, directory: &Path) -> Result<Assignment> {
        let directory = directory.canonicalize()?;
        let mut located = None;
        for (name, role) in &self.roles {
            let input = root.join(&role.directory);
            if input.try_exists()? {
                let input = input.canonicalize()?;
                if directory.starts_with(&input) {
                    let depth = input.components().count();
                    if located.as_ref().is_none_or(|(_, prior)| depth > *prior) {
                        located = Some((name, depth));
                    }
                }
            }
        }
        let metadata = directory.join("role.toml");
        let name = if metadata.try_exists()? {
            let declared = read::<SetRole>(&metadata)?.role;
            if let Some((location, depth)) = located
                && depth > root.canonicalize()?.components().count()
            {
                ensure!(
                    location == &declared,
                    "set role conflicts with its declared input directory"
                );
            }
            declared
        } else {
            located
                .map(|(name, _)| name)
                .unwrap_or(&self.default_role)
                .clone()
        };
        let definition = self.roles.get(&name).context("unknown set role")?;
        Ok(Assignment {
            role: name,
            gaps: definition.gaps,
        })
    }
    /// Load and validate score.toml.
    pub fn load(root: &Path) -> Result<Self> {
        let value: Self = read(&root.join("score.toml"))?;
        ensure!(
            value.roles.contains_key(&value.default_role) && !value.profiles.is_empty(),
            "missing default role or profiles"
        );
        ensure!(
            value.roles.values().filter(|r| r.public).count() == 1,
            "exactly one role must own public sets"
        );
        for name in value.roles.keys() {
            safe_id(name)?;
        }
        for profile in value.profiles.values() {
            ensure!(
                profile.empty != profile.packs.is_some(),
                "profile must select packs or empty"
            );
        }
        ensure!(!value.fields.is_empty(), "no scored fields configured");
        let mut ids = BTreeSet::new();
        for field in &value.fields {
            ensure!(
                !field.id.is_empty() && !field.column.is_empty() && ids.insert(&field.id),
                "invalid/duplicate score field"
            );
            ensure!(
                match field.comparison {
                    Comparison::Concept => field.source.is_none(),
                    Comparison::Identity => field.source.as_ref().is_some_and(|s| !s.is_empty()),
                },
                "identity fields require a source variable; concept fields cannot have one"
            );
        }
        Ok(value)
    }
}

/// Observations contain no answer concepts. Path uses a JSON array inside CSV.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Tag {
    /// Stable, unique source identifier within a set.
    pub id: String,
    /// Data-defined surface style, also used for score grouping.
    pub style: String,
    /// Original observation label.
    pub name: String,
    /// JSON-encoded browse path through the resource itself; empty if unknown.
    pub path: String,
    /// Source-supplied unit, empty when absent.
    pub unit: String,
    /// Original type hint, empty when absent.
    pub parent_type: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
/// One independently labelled cell; absent cells are not scored.
pub struct Answer {
    /// Observation identifier.
    pub tag_id: String,
    /// Configured truth field.
    pub field: String,
    /// World concept ID for vocabulary; exact shown segment for an identity field.
    pub concept: String,
    /// Review provenance, including DRAFT for public keys.
    pub review: String,
}

fn csv_read<T: DeserializeOwned>(path: &Path) -> Result<Vec<T>> {
    csv::Reader::from_path(path)?
        .deserialize()
        .collect::<std::result::Result<_, _>>()
        .map_err(Into::into)
}

pub(crate) fn csv_write<T: Serialize>(path: &Path, rows: &[T]) -> Result<()> {
    let mut writer = csv::Writer::from_path(path)?;
    for row in rows {
        writer.serialize(row)?;
    }
    writer.flush()?;
    Ok(())
}

#[derive(Debug)]
/// An offline set with separate observations and truth.
pub struct Set {
    /// Folder-derived identity, independent of machine path.
    pub id: String,
    /// Source hints passed to the real engine.
    pub tags: Vec<Tag>,
    /// Independent answer cells, passed only to the scorer.
    pub answers: Vec<Answer>,
}

impl Set {
    /// Read CSV files and reject ambiguous or malformed answer references.
    pub fn load(dir: &Path, fields: &[Field]) -> Result<Self> {
        ensure!(dir.join("SOURCE.md").is_file(), "set missing SOURCE.md");
        let tags: Vec<Tag> = csv_read(&dir.join("tags.csv"))?;
        let answers: Vec<Answer> = csv_read(&dir.join("answers.csv"))?;
        let mut ids = BTreeSet::new();
        for tag in &tags {
            ensure!(
                !tag.id.is_empty() && ids.insert(&tag.id),
                "empty or duplicate tag id"
            );
            let _: Vec<String> = serde_json::from_str(&tag.path)?;
        }
        let mut keys = BTreeSet::new();
        for a in &answers {
            ensure!(
                ids.contains(&a.tag_id) && !a.concept.is_empty() && !a.review.is_empty(),
                "invalid answer {}",
                a.tag_id
            );
            ensure!(
                fields.iter().any(|f| f.id == a.field),
                "unconfigured answer field {}",
                a.field
            );
            ensure!(keys.insert((&a.tag_id, &a.field)), "duplicate answer cell");
        }
        ensure!(
            !answers.is_empty(),
            "set has no independently labelled cells"
        );
        let id = dir
            .file_name()
            .context("set needs directory name")?
            .to_str()
            .context("non-UTF8 set name")?
            .to_owned();
        Ok(Self { id, tags, answers })
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
/// Exact-term outcomes over labelled cells.
pub struct Counts {
    /// Covered expected term matched exactly.
    pub right: u64,
    /// Covered expected term differed from a nonempty prediction.
    pub wrong: u64,
    /// No prediction, or no coverage term for the answer concept.
    pub unsure: u64,
    /// Subset of unsure: truth has no coverage term, so cannot be called wrong.
    pub uncovered: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
/// Ranked evidence for a missing concept or unsuccessful observation token.
pub struct Gap {
    /// Concept or observation-token evidence.
    pub kind: String,
    /// Concept ID or normalized token.
    pub value: String,
    /// Number of affected labelled cells.
    pub count: u64,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
/// Reproducible measurement including review provenance and coverage limits.
pub struct Report {
    /// Total observed tags, including those without labels.
    pub tags: usize,
    /// Configured field cells without a truth label; excluded from accuracy counts.
    pub unlabelled: usize,
    /// All labelled cells.
    pub total: Counts,
    /// Labelled cells grouped by configured field.
    pub fields: BTreeMap<String, Counts>,
    /// Labelled cells grouped by set.
    pub sets: BTreeMap<String, Counts>,
    /// Labelled cells grouped by data-defined surface style.
    pub styles: BTreeMap<String, Counts>,
    /// Labelled cells grouped by answer review state.
    pub review: BTreeMap<String, u64>,
    /// Count-only breakdown per configured role; no held-out evidence text.
    pub roles: BTreeMap<String, RoleCounts>,
    /// Uncovered concepts and tokens behind wrong or unsure outcomes.
    pub gaps: Vec<Gap>,
}

/// Count-only role aggregate, with no gap vocabulary.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct RoleCounts {
    /// Labelled cells in this role.
    pub total: Counts,
    /// Labelled cells by field within this role.
    pub fields: BTreeMap<String, Counts>,
    /// Labelled cells by set within this role.
    pub sets: BTreeMap<String, Counts>,
    /// Labelled cells by style within this role.
    pub styles: BTreeMap<String, Counts>,
}

/// (Tag identifier, truth field) to real predicted cell value.
pub type Predictions = BTreeMap<(String, String), String>;
/// World concept identifier to the selected pack set's exact term.
pub type Coverage = BTreeMap<String, String>;

/// Compare covered vocabulary terms, and shown identities normalized by the
/// injected mapping schema. Uncovered vocabulary is a gap, never wrong.
pub fn score_predictions(
    sets: &[Set],
    fields: &[Field],
    predictions: &[Predictions],
    coverage: &Coverage,
    schema: &kyubi_context::mapping_schema::MappingSchema,
    assignments: &[Assignment],
) -> Result<Report> {
    ensure!(
        sets.len() == predictions.len() && sets.len() == assignments.len(),
        "prediction/set count mismatch"
    );
    let mut report = Report {
        tags: 0,
        unlabelled: 0,
        total: Counts::default(),
        fields: BTreeMap::new(),
        sets: BTreeMap::new(),
        styles: BTreeMap::new(),
        review: BTreeMap::new(),
        roles: BTreeMap::new(),
        gaps: Vec::new(),
    };
    let mut gaps = BTreeMap::<(String, String), u64>::new();
    for ((set, predicted), assignment) in sets.iter().zip(predictions).zip(assignments) {
        let role = report.roles.entry(assignment.role.clone()).or_default();
        report.tags += set.tags.len();
        report.unlabelled += set
            .tags
            .len()
            .checked_mul(fields.len())
            .context("cell count overflow")?
            .checked_sub(set.answers.len())
            .context("too many answers")?;
        ensure!(
            !report.sets.contains_key(&set.id),
            "duplicate set id {}",
            set.id
        );
        report.sets.insert(set.id.clone(), Counts::default());
        let tags: BTreeMap<_, _> = set.tags.iter().map(|t| (&t.id, t)).collect();
        for answer in &set.answers {
            let field = fields
                .iter()
                .find(|f| f.id == answer.field)
                .context("unknown field")?;
            let tag = tags.get(&answer.tag_id).context("answer without tag")?;
            let value = predicted
                .get(&(answer.tag_id.clone(), answer.field.clone()))
                .map(String::as_str)
                .unwrap_or_default();
            let expected = match field.comparison {
                Comparison::Concept => coverage.get(&answer.concept).cloned(),
                Comparison::Identity => Some(schema.normalized(&field.column, &answer.concept)),
            };
            let value = match field.comparison {
                Comparison::Concept => value.to_owned(),
                Comparison::Identity => schema.normalized(&field.column, value),
            };
            let uncovered = expected.is_none();
            let right = !value.is_empty() && expected.as_ref().is_some_and(|v| v == &value);
            let wrong = !value.is_empty() && expected.is_some() && !right;
            for counts in [
                &mut report.total,
                report.fields.entry(answer.field.clone()).or_default(),
                report.sets.get_mut(&set.id).context("missing set counts")?,
                report.styles.entry(tag.style.clone()).or_default(),
                &mut role.total,
                role.fields.entry(answer.field.clone()).or_default(),
                role.sets.entry(set.id.clone()).or_default(),
                role.styles.entry(tag.style.clone()).or_default(),
            ] {
                counts.right += u64::from(right);
                counts.wrong += u64::from(wrong);
                counts.unsure += u64::from(!right && !wrong);
                counts.uncovered += u64::from(uncovered);
            }
            *report.review.entry(answer.review.clone()).or_default() += 1;
            if uncovered && assignment.gaps {
                *gaps
                    .entry(("concept".into(), answer.concept.clone()))
                    .or_default() += 1;
            }
            if !right && assignment.gaps {
                // Unique observation tokens per scored cell; no vocabulary or stop-list.
                let tokens: BTreeSet<_> = tag
                    .name
                    .split(|c: char| !c.is_alphanumeric())
                    .filter(|s| !s.is_empty())
                    .map(str::to_lowercase)
                    .collect();
                for token in tokens {
                    *gaps.entry(("token".into(), token)).or_default() += 1;
                }
            }
        }
    }
    report.gaps = gaps
        .into_iter()
        .map(|((kind, value), count)| Gap { kind, value, count })
        .collect();
    report.gaps.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| a.kind.cmp(&b.kind))
            .then_with(|| a.value.cmp(&b.value))
    });
    Ok(report)
}

/// Run real pre-fill with selected packs, keeping all answer keys outside it.
pub fn score(root: &Path, dirs: &[PathBuf], packs: Option<&Path>, empty: bool) -> Result<Report> {
    ensure!(!(empty && packs.is_some()), "--packs and --empty conflict");
    let config = Config::load(root)?;
    let directories = if dirs.is_empty() {
        public_sets(root)?
    } else {
        dirs.to_vec()
    };
    ensure!(!directories.is_empty(), "no sets");
    let sets = directories
        .iter()
        .map(|d| Set::load(d, &config.fields))
        .collect::<Result<Vec<_>>>()?;
    let assignments = directories
        .iter()
        .map(|dir| config.assignment(root, dir))
        .collect::<Result<Vec<_>>>()?;
    let (engine, ontology, coverage) = predict::load(
        packs.unwrap_or(&root.join(&config.shipped)),
        empty,
        config.pack_budget,
    )?;
    let predictions = sets
        .iter()
        .map(|s| predict::run(s, &config.fields, &engine, &ontology))
        .collect::<Result<Vec<_>>>()?;
    score_predictions(
        &sets,
        &config.fields,
        &predictions,
        &coverage,
        &engine.mapping_schema()?,
        &assignments,
    )
}

/// Short tabular rendering of the measured outcomes.
pub fn table(report: &Report) -> String {
    let mut result = "scope\tright\twrong\tunsure\tuncovered\n".to_owned();
    let mut row = |name: &str, c: &Counts| {
        result.push_str(&format!(
            "{name}\t{}\t{}\t{}\t{}\n",
            c.right, c.wrong, c.unsure, c.uncovered
        ))
    };
    row("total", &report.total);
    for (name, role) in &report.roles {
        row(&format!("role:{name}"), &role.total);
        for (field, c) in &role.fields {
            row(&format!("role:{name}/field:{field}"), c);
        }
    }
    for (name, c) in &report.fields {
        row(&format!("field:{name}"), c);
    }
    for (name, c) in &report.sets {
        row(&format!("set:{name}"), c);
    }
    for (name, c) in &report.styles {
        row(&format!("style:{name}"), c);
    }
    result
}

/// Baselines include fresh synthetic sets and all admitted public sets. Neither
/// timestamp nor machine path is serialized. No checked-in fixture is rewritten.
pub fn baseline(root: &Path, generated_out: &Path) -> Result<BTreeMap<String, Report>> {
    let config = Config::load(root)?;
    let mut dirs = Vec::new();
    for (name, role) in &config.roles {
        dirs.extend(generate_role(
            root,
            name,
            role.seed,
            &generated_out.join(name),
            None,
        )?);
        if role.public {
            dirs.extend(public_sets(root)?);
        }
    }
    config
        .profiles
        .iter()
        .map(|(name, profile)| {
            let packs = profile.packs.as_ref().map(|p| root.join(p));
            Ok((
                name.clone(),
                score(root, &dirs, packs.as_deref(), profile.empty)?,
            ))
        })
        .collect()
}

/// Stable human-readable baseline and descending gap rankings.
pub fn gaps_text(reports: &BTreeMap<String, Report>) -> String {
    let mut text = "Counts are scored cells; tokens count once per wrong/unsure cell. Uncovered is a subset of unsure. Public answer keys are DRAFT. Unlabelled cells are not scored.\n".to_owned();
    for (name, report) in reports {
        text.push_str(&format!(
            "\n{name}\n{}\ncount\tkind\tvalue\n",
            table(report)
        ));
        for gap in &report.gaps {
            text.push_str(&format!("{}\t{}\t{}\n", gap.count, gap.kind, gap.value));
        }
    }
    text
}

pub(crate) fn safe_id(id: &str) -> Result<()> {
    if id.is_empty()
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        bail!("invalid identifier {id:?}");
    }
    Ok(())
}
