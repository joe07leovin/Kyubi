//! Source-free configuration parsing diagnostics shared by document consumers.
use serde::de::DeserializeOwned;
use std::{io::Read as _, num::NonZeroUsize, path::Path};

/// Capture a regular configuration document under its caller's reviewed byte budget.
/// Metadata admission and a capped read both apply, including if the file grows.
/// This does not select a store, supply defaults or parse the captured content.
pub fn read_bounded(path: &Path, limit: NonZeroUsize) -> std::io::Result<Vec<u8>> {
    // Avoid opening known non-regular inputs (notably blocking FIFOs on Unix).
    // Recheck the opened handle too; callers retain ownership of their input path.
    if !std::fs::metadata(path)?.is_file() {
        return Err(std::io::Error::other(
            "Configuration input must be a regular file",
        ));
    }
    let file = std::fs::File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(std::io::Error::other(
            "Configuration input must be a regular file",
        ));
    }
    let ceiling = limit.get() as u64;
    let overrun = ceiling.checked_add(1).ok_or_else(|| {
        std::io::Error::other("Configuration byte budget exceeds reader representation")
    })?;
    if metadata.len() > ceiling {
        return Err(std::io::Error::other(
            "Configuration input exceeds its byte budget",
        ));
    }
    let mut bytes = Vec::new();
    file.take(overrun).read_to_end(&mut bytes)?;
    if bytes.len() > limit.get() {
        return Err(std::io::Error::other(
            "Configuration input grew beyond its byte budget",
        ));
    }
    Ok(bytes)
}

/// Parse failure retaining coordinates only; no submitted values or parser cause.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TomlInputError {
    location: Option<(usize, usize)>,
}
impl std::fmt::Display for TomlInputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("invalid configuration syntax or schema")?;
        if let Some((line, column)) = self.location {
            write!(f, " at line {line}, column {column}")?;
        }
        f.write_str("; check field names, required values, types and ranges")
    }
}
impl std::error::Error for TomlInputError {}

/// Decode a captured TOML document without retaining potentially sensitive errors.
/// The caller owns byte admission, authority, activation and semantic validation.
pub fn parse_toml<T: DeserializeOwned>(text: &str) -> Result<T, TomlInputError> {
    toml::from_str(text).map_err(|error: toml::de::Error| TomlInputError {
        location: error
            .span()
            .and_then(|span| text.get(..span.start))
            .map(|prefix| {
                let line = prefix.bytes().filter(|byte| *byte == b'\n').count() + 1;
                let column = prefix
                    .rsplit('\n')
                    .next()
                    .unwrap_or_default()
                    .chars()
                    .count()
                    + 1;
                (line, column)
            }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Document {
        value: u64,
    }
    #[test]
    fn regular_file_admission_uses_exact_byte_budget_and_never_changes_source() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let original = b"value = 7\n";
        std::fs::write(&path, original).unwrap();
        assert!(read_bounded(&path, NonZeroUsize::new(original.len() - 1).unwrap()).is_err());
        assert_eq!(
            read_bounded(&path, NonZeroUsize::new(original.len()).unwrap()).unwrap(),
            original
        );
        assert!(read_bounded(dir.path(), NonZeroUsize::new(original.len()).unwrap()).is_err());
        assert!(
            read_bounded(
                &dir.path().join("absent"),
                NonZeroUsize::new(original.len()).unwrap()
            )
            .is_err()
        );
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }
    #[test]
    fn parser_drops_submitted_values_causes_and_unicode_source_excerpts() {
        for text in [
            "value = 'secret-input'",
            "secret-input = 1",
            "# é\r\nvalue = ['secret-input']",
            "value = 1\nvalue = 2",
        ] {
            let error = parse_toml::<Document>(text)
                .err()
                .unwrap_or_else(|| panic!("invalid fixture accepted"));
            for diagnostic in [error.to_string(), format!("{error:?}")] {
                assert!(!diagnostic.contains("secret-input"));
                assert!(!diagnostic.contains("value ="));
            }
            assert!(error.to_string().contains("line"));
            assert!(std::error::Error::source(&error).is_none());
        }
        assert_eq!(parse_toml::<Document>("value=7").map(|v| v.value), Ok(7));
    }
}
