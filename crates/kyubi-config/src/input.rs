//! Source-free configuration parsing diagnostics shared by document consumers.
use serde::de::DeserializeOwned;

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
