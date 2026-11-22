//! The schema packs as a person chooses them (owner 2026-11-22: "fix it like the plugin cards").
//!
//! Each pack's card, levels and machine types come from the pack's own `[card]`; nothing here names
//! a pack. How a name reads under a pack is rendered by the pack's own template from its example.

use kyubi_context::schema_pack::{Catalog, Engine, Selection, render_template};
use kyubi_engine_api::SchemaChoice;
use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::path::Path;

/// The selectable packs in `directory`, at most `items`, with `in_use` marked.
///
/// # Errors
/// The packs cannot be read or composed.
pub fn choices(
    directory: &Path,
    in_use: &[String],
    defaults: &BTreeMap<String, String>,
    limit: NonZeroUsize,
    items: usize,
) -> Result<Vec<SchemaChoice>, String> {
    let catalog = Catalog::load(directory, limit).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for id in catalog.selectable().into_iter().take(items) {
        let engine = catalog
            .select(&Selection {
                directory: Some(directory.to_owned()),
                packs: vec![id.clone()],
                defaults: defaults.clone(),
            })
            .map_err(|e| e.to_string())?;
        out.push(choice(
            &engine,
            id.clone(),
            in_use.contains(&id),
            defaults,
            limit,
        ));
    }
    // The recommended pack first, as people meet it.
    out.sort_by_key(|c| !c.recommended);
    Ok(out)
}

fn choice(
    engine: &Engine,
    id: String,
    in_use: bool,
    defaults: &BTreeMap<String, String>,
    limit: NonZeroUsize,
) -> SchemaChoice {
    let pack = &engine.pack;
    let header = |field: &str| {
        pack.columns
            .iter()
            .find(|c| c.name == field)
            .map_or_else(|| field.to_owned(), |c| c.header.clone())
    };
    let levels = pack
        .levels
        .iter()
        .flatten()
        .map(|l| header(l.field.as_deref().unwrap_or(&l.id)))
        .collect();
    let card = pack.card.clone().unwrap_or_default();
    let fields = example_fields(engine, defaults, &card.example);
    let example = pack
        .topic_template
        .as_deref()
        .and_then(|t| render_template(t, &fields, limit).ok())
        .unwrap_or_default();
    SchemaChoice {
        title: if card.title.is_empty() {
            id.clone()
        } else {
            card.title
        },
        line: card.line,
        icon: card.icon,
        recommended: card.recommended,
        machine_types: card.machine_types,
        id,
        levels,
        example,
        in_use,
    }
}

/// One value per field: the box's own captured defaults win, then the pack's card example, then
/// each column's example or header, then each level's id.
fn example_fields(
    engine: &Engine,
    defaults: &BTreeMap<String, String>,
    card: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let pack = &engine.pack;
    let mut fields: BTreeMap<String, String> = pack
        .columns
        .iter()
        .map(|c| {
            let shown = if c.example.is_empty() {
                &c.header
            } else {
                &c.example
            };
            (c.name.clone(), shown.clone())
        })
        .collect();
    for level in pack.levels.iter().flatten() {
        fields
            .entry(level.field.clone().unwrap_or_else(|| level.id.clone()))
            .or_insert_with(|| level.id.clone());
    }
    fields.extend(card.clone());
    fields.extend(defaults.clone());
    fields
}

#[cfg(test)]
mod tests;
