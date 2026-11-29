//! Generator engine (GENERATE): the site model and a template pack into a set of files.
//!
//! - A *pack* is a folder of data: `pack.toml` (name, version, licence, the model views and
//!   versions it reads, maps from model values to the target's words, files: template → out
//!   path) and its templates, in the shared template language (`kyubi-templates`). No vendor,
//!   file format or KPI name is in this crate.
//! - The *model views* ([`views`]) are a small, versioned, read-only picture of the site: the
//!   site, its machines with their signals, the signals, the schemas. A pack names the versions
//!   it reads; one Kyubi does not have is refused at load, never rendered half.
//! - A *set* ([`GeneratedSet`]) is the files of one pack at one model position, each with its
//!   SHA-256; the same model and pack always give the same set. It is sealed as a record.
//!
//! Limits (file and set size, file count, depth, identifier length, items) are settings
//! ([`Limits`], `generate/limits.toml`).
pub mod diagram;
pub mod import;
mod process_areas;
pub mod record;
mod representation;
pub mod views;

use serde::Deserialize;
use serde_json::{Map, Value};
use sha2::{Digest as _, Sha256};
use std::collections::BTreeMap;
use std::path::{Component, Path};

pub use record::{GeneratedFile, GeneratedSet};

/// A set's files: path inside the set and bytes, in the pack's order.
pub type Contents = Vec<(String, Vec<u8>)>;

/// Why a pack was refused or a set not generated, in plain words.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Error(pub String);

macro_rules! fail {
    ($($t:tt)*) => { Error(format!($($t)*)) };
}
pub(crate) use fail;

/// The generator's limits (`generate/limits.toml`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// Deepest nesting of template blocks.
    pub template_depth: usize,
    /// Longest identifier.
    pub name_chars: usize,
    /// Largest file read or written.
    pub file_bytes: usize,
    /// Largest set.
    pub set_bytes: usize,
    /// Most files in a set.
    pub files: usize,
    /// Most machines or signals in a view.
    pub items: usize,
    /// Deepest folder nesting an imported export may have.
    pub import_depth: usize,
    /// Most items read from an imported export.
    pub import_items: usize,
}

impl Limits {
    /// Read a limits file.
    ///
    /// # Errors
    /// Not TOML, an unknown or missing field.
    pub fn parse(text: &str) -> Result<Self, Error> {
        toml::from_str(text).map_err(|e| fail!("generator limits: {e}"))
    }
    fn bounds(self) -> kyubi_templates::Bounds {
        kyubi_templates::Bounds {
            depth: self.template_depth,
            name_chars: self.name_chars,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct PackFile {
    #[serde(default)]
    faceplates: BTreeMap<String, representation::Faceplate>,
    name: String,
    version: String,
    licence: String,
    description: String,
    /// Roles required from the selected output layout.
    #[serde(default)]
    output_roles: Vec<String>,
    #[serde(default)]
    optional_output_roles: Vec<String>,
    /// View name → the version the pack reads.
    views: BTreeMap<String, u32>,
    #[serde(default, rename = "map")]
    maps: Vec<MapSpec>,
    #[serde(rename = "file")]
    files: Vec<FileSpec>,
    /// Where the pack's target format is defined (the vendor's own published documents).
    #[serde(default)]
    cites: Vec<String>,
    /// The pack's own words (a server name, a folder): `values.<name>` in templates; a site
    /// changes them in its copy of the pack.
    #[serde(default)]
    values: BTreeMap<String, toml::Value>,
    /// Typed numeric settings for templates in both strict YAML and TOML.
    #[serde(default)]
    integers: BTreeMap<String, i64>,
    /// The grid a pack that reads the `diagram` view draws on.
    #[serde(default)]
    grid: Option<diagram::Grid>,
    /// How an export in the pack's format is read back as evidence.
    #[serde(default)]
    import: Option<import::Spec>,
}

/// A table from a model value to the target's word, applied to every item of a view.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct MapSpec {
    /// The field added to each item.
    name: String,
    /// The view whose items get it (`signals`; also applied to each machine's signals).
    view: String,
    /// The item's field it reads.
    from: String,
    /// Value → word.
    table: BTreeMap<String, String>,
    /// The word when the value is not in the table; without it, an unknown value is refused.
    #[serde(default)]
    default: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileSpec {
    /// Render a separate file for each item of this declared view. The item is exposed
    /// as `item`, and its stable string id selects the output subdirectory.
    #[serde(default)]
    each: Option<String>,
    template: String,
    out: String,
}

/// A loaded pack: its declarations and parsed templates.
#[derive(Debug, Clone)]
pub struct Pack {
    faceplates: BTreeMap<String, representation::Faceplate>,
    /// The pack's name.
    pub name: String,
    /// Its version.
    pub version: String,
    /// Its licence.
    pub licence: String,
    /// What it makes.
    pub description: String,
    /// Where its target format is defined.
    pub cites: Vec<String>,
    views: BTreeMap<String, u32>,
    maps: Vec<MapSpec>,
    output_roles: Vec<String>,
    optional_output_roles: Vec<String>,
    values: BTreeMap<String, toml::Value>,
    grid: Option<diagram::Grid>,
    import: Option<import::Spec>,
    files: Vec<(FileSpec, kyubi_templates::Template)>,
}

/// An output path inside the set: relative, plain segments, no `..`, no drive or root.
fn plain_out(path: &str, name_chars: usize) -> bool {
    !path.is_empty() && !path.contains('\\') && Path::new(path).components().all(|c| {
        matches!(c, Component::Normal(s) if s.to_str().is_some_and(|s| {
            !s.is_empty()
                && s.len() <= name_chars
                && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
                && !s.starts_with('.')
        }))
    })
}

impl Pack {
    /// Load a pack folder.
    ///
    /// # Errors
    /// No or an invalid `pack.toml`, a view version Kyubi does not have, an output path that
    /// leaves the set, an unreadable or invalid template.
    pub fn load(folder: &Path, limits: Limits) -> Result<Self, Error> {
        let cap = std::num::NonZeroUsize::new(limits.file_bytes)
            .ok_or_else(|| fail!("file_bytes is 0"))?;
        let read = |path: &Path| -> Result<String, Error> {
            let bytes = kyubi_fs::read_bounded(path, cap)
                .map_err(|e| fail!("cannot read {}: {e}", path.display()))?;
            String::from_utf8(bytes).map_err(|_| fail!("{} is not UTF-8", path.display()))
        };
        // pack.yaml (strict YAML) or pack.toml: the same model.
        let yaml = folder.join("pack.yaml");
        let (path, format) = if yaml.is_file() {
            (yaml, kyubi_strict::Format::Yaml)
        } else {
            (folder.join("pack.toml"), kyubi_strict::Format::Toml)
        };
        let mut declared: PackFile =
            kyubi_strict::load(&read(&path)?, format, kyubi_strict::Limits::shipped())
                .map_err(|e| fail!("{}: {e}", path.display()))?;
        for (key, number) in declared.integers {
            if declared
                .values
                .insert(key.clone(), toml::Value::Integer(number))
                .is_some()
            {
                return Err(fail!("duplicate pack setting `{key}`"));
            }
        }
        if !kyubi_templates::is_identifier(&declared.name, limits.name_chars) {
            return Err(fail!("pack name {:?} is not a plain name", declared.name));
        }
        if declared.views.contains_key("outputs") == declared.output_roles.is_empty() {
            return Err(fail!(
                "pack {} must declare the outputs view and its required roles together",
                declared.name
            ));
        }
        if !declared.optional_output_roles.is_empty() && !declared.views.contains_key("outputs") {
            return Err(fail!("optional output roles require the outputs view"));
        }
        for (view, version) in &declared.views {
            match views::VERSIONS.iter().find(|(name, _)| name == view) {
                Some((_, have)) if have == version => {}
                Some((_, have)) => {
                    return Err(fail!(
                        "pack {} reads view {view} v{version}; this Kyubi has v{have}",
                        declared.name
                    ));
                }
                None => {
                    return Err(fail!(
                        "pack {} reads view {view}, which this Kyubi does not have",
                        declared.name
                    ));
                }
            }
        }
        match (
            declared.views.contains_key("diagram") || declared.views.contains_key("process_areas"),
            declared.grid,
        ) {
            (true, None) => {
                return Err(fail!(
                    "pack {} reads the diagram view but has no [grid]",
                    declared.name
                ));
            }
            (true, Some(g))
                if [g.column, g.row, g.node_width, g.node_height]
                    .iter()
                    .any(|v| *v <= 0)
                    || g.margin < 0
                    || g.node_width >= g.column
                    || g.node_height >= g.row =>
            {
                return Err(fail!(
                    "pack {}: the grid's cells must be larger than its nodes, every size above 0",
                    declared.name
                ));
            }
            _ => {}
        }
        if let Some(spec) = &declared.import {
            for field in &spec.fields {
                if let Some(unmap) = &field.unmap
                    && !declared.maps.iter().any(|m| &m.name == unmap)
                {
                    return Err(fail!(
                        "import field {} reverses map {unmap}, which the pack does not have",
                        field.kind
                    ));
                }
            }
        }
        for map in &declared.maps {
            if !kyubi_templates::is_identifier(&map.name, limits.name_chars)
                || map.name.contains('-')
            {
                return Err(fail!("map name {:?} is not a field name", map.name));
            }
            if !declared.views.contains_key(&map.view) {
                return Err(fail!(
                    "map {} applies to view {}, which the pack does not read",
                    map.name,
                    map.view
                ));
            }
        }
        if declared.files.is_empty() || declared.files.len() > limits.files {
            return Err(fail!(
                "pack {} names {} files; 1 to {} are allowed",
                declared.name,
                declared.files.len(),
                limits.files
            ));
        }
        let mut files = Vec::new();
        for spec in declared.files {
            if let Some(view) = &spec.each
                && !declared.views.contains_key(view)
            {
                return Err(fail!("file {} iterates undeclared view {view}", spec.out));
            }
            if !plain_out(&spec.out, limits.name_chars)
                || !plain_out(&spec.template, limits.name_chars)
            {
                return Err(fail!(
                    "file {:?} → {:?}: a path must stay inside the pack and the set",
                    spec.template,
                    spec.out
                ));
            }
            let text = read(&folder.join(&spec.template))?;
            let template = kyubi_templates::Template::parse(&spec.template, &text, limits.bounds())
                .map_err(|e| fail!("{e}"))?;
            files.push((spec, template));
        }
        let mut outs: Vec<_> = files
            .iter()
            .map(|(spec, _)| (&spec.each, &spec.out))
            .collect();
        outs.sort_unstable();
        if outs.windows(2).any(|w| w[0] == w[1]) {
            return Err(fail!("pack {} writes one path twice", declared.name));
        }
        Ok(Self {
            faceplates: declared.faceplates,
            name: declared.name,
            version: declared.version,
            licence: declared.licence,
            description: declared.description,
            cites: declared.cites,
            views: declared.views,
            maps: declared.maps,
            output_roles: declared.output_roles,
            optional_output_roles: declared.optional_output_roles,
            values: declared.values,
            grid: declared.grid,
            import: declared.import,
            files,
        })
    }

    /// The template context: only the views the pack declared, with its maps applied.
    fn context(&self, model: &views::Views, limits: Limits) -> Result<Value, Error> {
        let all = model.to_value();
        let mut context = Map::new();
        for view in self.views.keys() {
            context.insert(view.clone(), all.get(view).cloned().unwrap_or(Value::Null));
        }
        if self.views.contains_key("outputs") {
            let names = model.outputs.as_ref().ok_or_else(|| {
                fail!(
                    "pack {} needs a selected output with a verified layout",
                    self.name
                )
            })?;
            let mut roles = Map::new();
            for role in &self.output_roles {
                let name = names
                    .get(role)
                    .filter(|name| !name.is_empty())
                    .ok_or_else(|| {
                        fail!("selected output has no physical name for required role {role}")
                    })?;
                roles.insert(role.clone(), Value::String(name.clone()));
            }
            for role in &self.optional_output_roles {
                if let Some(name) = names.get(role).filter(|name| !name.is_empty()) {
                    roles.insert(role.clone(), Value::String(name.clone()));
                }
            }
            // Each point as the output publishes it, and what the answer was made from: every
            // screen generated from an output names the map it was made from.
            if !model.output_points.is_empty() {
                roles.insert(
                    "points".into(),
                    serde_json::to_value(&model.output_points).map_err(|e| fail!("{e}"))?,
                );
            }
            if let Some(made_from) = &model.made_from {
                roles.insert(
                    "made_from".into(),
                    serde_json::to_value(made_from).map_err(|e| fail!("{e}"))?,
                );
            }
            context.insert("outputs".into(), Value::Object(roles));
        }
        for view in ["area_signals", "kind_signals"] {
            if self.views.contains_key(view) {
                context.insert(view.into(), model.grouped_signals(view));
            }
        }
        if self.views.contains_key("process_machines") {
            context.insert(
                "process_machines".into(),
                serde_json::to_value(model.process_machines())
                    .map_err(|e| fail!("cannot encode process machines: {e}"))?,
            );
        }
        if self.views.contains_key("machine_kinds") || self.views.contains_key("reading_format") {
            let data = representation::load(model, limits)?;
            if self.views.contains_key("reading_format") {
                if let Some(machines) = context
                    .get_mut("process_machines")
                    .and_then(Value::as_array_mut)
                {
                    data.reading_format.signals(machines)?;
                }
                context.insert(
                    "reading_format".into(),
                    serde_json::to_value(&data.reading_format)
                        .map_err(|e| fail!("cannot encode reading format: {e}"))?,
                );
            }
            if self.views.contains_key("machine_kinds") {
                context.insert(
                    "machine_kinds".into(),
                    representation::project(model, &data, &self.faceplates, limits)?,
                );
            }
        }
        if let (true, Some(grid)) = (self.views.contains_key("diagram"), self.grid) {
            context.insert(
                "diagram".into(),
                serde_json::to_value(diagram::layout(model, grid)).unwrap_or(Value::Null),
            );
        }
        context.insert(
            "values".into(),
            serde_json::to_value(&self.values).unwrap_or(Value::Null),
        );
        for map in &self.maps {
            let apply = |item: &mut Value| -> Result<(), Error> {
                let key = match item.get(&map.from) {
                    Some(Value::String(s)) => s.clone(),
                    Some(Value::Null) | None => String::new(),
                    Some(other) => other.to_string(),
                };
                let word = map
                    .table
                    .get(&key)
                    .or(map.default.as_ref())
                    .ok_or_else(|| fail!("map {}: no word for {} {key:?}", map.name, map.from))?;
                if let Value::Object(fields) = item {
                    fields.insert(map.name.clone(), Value::String(word.clone()));
                }
                Ok(())
            };
            match context.get_mut(&map.view) {
                Some(Value::Array(items)) => items.iter_mut().try_for_each(apply)?,
                _ => return Err(fail!("map {}: view {} is not a list", map.name, map.view)),
            }
            // A machine and a device carry their own signals: they get the same words.
            if map.view == "signals" {
                for group in ["machines", "devices"] {
                    if let Some(Value::Array(owners)) = context.get_mut(group) {
                        for owner in owners {
                            if let Some(Value::Array(signals)) = owner.get_mut("signals") {
                                signals.iter_mut().try_for_each(apply)?;
                            }
                        }
                    }
                }
            }
        }
        if self.views.contains_key("process_areas") {
            let grid = self
                .grid
                .ok_or_else(|| fail!("process areas need a grid"))?;
            let areas = process_areas::layout(&context, &model.drawing_points, grid, limits)?;
            context.insert("process_areas".into(), areas);
        }
        Ok(Value::Object(context))
    }

    /// Read an export in this pack's format back as evidence (names, addresses, units,
    /// ranges, types with their place in the file), for a person to confirm; never a change
    /// to the model by itself.
    ///
    /// # Errors
    /// The pack declares no import, or the export is refused by its reader.
    pub fn import(&self, bytes: &[u8], limits: Limits) -> Result<Vec<import::Evidence>, Error> {
        let spec = self
            .import
            .as_ref()
            .ok_or_else(|| fail!("pack {} reads nothing back", self.name))?;
        // A word two Kyubi values share (Int2 for i16be and u8) gives no evidence: never a guess.
        let unmaps: BTreeMap<String, BTreeMap<String, Option<String>>> = self
            .maps
            .iter()
            .map(|m| {
                let mut reverse: BTreeMap<String, Option<String>> = BTreeMap::new();
                for (value, word) in &m.table {
                    reverse
                        .entry(word.clone())
                        .and_modify(|v| *v = None)
                        .or_insert_with(|| Some(value.clone()));
                }
                (m.name.clone(), reverse)
            })
            .collect();
        import::read(spec, &unmaps, bytes, limits)
    }

    /// Generate this pack's set from `model` at `position` (the log position the model was read
    /// at): every file, its digest, and the set within the limits.
    ///
    /// # Errors
    /// A template refused the model (an unknown placeholder, a value of the wrong kind, a value
    /// XML cannot carry), a map with no word, or a file or set over its limit.
    pub fn generate(
        &self,
        model: &views::Views,
        position: u64,
        limits: Limits,
    ) -> Result<(GeneratedSet, Contents), Error> {
        model.check(limits)?;
        let context = self.context(model, limits)?;
        let mut files = Vec::new();
        let mut contents = Vec::new();
        let mut total = 0_usize;
        let mut paths = std::collections::BTreeSet::new();
        let mut emit = |out: String,
                        template: &kyubi_templates::Template,
                        scope: &Value|
         -> Result<(), Error> {
            if files.len() >= limits.files || !paths.insert(out.clone()) {
                return Err(fail!("too many output files or duplicate path: {out}"));
            }
            let text = template
                .render(scope, limits.file_bytes)
                .map_err(|e| fail!("{} ({out}): {e}", self.name))?;
            total = total
                .checked_add(text.len())
                .ok_or_else(|| fail!("output size overflow"))?;
            if total > limits.set_bytes {
                return Err(fail!(
                    "pack {} makes more than {} bytes",
                    self.name,
                    limits.set_bytes
                ));
            }
            let sha256: [u8; 32] = Sha256::digest(text.as_bytes()).into();
            files.push(GeneratedFile {
                path: out.clone(),
                sha256: kyubi_core::Hash32::from_bytes(sha256),
                bytes: text.len() as u64,
            });
            contents.push((out, text.into_bytes()));
            Ok(())
        };
        for (spec, template) in &self.files {
            if let Some(view) = &spec.each {
                let items = context[view.as_str()]
                    .as_array()
                    .ok_or_else(|| fail!("view {view} is not a list"))?;
                for item in items {
                    let id = item
                        .get("id")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .ok_or_else(|| fail!("view {view} needs a stable item id"))?;
                    // A model label never becomes a path. Hash the full id so inserting
                    // or renaming a different item leaves the resource address stable.
                    let digest =
                        kyubi_core::Hash32::from_bytes(Sha256::digest(id.as_bytes()).into())
                            .to_string();
                    let out = format!("{}/{}", &digest[..32], spec.out);
                    if !plain_out(&out, limits.name_chars) {
                        return Err(fail!("generated path exceeds pack limits"));
                    }
                    let mut scope = serde_json::json!({"item": item, "values": context["values"]});
                    if let Some(outputs) = context.get("outputs") {
                        scope["outputs"] = outputs.clone();
                    }
                    emit(out, template, &scope)?;
                }
            } else {
                emit(spec.out.clone(), template, &context)?;
            }
        }
        Ok((
            GeneratedSet {
                pack: self.name.clone(),
                pack_version: self.version.clone(),
                site: model.site.id.clone(),
                position,
                files,
            },
            contents,
        ))
    }
}
