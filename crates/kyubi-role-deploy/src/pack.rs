//! Template packs and starter packs: folders of data. A pack (`pack.toml`) names the files it
//! renders; a starter (`starter.toml`) adds one service to the bundle (its image pinned by
//! digest, its licence, its health check, the port it serves) and the files that configure it.
//! Nothing here knows a target, a tool or a starter by name.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context as _, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::plan::{Plan, is_identifier};
use kyubi_templates::{Bounds, Template};

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileSpec {
    /// The template, a file in the pack's folder.
    pub template: String,
    /// Where it goes in the bundle; may hold placeholders when `each` is set.
    pub out: String,
    /// `"<list> as <name>"`: one file per item.
    pub each: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pack {
    pub name: String,
    pub version: String,
    pub licence: String,
    /// What the pack is for, as its makers say it.
    #[allow(dead_code)]
    pub description: String,
    #[serde(rename = "file")]
    pub files: Vec<FileSpec>,
}

/// What a starter brings: one service, said in neutral words the pack's templates write out.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Starter {
    pub name: String,
    pub title: String,
    pub image: String,
    /// `sha256:` and 64 hex characters: the image is pinned, never a moving tag.
    pub digest: String,
    pub licence: String,
    /// The port the service serves on.
    pub port: u16,
    /// Whether people on the site reach that port; otherwise only this box does (127.0.0.1).
    #[serde(default)]
    pub publish: bool,
    /// The health check: a program and its arguments, run inside the service.
    pub health: Vec<String>,
    /// Where its data lives inside the service (a volume).
    pub data: String,
    /// Settings handed to the service, by name; values are plain text or secret references.
    #[serde(default)]
    pub environment: BTreeMap<String, String>,
    /// Bundle files (under starters/<name>/) mounted into the service: bundle path -> path inside.
    #[serde(default)]
    pub mounts: BTreeMap<String, String>,
    /// Secrets the service reads from files the site provides (never in the bundle), by name.
    #[serde(default)]
    pub secrets: Vec<String>,
    /// When set, Kyubi sends to this service: the package that sends, and its settings.
    pub kyubi_output: Option<KyubiOutput>,
    #[serde(default, rename = "file", skip_serializing)]
    pub files: Vec<FileSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KyubiOutput {
    pub adapter: String,
    pub settings: BTreeMap<String, String>,
}

/// A pack's own file, `name.yaml` (strict YAML) when there is one, else `name.toml`: the same
/// model through the one strict loader.
fn read_pack_file<T: for<'de> Deserialize<'de>>(folder: &Path, name: &str) -> anyhow::Result<T> {
    let yaml = folder.join(format!("{name}.yaml"));
    read_toml(&if yaml.is_file() {
        yaml
    } else {
        folder.join(format!("{name}.toml"))
    })
}

fn read_toml<T: for<'de> Deserialize<'de>>(path: &Path) -> anyhow::Result<T> {
    let bytes = kyubi_fs::read_bounded(
        path,
        std::num::NonZeroUsize::new(crate::limits::get().file_bytes).context("a literal cap")?,
    )
    .with_context(|| format!("cannot read {}", path.display()))?;
    let format = kyubi_strict::Format::of(path).unwrap_or(kyubi_strict::Format::Toml);
    kyubi_strict::load(
        std::str::from_utf8(&bytes)?,
        format,
        kyubi_strict::Limits::shipped(),
    )
    .map_err(|e| anyhow::anyhow!("{} is not valid: {e}", path.display()))
}

impl Pack {
    pub fn load(folder: &Path) -> anyhow::Result<Self> {
        let pack: Self = read_pack_file(folder, "pack")?;
        ensure!(
            is_identifier(&pack.name),
            "pack name {:?} is not an identifier",
            pack.name
        );
        ensure!(
            pack.files.len() <= crate::limits::get().files,
            "pack {} renders more than {} files",
            pack.name,
            crate::limits::get().files
        );
        Ok(pack)
    }
}

impl Starter {
    pub fn load(folder: &Path) -> anyhow::Result<Self> {
        let s: Self = read_pack_file(folder, "starter")?;
        ensure!(
            is_identifier(&s.name),
            "starter name {:?} is not an identifier",
            s.name
        );
        let digest = s.digest.strip_prefix("sha256:").unwrap_or_default();
        ensure!(
            digest.len() == 64
                && digest
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
            "starter {}: the image must be pinned by a sha256 digest",
            s.name
        );
        ensure!(
            !s.image.contains('@') && !s.image.contains(char::is_whitespace),
            "starter {}: the image name holds no digest or space",
            s.name
        );
        ensure!(
            !s.licence.trim().is_empty(),
            "starter {}: its licence must be recorded",
            s.name
        );
        ensure!(
            !s.health.is_empty(),
            "starter {}: it needs a health check",
            s.name
        );
        ensure!(
            s.files.len() <= crate::limits::get().files,
            "starter {} renders more than {} files",
            s.name,
            crate::limits::get().files
        );
        for secret in &s.secrets {
            ensure!(
                is_identifier(secret),
                "starter {}: secret {secret:?} is not a name",
                s.name
            );
        }
        for key in s.environment.keys() {
            ensure!(
                key.bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
                    && !key.is_empty(),
                "starter {}: setting {key:?} is not a NAME",
                s.name
            );
        }
        for (from, to) in &s.mounts {
            relative(from).with_context(|| format!("starter {}", s.name))?;
            ensure!(
                to.starts_with('/') && !to.contains("..") && !to.contains(char::is_control),
                "starter {}: mount target {to:?}",
                s.name
            );
        }
        Ok(s)
    }
}

/// A path inside the bundle: relative, no `..`, no root, plain names only.
fn relative(text: &str) -> anyhow::Result<PathBuf> {
    let path = Path::new(text);
    ensure!(
        !text.is_empty() && text.len() <= 255,
        "bundle path {text:?} is empty or too long"
    );
    for part in path.components() {
        match part {
            Component::Normal(name) => {
                let name = name.to_str().unwrap_or_default();
                ensure!(
                    name.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
                        && !name.starts_with('.'),
                    "bundle path {text:?} holds {name:?}"
                );
            }
            _ => bail!("bundle path {text:?} leaves the bundle"),
        }
    }
    Ok(path.to_path_buf())
}

/// The context templates see: the plan, and the chosen starters.
pub fn context(plan: &Plan, starters: &[Starter]) -> anyhow::Result<Value> {
    let mut value = serde_json::to_value(plan)?;
    // Each starter as the templates need it: its image pinned by digest, its volumes (its data,
    // then its bundle files, read only), its secrets as files the site provides.
    value["starters"] = Value::Array(
        starters
            .iter()
            .map(|s| {
                let mut v = serde_json::to_value(s)?;
                v["pinned"] = Value::String(format!("{}@{}", s.image, s.digest));
                // Not published: reached on this box only (by a Kyubi installed here).
                v["local"] = Value::Bool(!s.publish);
                let mut volumes = vec![format!("{}-data:{}", s.name, s.data)];
                volumes.extend(
                    s.mounts
                        .iter()
                        .map(|(from, to)| format!("../starters/{}/{from}:{to}:ro", s.name)),
                );
                v["volumes"] = serde_json::to_value(volumes)?;
                Ok(v)
            })
            .collect::<anyhow::Result<_>>()?,
    );
    // Kyubi's outputs as the stack adds them: each starter it sends to.
    value["kyubi_outputs"] = Value::Array(
        starters
            .iter()
            .filter_map(|s| {
                s.kyubi_output
                    .as_ref()
                    .map(|o| {
                        // As a list too, for languages whose tables are written key by key.
                        let pairs: Vec<Value> = o
                            .settings
                            .iter()
                            .map(|(k, v)| json!({"key": k, "value": v}))
                            .collect();
                        json!({"name": s.name, "adapter": o.adapter, "settings": o.settings, "pairs": pairs})
                    })
            })
            .collect(),
    );
    value["has_starters"] = Value::Bool(!starters.is_empty());
    // Every secret the starters read, once each (two starters may share one).
    let shared: std::collections::BTreeSet<&String> =
        starters.iter().flat_map(|s| &s.secrets).collect();
    value["starter_secrets"] = serde_json::to_value(shared)?;
    // Every secret the sources and outputs refer to, by name as a secret store knows it
    // (lower-case letters, digits and hyphens): never a value.
    let names: std::collections::BTreeSet<String> = plan
        .sources
        .iter()
        .chain(&plan.outputs)
        .flat_map(|e| e.secrets.iter())
        .filter_map(|r| r.strip_prefix("secret://"))
        .map(|n| n.replace('_', "-"))
        .collect();
    value["secret_names"] = serde_json::to_value(names)?;
    Ok(value)
}

/// Render the files of one pack or starter into `files` (bundle path -> bytes).
pub fn render_files(
    folder: &Path,
    specs: &[FileSpec],
    prefix: &Path,
    context: &Value,
    files: &mut BTreeMap<PathBuf, String>,
) -> anyhow::Result<()> {
    for spec in specs {
        let template_path = folder.join(
            relative(&spec.template).with_context(|| format!("template {:?}", spec.template))?,
        );
        let text = String::from_utf8(
            kyubi_fs::read_bounded(
                &template_path,
                std::num::NonZeroUsize::new(crate::limits::get().file_bytes)
                    .context("a literal cap")?,
            )
            .with_context(|| format!("cannot read {}", template_path.display()))?,
        )?;
        let limits = crate::limits::get();
        let bounds = Bounds {
            depth: limits.template_depth,
            name_chars: limits.name_chars,
        };
        let template = Template::parse(&spec.template, &text, bounds)?;
        let out = Template::parse(&format!("{} (out)", spec.template), &spec.out, bounds)?;
        let mut items = vec![None];
        if let Some(each) = &spec.each {
            let words: Vec<&str> = each.split_whitespace().collect();
            let [list, "as", name] = words.as_slice() else {
                bail!("each {each:?} is not `<list> as <name>`")
            };
            ensure!(
                is_identifier(name) && !name.contains('-'),
                "each {each:?}: `{name}` is not a loop name"
            );
            let found = context
                .get(*list)
                .and_then(Value::as_array)
                .with_context(|| format!("each {each:?}: `{list}` is not a list"))?;
            items = found
                .iter()
                .map(|item| Some(((*name).to_owned(), item.clone())))
                .collect();
        }
        for item in items {
            let mut scoped = context.clone();
            if let Some((name, value)) = item {
                scoped[name] = value;
            }
            let path = prefix.join(relative(&out.render(&scoped, 255)?)?);
            ensure!(
                files.len() < crate::limits::get().files * 64,
                "the bundle holds too many files"
            );
            let body = template.render(&scoped, crate::limits::get().file_bytes)?;
            ensure!(
                files.insert(path.clone(), body).is_none(),
                "two files would be written to {}",
                path.display()
            );
        }
    }
    Ok(())
}

/// Text shaped like a secret value, never a reference: private keys and inline passwords.
pub fn secret_shaped(text: &str) -> Option<&'static str> {
    if text.contains("-----BEGIN") && text.contains("PRIVATE KEY") {
        return Some("a private key");
    }
    for line in text.lines() {
        let lower = line.to_ascii_lowercase();
        for key in ["password", "passwd", "secret", "token", "api_key", "apikey"] {
            if let Some(at) = lower.find(key) {
                let after = &line[at + key.len()..];
                let word_end = after
                    .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                    .unwrap_or(after.len());
                // A key naming references or a file (secretRefs, PASSWORD_FILE) holds no value.
                let word = after[..word_end].to_ascii_lowercase();
                if after.starts_with("://")
                    || word.ends_with("refs")
                    || word.ends_with("ref")
                    || word.ends_with("file")
                {
                    continue;
                }
                let rest = after.trim_start_matches(|c: char| {
                    c == '"' || c == '\'' || c.is_alphanumeric() || c == '_'
                });
                if let Some(value) = rest.trim_start().strip_prefix([':', '=']) {
                    let value = value
                        .trim()
                        .trim_matches(|c| c == '"' || c == '\'' || c == ',');
                    // A list or table opens here; its items are lines of their own.
                    if !value.is_empty()
                        && !value.starts_with(['[', '{'])
                        && !value.starts_with("secret://")
                        && !value.starts_with("${")
                        && !value.starts_with("$__file{")
                        && !value.starts_with("{{")
                        && !value.starts_with('/')
                    {
                        return Some("an inline password or token");
                    }
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod strict_tests {
    #![allow(clippy::unwrap_used, reason = "a test fails loudly")]
    use super::*;

    fn as_yaml(from: &Path, name: &str, into: &Path) {
        std::fs::create_dir_all(into).unwrap();
        for entry in std::fs::read_dir(from).unwrap() {
            let path = entry.unwrap().path();
            if path
                .file_name()
                .is_some_and(|n| n == std::ffi::OsStr::new(&format!("{name}.toml")))
            {
                let text = std::fs::read_to_string(&path).unwrap();
                let node = kyubi_strict::parse(
                    &text,
                    kyubi_strict::Format::Toml,
                    kyubi_strict::Limits::shipped(),
                )
                .unwrap();
                std::fs::write(
                    into.join(format!("{name}.yaml")),
                    kyubi_strict::to_yaml(&node),
                )
                .unwrap();
            } else if path.is_file() {
                std::fs::copy(&path, into.join(path.file_name().unwrap())).unwrap();
            }
        }
    }

    #[test]
    fn every_shipped_pack_and_starter_reads_the_same_from_toml_and_from_strict_yaml() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../deploy");
        let scratch =
            std::env::temp_dir().join(format!("kyubi-deploy-strict-{}", std::process::id()));
        for entry in std::fs::read_dir(root.join("packs")).unwrap() {
            let folder = entry.unwrap().path();
            let copy = scratch.join(folder.file_name().unwrap());
            as_yaml(&folder, "pack", &copy);
            assert_eq!(
                format!("{:?}", Pack::load(&folder).unwrap()),
                format!("{:?}", Pack::load(&copy).unwrap()),
                "{}",
                folder.display()
            );
        }
        for entry in std::fs::read_dir(root.join("starters")).unwrap() {
            let folder = entry.unwrap().path();
            let copy = scratch.join(format!(
                "starter-{}",
                folder.file_name().unwrap().to_string_lossy()
            ));
            as_yaml(&folder, "starter", &copy);
            assert_eq!(
                format!("{:?}", Starter::load(&folder).unwrap()),
                format!("{:?}", Starter::load(&copy).unwrap()),
                "{}",
                folder.display()
            );
        }
        std::fs::remove_dir_all(&scratch).unwrap();
    }
}
