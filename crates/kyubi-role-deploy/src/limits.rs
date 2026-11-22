//! The deploy role's limits: `deploy/limits.toml` beside the packs (shipped with today's values;
//! the program uses the same values when the file is absent). Read once per process.

use serde::Deserialize;
use std::sync::OnceLock;

/// Bounds of a deploy plan, its packs and their templates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Limits {
    /// Deepest nesting of template blocks.
    pub template_depth: usize,
    /// Largest file a pack or starter reads or renders, in bytes.
    pub file_bytes: usize,
    /// Most files one pack or starter renders.
    pub files: usize,
    /// Longest name in a plan (site, source, output, machine kind), in characters.
    pub name_chars: usize,
    /// Most sources, outputs and machine kinds in one plan.
    pub items: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            template_depth: 16,
            file_bytes: 4 << 20,
            files: 256,
            name_chars: 63,
            items: 10_000,
        }
    }
}

/// The limits in force: the deploy folder's `limits.toml`, else the defaults. A file that is not
/// valid is said and the defaults hold.
pub fn get() -> &'static Limits {
    static LIMITS: OnceLock<Limits> = OnceLock::new();
    LIMITS.get_or_init(|| {
        let Ok(folder) = kyubi_collector::deploy_folder::packs_folder(None) else {
            return Limits::default();
        };
        let path = folder.join("limits.toml");
        match std::fs::read_to_string(&path) {
            Ok(text) => toml::from_str(&text).unwrap_or_else(|e| {
                tracing::warn!(
                    "{} is not valid, the shipped limits hold: {e}",
                    path.display()
                );
                Limits::default()
            }),
            Err(_) => Limits::default(),
        }
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_shipped_file_equals_the_defaults() {
        let shipped: super::Limits =
            toml::from_str(include_str!("../../../deploy/limits.toml")).expect("valid");
        assert_eq!(shipped, super::Limits::default());
    }
}
