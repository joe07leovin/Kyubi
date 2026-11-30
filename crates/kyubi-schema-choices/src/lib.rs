//! The schema packs as a person chooses them (owner 2026-11-22: "fix it like the plugin cards").
//!
//! Each pack's card, levels and machine types come from the pack's own `[card]`; nothing here names
//! a pack. How a name reads under a pack is rendered by the pack's own template from its example.
//! [`preview`] shows a pack's structure and one sample signal as the CLR writer writes it, under
//! the format the preview settings name (the one place a message body is built, hole 60).

use kyubi_context::schema_pack::{Catalog, Engine, Selection, render_template};
use kyubi_engine_api::SchemaChoice;
use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::path::Path;

/// The card role of a pack that only reads tag names (pack data: `[card] role`).
pub const NAMING_ROLE: &str = "naming";

/// The category of a pack a person uploaded whose card names none.
pub const COMPANY: &str = "Company";

/// Check an uploaded pack's `text` against the packs in `directory` and those already uploaded
/// (`company`): its id when a site can use it, else why not, in plain words.
///
/// # Errors
/// Why the text is not a pack a site can use.
pub fn check_upload(
    directory: &Path,
    company: &[String],
    text: &str,
    limit: NonZeroUsize,
) -> Result<String, String> {
    Catalog::load_with(directory, company, limit)
        .map_err(|e| e.to_string())?
        .check_upload(text)
}

/// The selectable packs in `directory`, at most `items`, with `in_use` marked.
///
/// # Errors
/// The packs cannot be read or composed.
pub fn choices(
    directory: &Path,
    company: &[String],
    in_use: &[String],
    site: Option<&str>,
    defaults: &BTreeMap<String, String>,
    limit: NonZeroUsize,
    items: usize,
) -> Result<Vec<SchemaChoice>, String> {
    let catalog = Catalog::load_with(directory, company, limit).map_err(|e| e.to_string())?;
    // Each card's "a value is named" line reads as the published topic: the same site id.
    let site_id = site_id(site)?;
    let mut out = Vec::new();
    for id in catalog.selectable() {
        if out.len() >= items {
            break;
        }
        let engine = catalog
            .select(&Selection {
                directory: Some(directory.to_owned()),
                packs: vec![id.clone()],
                defaults: defaults.clone(),
            })
            .map_err(|e| e.to_string())?;
        // A naming pack (its card says so) is no structure to build a site in.
        if engine
            .pack
            .card
            .as_ref()
            .is_some_and(|c| c.role == NAMING_ROLE)
        {
            continue;
        }
        let mut card = choice(
            &engine,
            id.clone(),
            in_use.contains(&id),
            &site_id,
            defaults,
            limit,
        );
        // A pack a person uploaded is the company's own, unless its card names a category.
        if catalog.is_company(&id) && card.category.is_empty() {
            card.category = COMPANY.to_owned();
        }
        out.push(card);
    }
    // The recommended pack first, as people meet it.
    out.sort_by_key(|c| !c.recommended);
    Ok(out)
}

fn choice(
    engine: &Engine,
    id: String,
    in_use: bool,
    site_id: &str,
    defaults: &BTreeMap<String, String>,
    limit: NonZeroUsize,
) -> SchemaChoice {
    let pack = &engine.pack;
    // Each level as people name it: its own label, else its column's header; the identifier only
    // for a pack that gives neither.
    let header = |field: &str| {
        pack.columns
            .iter()
            .find(|c| c.name == field)
            .map(|c| c.header.clone())
    };
    let levels = pack
        .levels
        .iter()
        .flatten()
        .map(|l| {
            let field = l.field.as_deref().unwrap_or(&l.id);
            l.label
                .clone()
                .or_else(|| header(field))
                .unwrap_or_else(|| field.to_owned())
        })
        .collect();
    let card = pack.card.clone().unwrap_or_default();
    let mut fields = example_fields(engine, defaults, &card.example);
    if !card.site_field.is_empty() {
        fields.insert(card.site_field.clone(), site_id.to_owned());
    }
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
        category: card.category,
        machine_types: card.machine_types,
        measures: card.measures,
        id,
        levels,
        // The levels the site names once (not a column of every tag), as the pack declares them.
        site_levels: engine
            .place_levels()
            .into_iter()
            .filter(|level| !level.per_tag)
            .map(|level| kyubi_engine_api::SiteLevelChoice {
                field: level.field,
                label: level.label,
                required: level.required,
            })
            .collect(),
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

/// The one reading the preview publishes (config/schema-preview.toml): data, never code.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Sample {
    edge: String,
    seq: u64,
    value: f64,
    quality: String,
    source_time_ms: i64,
    /// The format the sample is written in (`id@version`): the live-values output's.
    format: String,
    /// The message's keys a person reads first, in order; the rest fold under "More fields".
    #[serde(default)]
    lead: Vec<String>,
}

/// `pack`'s structure (its levels, or `levels` as the person customised them, and its machine
/// types) and one sample signal named under it, written by the CLR writer in the preview's format
/// (its body exactly as an output writing that format sends it). `site` is the box's configured
/// site id: the topic and the message carry the same one.
///
/// # Errors
/// The pack cannot be read, its example cannot be rendered, or the sample does not encode.
pub fn preview(
    directory: &Path,
    company: &[String],
    pack_id: &str,
    levels: Option<&[String]>,
    site: Option<&str>,
    defaults: &BTreeMap<String, String>,
    limit: NonZeroUsize,
) -> Result<kyubi_engine_api::SchemaPreview, String> {
    let catalog = Catalog::load_with(directory, company, limit).map_err(|e| e.to_string())?;
    if !catalog.selectable().iter().any(|id| id == pack_id) {
        return Err(format!("no schema pack {pack_id}"));
    }
    let engine = catalog
        .select(&Selection {
            directory: Some(directory.to_owned()),
            packs: vec![pack_id.to_owned()],
            defaults: defaults.clone(),
        })
        .map_err(|e| e.to_string())?;
    let sample = sample()?;
    let site_id = site_id(site)?;
    let shown = choice(
        &engine,
        pack_id.to_owned(),
        false,
        &site_id,
        defaults,
        limit,
    );
    let card = engine.pack.card.clone().unwrap_or_default();
    let mut fields = example_fields(&engine, defaults, &card.example);
    if !card.site_field.is_empty() {
        fields.insert(card.site_field.clone(), site_id.clone());
    }
    let template = engine
        .pack
        .topic_template
        .as_deref()
        .ok_or_else(|| format!("schema pack {pack_id} names no topic"))?;
    let levels_now: Vec<String> = levels.map_or_else(|| shown.levels.clone(), <[String]>::to_vec);
    let topic_levels = match levels {
        // As the pack names it.
        None => render_template(template, &fields, limit).map_err(|e| e.to_string())?,
        // Customised: each level's example by position (a new level reads as its own name), then
        // what the template names below the levels (the signal).
        Some(custom) => customised(&engine, template, &fields, custom),
    };
    // The topic below the output's own root: the root and its leaf are the output's settings
    // (its publication layout), chosen with the output, not with the schema.
    let topic = topic_levels;
    let (payload, keys) = encode(&sample, &site_id)?;
    Ok(kyubi_engine_api::SchemaPreview {
        pack: pack_id.to_owned(),
        tree: kyubi_engine_api::SchemaTree {
            levels: levels_now,
            machine_types: card.machine_types,
        },
        sample: kyubi_engine_api::SchemaSample {
            topic,
            payload,
            // Only keys the format's message has.
            lead: sample
                .lead
                .iter()
                .filter(|key| keys.contains(key.as_str()))
                .cloned()
                .collect(),
        },
    })
}

fn customised(
    engine: &Engine,
    template: &str,
    fields: &BTreeMap<String, String>,
    custom: &[String],
) -> String {
    let level_fields: Vec<String> = engine
        .pack
        .levels
        .iter()
        .flatten()
        .map(|l| l.field.clone().unwrap_or_else(|| l.id.clone()))
        .collect();
    let mut parts: Vec<String> = custom
        .iter()
        .enumerate()
        .map(|(at, name)| {
            level_fields
                .get(at)
                .and_then(|field| fields.get(field))
                .cloned()
                .unwrap_or_else(|| name.clone())
        })
        .collect();
    // The placeholders the template names that are not levels: what sits below them.
    let mut rest = template;
    while let Some((_, tail)) = rest.split_once('{') {
        let Some((key, after)) = tail.split_once('}') else {
            break;
        };
        if !level_fields.iter().any(|f| f == key)
            && let Some(value) = fields.get(key)
        {
            parts.push(value.clone());
        }
        rest = after;
    }
    parts.join("/")
}

/// The sample sealed as one reading of a log of `site_id`, written by the CLR writer of the
/// sample's format: the message (compact JSON) and its top-level keys.
fn encode(
    sample: &Sample,
    site_id: &str,
) -> Result<(String, std::collections::BTreeSet<String>), String> {
    use kyubi_core::{
        ChannelAddress, DeviceId, EdgeId, Envelope, LogId, MonoNs, Payload, PayloadEncoding,
        QualityClass, RawReading, Record, RunId, SeqId, SourceChannel, SourceQuality,
        TimestampMs,
    };
    let class = match sample.quality.as_str() {
        "good" => QualityClass::Good,
        "bad" => QualityClass::Bad,
        _ => QualityClass::Uncertain,
    };
    let log = LogId::raw(EdgeId::new(site_id).map_err(|e| e.to_string())?);
    let reading = RawReading {
        channel: SourceChannel {
            device: DeviceId::new("preview").map_err(|e| e.to_string())?,
            adapter: "preview".into(),
            address: ChannelAddress::new("preview").map_err(|e| e.to_string())?,
            encoding: PayloadEncoding::F64Be,
        },
        payload: Payload::from(sample.value.to_be_bytes().to_vec()),
        run: RunId::new(1),
        t_wall: TimestampMs::new(sample.source_time_ms),
        t_mono: MonoNs::new(0),
        t_origin: Some(TimestampMs::new(sample.source_time_ms)),
        source_id: None,
        source_quality: Some(SourceQuality {
            class,
            native: None,
        }),
        late: None,
    };
    let envelope = Envelope::seal(
        SeqId::new(sample.seq).map_err(|e| e.to_string())?,
        log.genesis(),
        Record::RawPayload(reading),
    );
    let mut writer = kyubi_clr::writer::Writer::shipped(&sample.format)?;
    let keys = writer
        .profile()
        .emitted(kyubi_clr::output::Shape::Reading)
        .map(|name| name.split('.').next().unwrap_or(name).to_owned())
        .collect();
    writer.open(log);
    let batch = writer
        .bodies(std::slice::from_ref(&envelope))
        .map_err(|e| e.to_string())?;
    if let Some((_, why)) = batch.refused {
        return Err(format!("the sample does not encode: {why}"));
    }
    let (_, message) = batch
        .items
        .into_iter()
        .next()
        .ok_or("the sample's format writes no message for a reading")?;
    let text = String::from_utf8(message.bytes().to_vec()).map_err(|e| e.to_string())?;
    Ok((text, keys))
}

#[cfg(test)]
mod tests;

/// The preview's sample reading (config/schema-preview.toml).
fn sample() -> Result<Sample, String> {
    toml::from_str(include_str!("../../../config/schema-preview.toml")).map_err(|e| e.to_string())
}

/// One site id for the topic, the message and the "a value is named" line alike: the box's
/// configured site id, else the sample's own; the field the pack says names the site takes it.
fn site_id(site: Option<&str>) -> Result<String, String> {
    let sample = sample()?;
    Ok(site
        .map(str::trim)
        .filter(|s| kyubi_core::EdgeId::new(*s).is_ok())
        .unwrap_or(&sample.edge)
        .to_owned())
}
