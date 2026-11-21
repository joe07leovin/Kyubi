//! A bundle: the plan rendered through one template pack and the chosen starters into a new
//! folder, checked for anything shaped like a secret before a file is written. Rendering is
//! all in memory first, so a refused bundle leaves nothing behind.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, bail, ensure};

use crate::pack::{self, Pack, Starter};
use crate::plan::{Endpoint, Plan};

/// The pack used when none is chosen.
const STANDARD: &str = "kyubi-standard";
/// The list of secret files the starters read, in the folder the site puts them in.
const NEEDED: &str = "secrets/needed.txt";
const NEEDED_HEADER: &str = "# Put one file per name below in this folder, holding that secret's value.\n# The values never come from Kyubi and are never part of the bundle.\n";

/// What to render.
#[derive(Debug, Clone)]
pub struct Request {
    /// The plan to render.
    pub plan: Plan,
    /// The folder holding packs/ and starters/.
    pub packs: PathBuf,
    /// A pack folder replacing the shipped one.
    pub pack: Option<PathBuf>,
    /// Starters by folder name under starters/, or as folders.
    pub starters: Vec<String>,
}

/// The folder of packs: the one given, else deploy/ beside the program, else the repository's.
pub fn packs_folder(given: Option<PathBuf>) -> anyhow::Result<PathBuf> {
    if let Some(folder) = given {
        return Ok(folder);
    }
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|p| p.join("deploy")));
    if let Some(folder) = beside.filter(|f| f.join("packs").is_dir()) {
        return Ok(folder);
    }
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../deploy");
    ensure!(
        repository.join("packs").is_dir(),
        "no deploy packs found: put deploy/ beside the program or give --packs"
    );
    Ok(repository)
}

/// Render everything in memory: bundle path -> text.
pub fn render(request: &Request) -> anyhow::Result<BTreeMap<PathBuf, String>> {
    let plan = request.plan.clone().checked()?;
    let pack_folder = request
        .pack
        .clone()
        .unwrap_or_else(|| request.packs.join("packs").join(STANDARD));
    let pack = Pack::load(&pack_folder)?;
    let mut starters = Vec::new();
    let mut folders = Vec::new();
    for name in &request.starters {
        let folder = if crate::plan::is_identifier(name) {
            request.packs.join("starters").join(name)
        } else {
            PathBuf::from(name)
        };
        let starter = Starter::load(&folder)?;
        ensure!(
            !starters.iter().any(|s: &Starter| s.name == starter.name),
            "starter {} is chosen twice",
            starter.name
        );
        folders.push(folder);
        starters.push(starter);
    }
    starters.sort_by(|a, b| a.name.cmp(&b.name));
    folders.sort();
    let context = pack::context(&plan, &starters)?;
    let mut files = BTreeMap::new();
    pack::render_files(
        &pack_folder,
        &pack.files,
        Path::new(""),
        &context,
        &mut files,
    )?;
    for starter in &starters {
        let folder = folders
            .iter()
            .find(|f| Starter::load(f).is_ok_and(|s| s.name == starter.name))
            .context("a starter folder")?;
        pack::render_files(
            folder,
            &starter.files,
            &Path::new("starters").join(&starter.name),
            &context,
            &mut files,
        )?;
    }
    files.insert(
        PathBuf::from("plan.json"),
        format!("{}\n", serde_json::to_string_pretty(&plan)?),
    );
    files.insert(PathBuf::from("BUNDLE.md"), about(&pack, &starters));
    // The secret files the starters read, by name: the site puts each beside this list.
    let needed: std::collections::BTreeSet<&String> =
        starters.iter().flat_map(|s| &s.secrets).collect();
    if !needed.is_empty() {
        let mut list = String::from(NEEDED_HEADER);
        for name in needed {
            list.push_str(name);
            list.push('\n');
        }
        files.insert(PathBuf::from(NEEDED), list);
    }
    for (path, text) in &files {
        if let Some(what) = pack::secret_shaped(text) {
            bail!(
                "{} would hold {what}; a bundle holds secrets only as references (secret://<name>)",
                path.display()
            );
        }
    }
    Ok(files)
}

fn about(pack: &Pack, starters: &[Starter]) -> String {
    let mut text = format!(
        "# Deploy bundle\n\nRendered by Kyubi from plan.json with the pack {} {} ({}).\nSecrets appear only as references (secret://<name>); the site's own secret store fills them.\n",
        pack.name, pack.version, pack.licence
    );
    if !starters.is_empty() {
        text.push_str("\n## Starter stack\n\n| Starter | Image | Licence |\n| --- | --- | --- |\n");
        for s in starters {
            text.push_str(&format!(
                "| {} | {}@{} | {} |\n",
                s.title, s.image, s.digest, s.licence
            ));
        }
    }
    text
}

/// Render and write the bundle into `out`, which must not exist yet. Returns the file count.
pub fn plan_bundle(request: &Request, out: &Path) -> anyhow::Result<usize> {
    let files = render(request)?;
    ensure!(
        !out.exists(),
        "{} exists already; a bundle is written into a new folder",
        out.display()
    );
    for (path, text) in &files {
        let target = out.join(path);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&target, text)
            .with_context(|| format!("cannot write {}", target.display()))?;
    }
    Ok(files.len())
}

/// A plan from this Kyubi's configuration: its edge, its sources and outputs with the host and
/// port their settings name, secrets as references. Machine kinds come from a saved plan
/// (`--model`) until the model's view reaches this role.
pub fn plan_from_config(config: &Path) -> anyhow::Result<Plan> {
    let channels = kyubi_base::workspace::load(config)?;
    let edge = channels.edge_id(None)?.to_string();
    let mut sources = Vec::new();
    let mut outputs = Vec::new();
    if let Ok(candidate) = kyubi_base::connections::exported(config) {
        for c in candidate.connections {
            let values = &c.settings.values;
            let endpoint = values.get("endpoint").cloned().unwrap_or_default();
            let (host, port) = match endpoint.rsplit_once(':') {
                Some((h, p)) if !h.is_empty() => (h.to_owned(), p.parse().unwrap_or(0)),
                _ => (
                    values.get("host").cloned().unwrap_or_default(),
                    values.get("port").and_then(|p| p.parse().ok()).unwrap_or(0),
                ),
            };
            let secrets = values
                .values()
                .filter_map(|v| {
                    v.split_once(':')
                        .filter(|(scheme, _)| matches!(*scheme, "kyubi" | "env"))
                        .map(|(_, name)| format!("secret://{}", name.to_ascii_lowercase()))
                })
                .collect();
            let e = Endpoint {
                name: c.id.clone(),
                adapter: c.adapter.clone(),
                host,
                port,
                secrets,
            };
            if c.resource == kyubi_adapter_contract::adapter::ResourceKind::Sink {
                outputs.push(e)
            } else {
                sources.push(e)
            }
        }
    }
    Plan {
        site: edge.clone(),
        site_id: edge.clone(),
        edge,
        profile: "everything".into(),
        retention_days: 365,
        sources,
        outputs,
        machine_kinds: Vec::new(),
    }
    .checked()
}

/// Start the bundle's Compose file on this box; nothing else is run.
pub fn run_here(bundle: &Path) -> anyhow::Result<()> {
    let compose = bundle.join("compose").join("compose.yaml");
    ensure!(
        compose.is_file(),
        "{} has no compose/compose.yaml",
        bundle.display()
    );
    // Every secret file the stack reads must be there first, or a service starts without it.
    if let Ok(list) = std::fs::read_to_string(bundle.join(NEEDED)) {
        let folder = bundle.join("secrets");
        let missing: Vec<&str> = list
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .filter(|name| !folder.join(name).is_file())
            .collect();
        ensure!(
            missing.is_empty(),
            "put these secret files in {} first: {}",
            folder.display(),
            missing.join(", ")
        );
    }
    for tool in [["docker", "compose"], ["podman", "compose"]] {
        match std::process::Command::new(tool[0])
            .args([tool[1], "-f"])
            .arg(&compose)
            .args(["up", "-d"])
            .status()
        {
            Ok(status) if status.success() => return Ok(()),
            Ok(status) => bail!("{} {} ended with {status}", tool[0], tool[1]),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e).with_context(|| format!("cannot run {}", tool[0])),
        }
    }
    bail!("neither docker compose nor podman compose is installed on this box")
}
