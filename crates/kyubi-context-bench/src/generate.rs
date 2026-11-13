use crate::{Answer, Comparison, Config, Result, Tag, csv_write, files, read, safe_id};
use anyhow::{Context, ensure};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct World {
    #[serde(default)]
    isolate_sort_noise: bool,
    id: String,
    concepts: BTreeMap<String, Concept>,
    levels: Vec<Level>,
    locations: BTreeMap<String, Vec<String>>,
    equipment: Vec<Equipment>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Level {
    id: String,
    field: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Concept {
    label: String,
    unit: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Equipment {
    concept: String,
    name: String,
    location: String,
    answers: BTreeMap<String, String>,
    signals: Vec<Signal>,
}
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Signal {
    concept: String,
    sort: Option<String>,
    answers: BTreeMap<String, String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Style {
    id: String,
    name: String,
    path: Vec<String>,
    words: BTreeMap<String, String>,
    abbreviations: BTreeMap<String, String>,
    second_language: BTreeMap<String, String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mess {
    plant_size: usize,
    abbreviation: f64,
    typo: f64,
    second_language: f64,
    missing_unit: f64,
    duplicate: f64,
    spare_diagnostic: f64,
    special: Vec<Signal>,
}

// SplitMix64's fixed algorithm constants are format constants, not tuning knobs.
// Integer sampling is platform-independent; no external RNG version can alter sets.
#[derive(Clone)]
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }
    fn choose(&mut self, size: usize) -> usize {
        (self.next() % size as u64) as usize
    }
    fn event(&mut self, rate: f64) -> bool {
        // 53 exact random bits, matching f64's mantissa, excluding the upper end.
        ((self.next() >> 11) as f64 / (1u64 << 53) as f64) < rate
    }
}

fn render(template: &str, values: &BTreeMap<&str, String>) -> Result<String> {
    let mut text = template.to_owned();
    for (key, value) in values {
        text = text.replace(&format!("{{{key}}}"), value);
    }
    ensure!(
        !text.contains(['{', '}']),
        "unknown template placeholder {text}"
    );
    Ok(text)
}

fn word(id: &str, world: &World, style: &Style, mess: &Mess, rng: &mut Rng) -> Result<String> {
    let concept = world
        .concepts
        .get(id)
        .with_context(|| format!("unknown world concept {id}"))?;
    let mut text = style.words.get(id).unwrap_or(&concept.label).clone();
    if rng.event(mess.abbreviation) {
        text = style.abbreviations.get(id).unwrap_or(&text).clone();
    }
    if rng.event(mess.second_language) {
        text = style.second_language.get(id).unwrap_or(&text).clone();
    }
    Ok(text)
}

/// Generate each discovered world/style pair. Answers are copied from world
/// truth before perturbing observations. Size means equipment samples per pair;
/// cycling a world's named assets gives repeated observations, not invented assets.
pub fn generate(root: &Path, seed: u64, out: &Path, size: Option<usize>) -> Result<Vec<PathBuf>> {
    let config = Config::load(root)?;
    generate_role(root, &config.default_role, seed, out, size)
}

/// Generate one declared role from its own frozen world/style directory.
pub fn generate_role(
    root: &Path,
    role: &str,
    seed: u64,
    out: &Path,
    size: Option<usize>,
) -> Result<Vec<PathBuf>> {
    let config = Config::load(root)?;
    let definition = config.roles.get(role).context("unknown generation role")?;
    let inputs = root.join(&definition.directory);
    let mess: Mess = read(&root.join("mess.toml"))?;
    for rate in [
        mess.abbreviation,
        mess.typo,
        mess.second_language,
        mess.missing_unit,
        mess.duplicate,
        mess.spare_diagnostic,
    ] {
        ensure!(
            rate.is_finite() && (0.0..=1.0).contains(&rate),
            "invalid mess probability"
        );
    }
    let worlds = files(&inputs.join("world"), "toml")?
        .into_iter()
        .map(|p| read::<World>(&p))
        .collect::<Result<Vec<_>>>()?;
    let styles = files(&inputs.join("styles"), "toml")?
        .into_iter()
        .map(|p| read::<Style>(&p))
        .collect::<Result<Vec<_>>>()?;
    ensure!(
        !worlds.is_empty() && !styles.is_empty(),
        "worlds/styles missing"
    );
    let size = size.unwrap_or(mess.plant_size);
    ensure!(size > 0, "plant size must be positive");
    let mut ids = BTreeSet::new();
    let mut output = Vec::new();
    for world in worlds {
        safe_id(&world.id)?;
        ensure!(!world.equipment.is_empty(), "world has no equipment");
        let mut levels = BTreeSet::new();
        let mut fields = BTreeSet::new();
        for level in &world.levels {
            safe_id(&level.id)?;
            ensure!(
                levels.insert(&level.id)
                    && fields.insert(&level.field)
                    && config.fields.iter().any(|f| f.id == level.field),
                "duplicate or unscored place level"
            );
            ensure!(
                !["object", "asset", "signal", "sort", "index", "name"]
                    .contains(&level.id.as_str()),
                "reserved template variable"
            );
        }
        ensure!(
            !world.levels.is_empty() && !world.locations.is_empty(),
            "place hierarchy absent"
        );
        let mut parents = BTreeMap::new();
        for path in world.locations.values() {
            ensure!(
                path.len() == world.levels.len(),
                "location depth differs from world levels"
            );
            for (depth, concept) in path.iter().enumerate() {
                ensure!(
                    world.concepts.contains_key(concept),
                    "unknown place concept {concept}"
                );
                let parent = depth.checked_sub(1).map(|p| &path[p]);
                if let Some(prior) = parents.insert(concept, (depth, parent)) {
                    ensure!(
                        prior == (depth, parent),
                        "place has conflicting level or parent"
                    );
                }
            }
        }
        for equipment in &world.equipment {
            ensure!(
                world.concepts.contains_key(&equipment.concept)
                    && world.concepts.contains_key(&equipment.name)
                    && world.locations.contains_key(&equipment.location)
                    && !equipment.signals.is_empty(),
                "invalid equipment"
            );
            for (field, concept) in &equipment.answers {
                ensure!(
                    config.fields.iter().any(|f| &f.id == field)
                        && !fields.contains(field)
                        && world.concepts.contains_key(concept),
                    "invalid equipment truth"
                );
            }
            for signal in equipment.signals.iter().chain(&mess.special) {
                ensure!(
                    world.concepts.contains_key(&signal.concept),
                    "signal concept absent"
                );
                ensure!(!signal.answers.is_empty(), "signal lacks truth");
                ensure!(
                    signal
                        .sort
                        .as_ref()
                        .is_none_or(|s| world.concepts.contains_key(s)),
                    "unknown signal sort"
                );
                for (field, concept) in &signal.answers {
                    ensure!(
                        config.fields.iter().any(|f| &f.id == field)
                            && !fields.contains(field)
                            && !equipment.answers.contains_key(field)
                            && world.concepts.contains_key(concept),
                        "invalid world truth {field}: {concept}"
                    );
                }
            }
        }
        for style in &styles {
            safe_id(&style.id)?;
            let id = format!("{}--{}", world.id, style.id);
            ensure!(ids.insert(id.clone()), "duplicate world/style id");
            let dest = out.join(&id);
            ensure!(
                !dest.exists(),
                "output set already exists: {}",
                dest.display()
            );
            let mut rng = Rng(seed);
            let mut tags = Vec::new();
            let mut answers = Vec::new();
            let start = rng.choose(world.equipment.len());
            for instance in 0..size {
                let equipment = &world.equipment
                    [(start + instance % world.equipment.len()) % world.equipment.len()];
                let location = &world.locations[&equipment.location];
                let mut common_answers = equipment.answers.clone();
                for (level, concept) in world.levels.iter().zip(location) {
                    common_answers.insert(level.field.clone(), concept.clone());
                }
                for original in &equipment.signals {
                    let signal = if rng.event(mess.spare_diagnostic) {
                        ensure!(!mess.special.is_empty(), "special signal list empty");
                        &mess.special[rng.choose(mess.special.len())]
                    } else {
                        original
                    };
                    let mut values = BTreeMap::from([
                        (
                            "object",
                            word(&equipment.concept, &world, style, &mess, &mut rng)?,
                        ),
                        (
                            "asset",
                            word(&equipment.name, &world, style, &mess, &mut rng)?,
                        ),
                        (
                            "signal",
                            word(&signal.concept, &world, style, &mess, &mut rng)?,
                        ),
                        (
                            "sort",
                            signal
                                .sort
                                .as_ref()
                                .map(|s| {
                                    if world.isolate_sort_noise {
                                        word(s, &world, style, &mess, &mut rng.clone())
                                    } else {
                                        word(s, &world, style, &mess, &mut rng)
                                    }
                                })
                                .transpose()?
                                .unwrap_or_default(),
                        ),
                        ("index", instance.to_string()),
                    ]);
                    for (level, concept) in world.levels.iter().zip(location) {
                        values.insert(&level.id, word(concept, &world, style, &mess, &mut rng)?);
                    }
                    let mut name = render(&style.name, &values)?;
                    if rng.event(mess.typo) && !name.is_empty() {
                        let at = rng.choose(name.chars().count());
                        name = name
                            .chars()
                            .enumerate()
                            .filter(|(i, _)| *i != at)
                            .map(|(_, c)| c)
                            .collect();
                    }
                    values.insert("name", name.clone());
                    let shown_path = style
                        .path
                        .iter()
                        .map(|p| render(p, &values))
                        .collect::<Result<Vec<_>>>()?;
                    let path = serde_json::to_string(&shown_path)?;
                    let unit = if rng.event(mess.missing_unit) {
                        String::new()
                    } else {
                        world.concepts[&signal.concept]
                            .unit
                            .clone()
                            .unwrap_or_default()
                    };
                    let copies = 1 + usize::from(rng.event(mess.duplicate));
                    for _ in 0..copies {
                        let tag_id = format!("{}:{}", id, tags.len());
                        tags.push(Tag {
                            id: tag_id.clone(),
                            style: style.id.clone(),
                            name: name.clone(),
                            path: path.clone(),
                            unit: unit.clone(),
                            parent_type: String::new(),
                        });
                        for (field, concept) in common_answers.iter().chain(&signal.answers) {
                            let definition = config
                                .fields
                                .iter()
                                .find(|f| &f.id == field)
                                .context("unknown answer field")?;
                            let shown;
                            let concept = if definition.comparison == Comparison::Identity {
                                let source = definition
                                    .source
                                    .as_deref()
                                    .context("identity source absent")?;
                                let placeholder = format!("{{{source}}}");
                                // The world decides the segment's role, not the predictor.
                                // A flat source supplies no parent segments to label.
                                let Some(index) =
                                    style.path.iter().position(|part| part == &placeholder)
                                else {
                                    continue;
                                };
                                shown = shown_path[index].clone();
                                &shown
                            } else {
                                concept
                            };
                            answers.push(Answer {
                                tag_id: tag_id.clone(),
                                field: field.clone(),
                                concept: concept.clone(),
                                review: "GENERATED".into(),
                            });
                        }
                    }
                }
            }
            fs::create_dir_all(&dest)?;
            csv_write(&dest.join("tags.csv"), &tags)?;
            csv_write(&dest.join("answers.csv"), &answers)?;
            fs::write(
                dest.join("role.toml"),
                toml::to_string(&crate::SetRole {
                    role: role.to_owned(),
                })?,
            )?;
            fs::write(
                dest.join("SOURCE.md"),
                format!(
                    "# Synthetic set {id}\n\nGENERATED independent world truth; no source observations or pack-derived answers.\nSeed: {seed}; equipment samples: {size}.\nFormat: SplitMix64, sorted world/style files, UTF-8 CSV with LF.\nWorld: {}; style: {}. Mess settings from mess.toml.\nNamed assets and their place ancestry come from the world, never from a pack.\nA seed-selected starting asset is followed by a cycle through the world assets; larger sizes repeat observations of those assets, without inventing identities.\nStyles render place levels, asset names, quantities and signal sorts.\nIdentity answers retain the exact shown path segment after rendering and mess, not a canonical vocabulary term. Missing parent segments (including flat-path place/asset parents) are unlabelled. Vocabulary answers retain world concept IDs.\nDuplicate names retain distinct tag IDs. World meanings survive perturbations; identity answers follow shown spelling.\nOnly labelled answer cells are scored; no inferred answer for unlabelled cells.\n",
                    world.id, style.id
                ),
            )?;
            output.push(dest);
        }
    }
    Ok(output)
}
