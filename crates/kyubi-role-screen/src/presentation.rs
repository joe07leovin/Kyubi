//! A package's picture and tags for the screens: the card file it names in its manifest's
//! `data` map (`card`, usually `card.toml`), listed in its inventory, so it is hashed, reviewed and
//! installed with the package. Read through the same pinned read as every runtime document and
//! checked here; anything unsafe or too large is dropped with a logged reason, never shown and
//! never an error for the screen.
use kyubi_adapter_contract::adapter::InstalledAdapter;
use kyubi_engine_api as api;
use std::{
    collections::HashMap,
    num::NonZeroUsize,
    path::{Path, PathBuf},
    sync::Mutex,
};

/// The `data` key a package names its card file under (its picture and tags).
pub(crate) const KEY: &str = "card";

/// The bounds a presentation must keep (screens settings).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    pub bytes: NonZeroUsize,
    pub paths: NonZeroUsize,
    pub path_bytes: NonZeroUsize,
    pub tags: NonZeroUsize,
    pub tag_chars: NonZeroUsize,
}

/// Which way a package's data moves, as its card says (never derived from its group or tags):
/// read in, sent out, both, or neither (a scanner).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum Direction {
    In,
    Out,
    Both,
    Other,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default)]
    icon: Vec<String>,
    #[serde(default)]
    tags: Vec<String>,
    /// The group the catalogue files the package under (Machines, Business): one short phrase.
    #[serde(default)]
    group: Option<String>,
    /// Which way the package moves data; read by the installer, not shown here. A value that is
    /// not `in`, `out`, `both` or `other` makes the card unreadable.
    #[serde(default, rename = "direction")]
    _direction: Option<Direction>,
    /// The package's name as people say it ("MQTT"); the cards show it, ids only in details.
    #[serde(default)]
    title: Option<String>,
    /// One plain line about the package (the first run's cards).
    #[serde(default)]
    description: Option<String>,
    /// The install profiles (packaging roles) the first run ticks it for.
    #[serde(default)]
    suggested_for: Vec<String>,
    /// How the release packages the connector (tools/package_adapters.py); not shown.
    #[serde(default, rename = "packages")]
    _packages: Option<toml::Value>,
    /// The generic package a vendor profile ships in; not shown.
    #[serde(default, rename = "profile")]
    _profile: Option<toml::Value>,
    /// The edge schema the package maps to by default (docs/designs/output-mapping.md); read
    /// by the output mapping, not shown here.
    #[serde(default, rename = "edge_schema")]
    _edge_schema: Option<String>,
    /// What an output can carry; read by the output mapping, not shown here.
    #[serde(default, rename = "target")]
    _target: Option<toml::Value>,
}

/// Path data only: the SVG path command letters, digits, sign, dot, comma, space and exponent.
/// No markup, no URL, no reference can be spelled with these.
fn safe_path(d: &str) -> bool {
    !d.trim().is_empty()
        && d.bytes().all(|b| {
            b.is_ascii_digit() || b" .,-+eE".contains(&b) || b"MmLlHhVvCcSsQqTtAaZz".contains(&b)
        })
}

/// A short word: letters, digits, space, hyphen and slash; no control or markup characters.
fn safe_tag(tag: &str, chars: usize) -> bool {
    let count = tag.chars().count();
    count > 0
        && count <= chars
        && tag.trim() == tag
        && tag
            .chars()
            .all(|c| c.is_alphanumeric() || c == ' ' || c == '-' || c == '/')
}

/// Check a card file's text; `Err` names why it is dropped.
pub(crate) fn check(text: &str, limits: Limits) -> Result<api::Presentation, &'static str> {
    if text.len() > limits.bytes.get() {
        return Err("larger than card_bytes");
    }
    let file: File = toml::from_str(text).map_err(|_| "not a card file")?;
    checked(file.icon, file.tags, file.group, limits)
}

/// Check a picture and tags given as parts (a template's card); `Err` names why it is dropped.
pub(crate) fn checked(
    icon: Vec<String>,
    tags: Vec<String>,
    group: Option<String>,
    limits: Limits,
) -> Result<api::Presentation, &'static str> {
    let file = File {
        icon,
        tags,
        group,
        _direction: None,
        title: None,
        description: None,
        suggested_for: Vec::new(),
        _packages: None,
        _profile: None,
        _edge_schema: None,
        _target: None,
    };
    if file.icon.len() > limits.paths.get() {
        return Err("more icon paths than icon_paths");
    }
    if file
        .icon
        .iter()
        .any(|d| d.len() > limits.path_bytes.get() || !safe_path(d))
    {
        return Err("an icon path is not plain path data or is too long");
    }
    if file.tags.len() > limits.tags.get() {
        return Err("more tags than tags");
    }
    if file
        .tags
        .iter()
        .any(|t| !safe_tag(t, limits.tag_chars.get()))
    {
        return Err("a tag is not a short plain word");
    }
    if file
        .group
        .as_deref()
        .is_some_and(|g| !safe_tag(g, limits.tag_chars.get()))
    {
        return Err("the group is not a short plain phrase");
    }
    Ok(api::Presentation {
        icon: file.icon,
        tags: file.tags,
        group: file.group,
    })
}

/// What the first run shows of a package that came with the program: its checked picture and
/// tags, its one-line description and the profiles it is ticked for.
pub(crate) struct Offer {
    pub presentation: api::Presentation,
    pub title: String,
    pub description: String,
    pub suggested_for: Vec<String>,
}

/// One plain line: no control characters, at most `chars`.
fn safe_line(text: &str, chars: usize) -> bool {
    text.chars().count() <= chars && !text.chars().any(char::is_control)
}

/// Check a card file's text for the first run's offer; `Err` names why it is dropped.
pub(crate) fn offer(
    text: &str,
    limits: Limits,
    description_chars: NonZeroUsize,
) -> Result<Offer, &'static str> {
    if text.len() > limits.bytes.get() {
        return Err("larger than card_bytes");
    }
    let file: File = toml::from_str(text).map_err(|_| "not a card file")?;
    let description = file.description.unwrap_or_default();
    if !safe_line(&description, description_chars.get()) {
        return Err("the description is not one plain line within description_chars");
    }
    let title = file.title.unwrap_or_default();
    if !safe_line(&title, description_chars.get()) {
        return Err("the title is not one plain line within description_chars");
    }
    if file.suggested_for.iter().any(|p| {
        p.is_empty()
            || !p
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    }) {
        return Err("suggested_for names something that is not a profile");
    }
    let suggested_for = file.suggested_for;
    Ok(Offer {
        presentation: checked(file.icon, file.tags, file.group, limits)?,
        title,
        description,
        suggested_for,
    })
}

/// The card of a package folder that came with the program (not installed yet), read through
/// its pinned inventory entry like an installed one.
pub(crate) fn offer_in_folder(
    package: &InstalledAdapter,
    folder: &Path,
    limits: Limits,
    description_chars: NonZeroUsize,
) -> Option<Offer> {
    let path = package.manifest.data.get(KEY)?;
    let file = package.manifest.files.iter().find(|f| &f.path == path)?;
    let bytes = usize::try_from(file.bytes).ok()?;
    let read = if bytes > limits.bytes.get() {
        Err("larger than card_bytes")
    } else {
        kyubi_fs::PinnedText {
            path: folder.join(path),
            sha256: file.sha256.clone(),
            bytes: NonZeroUsize::new(bytes)?,
        }
        .read()
        .map_err(|_| "cannot be read as shipped")
        .and_then(|text| offer(&text, limits, description_chars))
    };
    read.map_err(|why| {
        tracing::warn!(package = %package.manifest.id, "the package's card is not shown: {why}");
    })
    .ok()
}

/// The package folder: the entry artifact's path without its own relative path.
fn root(package: &InstalledAdapter, artifact: &Path) -> PathBuf {
    let mut root = artifact.to_owned();
    for _ in Path::new(package.manifest.entry.artifact()).components() {
        root.pop();
    }
    root
}

/// One installed package's card text as installed (pinned by its digest), if it names one;
/// bounded by `limit` bytes. For the output's mapping contract (its `[target]`).
pub(crate) fn card_text(
    package: &InstalledAdapter,
    artifact: &Path,
    limit: usize,
) -> Option<String> {
    let path = package.manifest.data.get(KEY)?;
    let file = package.manifest.files.iter().find(|f| &f.path == path)?;
    let bytes = usize::try_from(file.bytes).ok().filter(|b| *b <= limit)?;
    kyubi_fs::PinnedText {
        path: root(package, artifact).join(path),
        sha256: file.sha256.clone(),
        bytes: NonZeroUsize::new(bytes)?,
    }
    .read()
    .ok()
}

/// Read and check one installed package's card, if it names one.
fn read(package: &InstalledAdapter, artifact: &Path, limits: Limits) -> Option<api::Presentation> {
    let path = package.manifest.data.get(KEY)?;
    let file = package.manifest.files.iter().find(|f| &f.path == path)?;
    let bytes = usize::try_from(file.bytes).ok()?;
    if bytes > limits.bytes.get() {
        tracing::warn!(
            package = %package.manifest.id,
            "the package's presentation is not shown: larger than card_bytes"
        );
        return None;
    }
    let pinned = kyubi_fs::PinnedText {
        path: root(package, artifact).join(path),
        sha256: file.sha256.clone(),
        bytes: NonZeroUsize::new(bytes)?,
    };
    let checked = pinned
        .read()
        .map_err(|_| "cannot be read as installed")
        .and_then(|text| check(&text, limits));
    match checked {
        Ok(presentation) => Some(presentation),
        Err(why) => {
            tracing::warn!(package = %package.manifest.id, "the package's presentation is not shown: {why}");
            None
        }
    }
}

/// Presentations by package digest: a digest names immutable bytes, so each is read once.
#[derive(Default)]
pub(crate) struct Cache {
    by_digest: Mutex<HashMap<String, Option<api::Presentation>>>,
}

impl Cache {
    pub(crate) fn get(
        &self,
        package: &InstalledAdapter,
        artifact: &Path,
        limits: Limits,
    ) -> Option<api::Presentation> {
        let mut known = self
            .by_digest
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        known
            .entry(package.digest.clone())
            .or_insert_with(|| read(package, artifact, limits))
            .clone()
    }
}

/// Every installed package's checked presentation, by digest. A store that cannot be listed
/// shows no pictures (logged); it never fails the screen.
pub(crate) fn all(
    config: &Path,
    packages: kyubi_adapter_contract::adapter::PackageLimits,
    cache: &Cache,
    limits: Limits,
) -> HashMap<String, api::Presentation> {
    let listed = kyubi_config::packages::DirectoryPackages::in_state(
        &kyubi_collector::state::dir(config),
        packages,
    )
    .and_then(|repository| repository.artifacts());
    match listed {
        Ok(listed) => listed
            .iter()
            .filter_map(|(package, artifact)| {
                cache
                    .get(package, artifact, limits)
                    .map(|shown| (package.digest.clone(), shown))
            })
            .collect(),
        Err(e) => {
            tracing::warn!("package pictures are not shown: {e}");
            HashMap::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits() -> Limits {
        let n = |v| NonZeroUsize::new(v).unwrap_or(NonZeroUsize::MIN);
        Limits {
            bytes: n(4096),
            paths: n(8),
            path_bytes: n(1024),
            tags: n(6),
            tag_chars: n(24),
        }
    }

    #[test]
    fn a_plain_icon_and_tags_pass() {
        let shown = check(
            "icon = [\"M3 3.5h10v9H3z\", \"m5 6 4 0\"]\ntags = [\"Plant\", \"Poll\"]\n",
            limits(),
        );
        assert_eq!(
            shown,
            Ok(api::Presentation {
                icon: vec!["M3 3.5h10v9H3z".into(), "m5 6 4 0".into()],
                tags: vec!["Plant".into(), "Poll".into()],
                group: None,
            })
        );
    }

    #[test]
    fn a_group_is_its_own_field_and_not_a_tag() {
        let shown = check("tags = [\"Poll\"]\ngroup = \"Plant systems\"\n", limits()).unwrap();
        assert_eq!(shown.group.as_deref(), Some("Plant systems"));
        assert_eq!(shown.tags, vec!["Poll".to_owned()]);
        for bad in [
            "group = \"<b>Plant</b>\"",
            "group = \"a-group-that-is-far-too-long-to-show\"",
            "group = \"\"",
            "group = 1",
        ] {
            assert!(check(bad, limits()).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_direction_is_one_of_four_words_and_is_not_shown() {
        for word in ["in", "out", "both", "other"] {
            let shown = check(
                &format!(
                    "tags = [\"Poll\"]
direction = \"{word}\"
"
                ),
                limits(),
            );
            assert_eq!(shown.unwrap().tags, vec!["Poll".to_owned()], "{word}");
        }
    }

    #[test]
    fn hostile_cards_are_dropped_with_a_reason() {
        let cases = [
            (
                "icon = [\"M0 0\\\"/><script>alert(1)</script>\"]",
                "plain path data",
            ),
            ("icon = [\"url(https://example.com/x)\"]", "plain path data"),
            ("icon = [\"M0 0 L 1 1 #x\"]", "plain path data"),
            ("icon = [\"\"]", "plain path data"),
            ("tags = [\"<b>Plant</b>\"]", "short plain word"),
            (
                "tags = [\"a-tag-that-is-far-too-long-to-show\"]",
                "short plain word",
            ),
            (
                "tags = [\"a\", \"b\", \"c\", \"d\", \"e\", \"f\", \"g\"]",
                "more tags",
            ),
            ("colour = \"red\"", "not a card file"),
            ("direction = \"sideways\"", "not a card file"),
            ("direction = 1", "not a card file"),
            ("icon = \"M0 0\"", "not a card file"),
        ];
        for (text, why) in cases {
            let refused = check(text, limits()).expect_err(text);
            assert!(refused.contains(why), "{text}: {refused}");
        }
        let many = format!("icon = [{}]", ["\"M0 0\""; 9].join(","));
        assert!(check(&many, limits()).is_err());
        let long = format!("icon = [\"M{}\"]", " 1".repeat(600));
        assert!(check(&long, limits()).is_err());
        let large = format!("tags = []\n#{}", "x".repeat(5000));
        assert_eq!(check(&large, limits()), Err("larger than card_bytes"));
    }

    #[test]
    fn every_shipped_card_passes_the_checks() {
        let connectors = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../connectors");
        let mut seen = 0;
        for entry in std::fs::read_dir(connectors).unwrap() {
            let card = entry.unwrap().path().join("card.toml");
            if card.is_file() {
                let text = std::fs::read_to_string(&card).unwrap();
                let shown = check(&text, limits())
                    .unwrap_or_else(|why| panic!("{}: {why}", card.display()));
                assert!(
                    !shown.icon.is_empty() && !shown.tags.is_empty(),
                    "{}",
                    card.display()
                );
                let table: toml::Table = toml::from_str(&text).unwrap();
                assert!(
                    table
                        .get("direction")
                        .and_then(toml::Value::as_str)
                        .is_some_and(|d| ["in", "out", "both", "other"].contains(&d)),
                    "{} names no direction",
                    card.display()
                );
                seen += 1;
            }
        }
        assert!(seen > 0, "no shipped card found");
    }
}
