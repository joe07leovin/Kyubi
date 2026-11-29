//! The generate role: `kyubi generate` writes one pack's set (documents, diagrams, SCADA files)
//! from this site's confirmed model, and `kyubi generate import` reads an export in a pack's
//! format back as evidence. Packs are folders of data (generate/packs beside the program); a
//! customer's pack is given with `--pack <folder>`. Same model in, same files out.
mod drawing_positions;
mod output_layout;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, anyhow, ensure};
use kyubi_base::role::{Behaviour, Commands, Context, Group, Role};
use kyubi_generator::views::{Signal, Site, Views};
use kyubi_generator::{Limits, Pack};

/// The generate role.
#[derive(Debug, Default)]
pub struct Generate;

impl Role for Generate {
    fn name(&self) -> &str {
        "generate"
    }
    fn commands(&self) -> Vec<Box<dyn Commands>> {
        vec![Box::new(Group::new(run).behaviour(|_| Behaviour {
            workspace: false,
            ..Behaviour::default()
        }))]
    }
}

// The commands it adds (a plain comment: clap would make a doc comment the parent's help).
#[derive(Debug, clap::Subcommand)]
enum Command {
    /// Write a pack's files (documents, diagrams, SCADA tag exports) from the confirmed model.
    #[command(subcommand)]
    Generate(GenerateCommand),
}

#[derive(Debug, clap::Subcommand)]
enum GenerateCommand {
    /// Write one pack's set into a new folder, with `generated-set.json` (each file's digest).
    Set {
        /// The pack: a name under generate/packs, or a folder.
        #[arg(long)]
        pack: String,
        /// Read this configured output's signed layout for packs that declare output roles.
        #[arg(long)]
        output: Option<String>,
        /// The folder to write (it must not exist yet).
        #[arg(long)]
        out: PathBuf,
        /// The folder holding packs/ and limits.toml; generate/ beside the program when not given.
        #[arg(long)]
        packs: Option<PathBuf>,
    },
    /// Read an export in a pack's format (an Ignition tag export, say) and list what it says as
    /// evidence: proposals for a person, never a change to the model.
    Import {
        /// The pack whose format the export is in.
        #[arg(long)]
        pack: String,
        /// The export file.
        file: PathBuf,
        /// As for `set`.
        #[arg(long)]
        packs: Option<PathBuf>,
    },
}

/// generate/ beside the program, else the repository's (a development build): the one data
/// folder lookup (packaging/data-folders.toml).
fn folder(given: Option<PathBuf>) -> anyhow::Result<PathBuf> {
    if let Some(folder) = given {
        return Ok(folder);
    }
    kyubi_collector::deploy_folder::data_folder("generate", "packs").ok_or_else(|| {
        anyhow::anyhow!(
            "no generator packs found: put generate/ beside the program or give --packs"
        )
    })
}

fn load(folder: &Path, pack: &str) -> anyhow::Result<(Pack, Limits)> {
    let limits = Limits::parse(
        &std::fs::read_to_string(folder.join("limits.toml"))
            .with_context(|| format!("cannot read {}", folder.join("limits.toml").display()))?,
    )?;
    let named = folder.join("packs").join(pack);
    let path = if kyubi_generator_name(pack) && named.is_dir() {
        named
    } else {
        PathBuf::from(pack)
    };
    Ok((Pack::load(&path, limits)?, limits))
}

fn kyubi_generator_name(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// The site's views from its confirmed mappings and the configured channels' encodings.
pub fn views(config: &Path) -> anyhow::Result<Views> {
    views_for_output(config, None)
}

fn views_for_output(config: &Path, output: Option<&str>) -> anyhow::Result<Views> {
    let mut channels = kyubi_collector::workspace::load(config)?;
    let edge = channels.edge_id(None)?.to_string();
    let encodings: std::collections::BTreeMap<(String, String), String> =
        kyubi_collector::workspace::sources(&channels)
            .into_iter()
            .map(|c| {
                (
                    (c.device.to_string(), c.address.to_string()),
                    c.encoding.name().to_owned(),
                )
            })
            .collect();
    let (mappings, kinds) =
        kyubi_collector::output_schemas::confirmed_for_views(config, &channels)?;
    // Resolve both the level id and segment against the confirmed machine owners.
    let mut owners = std::collections::BTreeMap::new();
    for path in mappings.iter().filter_map(|m| m.path.as_ref()) {
        if let Some(owner) = &path.owner {
            let mut levels = Vec::new();
            let mut segments = Vec::new();
            for component in path.path.components() {
                levels.push((component.id.to_string(), component.segment.to_string()));
                segments.push(component.segment.as_str());
                if segments.join("/") == *owner {
                    owners.insert(levels, owner.clone());
                    break;
                }
            }
        }
    }
    // What the sources declared: machines the model holds whether or not a tag is mapped.
    let documents = drawing_positions::read(config)?;
    let mut declared_machines = Vec::new();
    for declaration in documents.iter().flat_map(|d| d.declared()) {
        let kind = declaration
            .concept
            .and_then(|concept| channels.ontology.as_ref()?.equipment_class(concept))
            .map(str::to_owned);
        owners
            .entry(declaration.place.clone())
            .or_insert_with(|| kyubi_documents::declared::owner(&declaration.place));
        declared_machines.push((
            declaration
                .place
                .iter()
                .map(|(_, segment)| segment.clone())
                .collect::<Vec<_>>(),
            kind,
        ));
    }
    let limit = kyubi_collector::settings::effective(config)?
        .runtime
        .runtime_input_max_bytes
        .get();
    let declared = channels.context.links();
    let relations =
        kyubi_collector::context_links::read(&kyubi_collector::state::store(config), limit)?
            .into_iter()
            .filter(|link| declared.contains_key(&link.relation))
            .filter_map(|link| {
                Some((
                    owners.get(&link.from)?.clone(),
                    owners.get(&link.to)?.clone(),
                    link.relation,
                ))
            })
            .collect();
    let mut signals: Vec<_> = mappings
        .into_iter()
        .map(|m| {
            let name = m
                .path
                .as_ref()
                .map_or_else(|| m.address.to_string(), |p| p.path.to_string());
            let (machine, leaf) = match name.rsplit_once('/') {
                Some((machine, leaf)) if m.path.is_some() => (machine.to_owned(), leaf.to_owned()),
                _ => (String::new(), name.clone()),
            };
            let machine = m
                .path
                .as_ref()
                .and_then(|p| p.owner.clone())
                .unwrap_or(machine);
            let key = (m.device.to_string(), m.address.to_string());
            Signal {
                name,
                machine,
                leaf,
                publication_path: m.path.as_ref().map(|path| path.topic.clone()),
                device: key.0.clone(),
                address: key.1.clone(),
                encoding: encodings.get(&key).cloned(),
                unit: m.uom.as_ref().map(ToString::to_string),
                ucum: m.uom_ucum.clone(),
                low: m.range.as_ref().map(|r| r.min()),
                high: m.range.as_ref().map(|r| r.max()),
                measure: m.measure.clone(),
                measure_label: None,
                range: false,
                xid: String::new(),
                key: String::new(),
            }
        })
        .collect();
    let mut outputs = None;
    let mut output_points = Vec::new();
    let mut made_from = None;
    if let Some(output) = output {
        let answered = output_layout::roles(config, channels.installed, output, &signals)?;
        let language = answered.language;
        outputs = Some(answered.answer.names);
        output_points = answered
            .answer
            .points
            .into_iter()
            .map(|p| {
                let mut point = p.read;
                point.insert("source_device".into(), p.device);
                point.insert("source_address".into(), p.address);
                point
            })
            .collect();
        let m = answered.made_from;
        made_from = Some(std::collections::BTreeMap::from([
            ("map".to_owned(), m.map),
            ("settings".to_owned(), m.settings),
            ("mapping".to_owned(), m.mapping),
            ("package".to_owned(), m.package),
        ]));
        if let Some(dictionary) = &mut channels.ontology {
            let budget = kyubi_collector::settings::effective(config)?
                .runtime
                .operations_max_bytes;
            for word in kyubi_collector::site_language::apply_words(
                dictionary,
                &kyubi_collector::state::dir(config),
                budget,
            )
            .map_err(|e| anyhow::anyhow!("{e}"))?
            {
                eprintln!("site word not taken: {word}");
            }
            let policy = kyubi_collector::site_language::LabelPolicy::for_config(config, budget)?;
            for signal in &mut signals {
                signal.measure_label = signal
                    .measure
                    .as_deref()
                    .and_then(|alias| policy.measure(dictionary, alias, language.as_deref()));
            }
        }
    }
    let parents = channels
        .ontology
        .as_ref()
        .into_iter()
        .flat_map(|d| d.ontology.classes())
        .filter_map(|c| Some((c.name.clone(), c.parent.clone()?)))
        .collect();
    let mut views = Views::new(
        Site {
            id: edge.clone(),
            name: edge,
        },
        signals,
        Vec::new(),
    )
    .with_kinds(&kinds)
    .with_declared(declared_machines)
    .with_relations(relations)
    .with_parents(parents);
    views.outputs = outputs;
    views.output_points = output_points;
    views.made_from = made_from;
    for edge in &mut views.relations {
        if let Some(link) = declared.get(&edge.kind) {
            edge.forward = Some(link.forward.clone());
            edge.back = Some(link.back.clone());
        }
    }
    let names_path = config.with_file_name("display-names.json");
    match kyubi_fs::read_bounded(
        &names_path,
        std::num::NonZeroUsize::new(limit).context("zero input limit")?,
    ) {
        Ok(bytes) => {
            views.display_names = serde_json::from_slice(&bytes)
                .with_context(|| format!("invalid display names in {}", names_path.display()))?;
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(error).with_context(|| format!("cannot read {}", names_path.display()));
        }
    }
    views.representation_folder = channels
        .ontology
        .as_ref()
        .and_then(|d| d.representation_folder.clone());
    views.meanings = channels
        .ontology
        .as_ref()
        .into_iter()
        .flat_map(|d| d.ontology.properties())
        .filter_map(|p| Some((p.name.clone(), p.semantic_role.clone()?)))
        .collect();
    if let Some(documents) = &documents {
        drawing_positions::project(documents, &mut views);
    }
    Ok(views)
}

/// Write `pack`'s set for the site at `config` into `out` (a new folder).
///
/// # Errors
/// No packs, the pack refused, the model unreadable, or `out` exists.
pub fn write_set(config: &Path, folder: &Path, pack: &str, out: &Path) -> anyhow::Result<usize> {
    write_selected_set(config, folder, pack, out, None)
}

fn write_selected_set(
    config: &Path,
    folder: &Path,
    pack: &str,
    out: &Path,
    output: Option<&str>,
) -> anyhow::Result<usize> {
    let model = views_for_output(config, output)?;
    write_model_set(&model, folder, pack, out)
}

/// Write `pack`'s set from `model` (the views of one site, with the selected output's answer when
/// the pack reads an output) into the new folder `out`.
///
/// # Errors
/// `out` exists, the pack or the model is refused, or a file cannot be written.
pub fn write_model_set(
    model: &Views,
    folder: &Path,
    pack: &str,
    out: &Path,
) -> anyhow::Result<usize> {
    ensure!(
        !out.exists(),
        "{} exists already; give a new folder",
        out.display()
    );
    let (pack, limits) = load(folder, pack)?;
    // Read from the confirmed files, not at a log position: 0 until the engine reads the model
    // on the bus (generator-engine step 5), where the set is sealed with its position.
    let (set, files) = pack.generate(model, 0, limits)?;
    std::fs::create_dir_all(out).with_context(|| format!("cannot make {}", out.display()))?;
    for (path, bytes) in &files {
        let target = out.join(path);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        kyubi_fs::save(&target, bytes)
            .with_context(|| format!("cannot write {}", target.display()))?;
    }
    // Every set made from an output says what it was made from (map, settings, mapping and
    // package digests): a screen made from an older map is told apart from a current one.
    let manifest = serde_json::json!({
        "pack": set.pack, "pack_version": set.pack_version, "site": set.site,
        "made_from": model.made_from,
        "files": set.files.iter().map(|f| serde_json::json!({
            "path": f.path, "sha256": f.sha256.to_string(), "bytes": f.bytes,
        })).collect::<Vec<_>>(),
    });
    kyubi_fs::save(
        &out.join("generated-set.json"),
        serde_json::to_string_pretty(&manifest)?.as_bytes(),
    )?;
    Ok(files.len())
}

fn run(context: &Context, command: Command) -> anyhow::Result<()> {
    match command {
        Command::Generate(GenerateCommand::Set {
            pack,
            out,
            packs,
            output,
        }) => {
            let written = write_selected_set(
                &context.config,
                &folder(packs)?,
                &pack,
                &out,
                output.as_deref(),
            )?;
            println!(
                "{written} files written to {}, with generated-set.json (each file's SHA-256).",
                out.display()
            );
            Ok(())
        }
        Command::Generate(GenerateCommand::Import { pack, file, packs }) => {
            let (pack, limits) = load(&folder(packs)?, &pack)?;
            let bytes = kyubi_fs::read_bounded(
                &file,
                std::num::NonZeroUsize::new(limits.file_bytes)
                    .ok_or_else(|| anyhow!("file_bytes is 0"))?,
            )
            .with_context(|| format!("cannot read {}", file.display()))?;
            let evidence = pack.import(&bytes, limits)?;
            for e in &evidence {
                println!("{}\t{}\t{}\t{}", e.kind, e.subject, e.value, e.place);
            }
            eprintln!(
                "{} pieces of evidence from {}: proposals for a person to confirm; the model is unchanged.",
                evidence.len(),
                file.display()
            );
            Ok(())
        }
    }
}
