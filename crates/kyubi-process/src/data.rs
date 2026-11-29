//! Runtime text supplied only through the reviewed child environment. An absent
//! replacement uses the compiled default; an invalid replacement never does.
use std::collections::BTreeMap;
/// Versioned child-environment envelope for reviewed immutable text files.
pub const ENV: &str = kyubi_fs::TEXT_PINS_ENV;
/// Forward only the captured document envelope to a package-owned child.
pub fn environment() -> BTreeMap<std::ffi::OsString, std::ffi::OsString> {
    std::env::var_os(ENV)
        .map(|value| (ENV.into(), value))
        .into_iter()
        .collect()
}
/// Read one logical document using the existing bounded file mechanism.
pub fn text(key: &str, default: &str) -> Result<String, String> {
    let document = std::env::var_os(ENV);
    let text = document
        .as_deref()
        .map(|d| d.to_str().ok_or("Package data envelope must be UTF-8"))
        .transpose()?;
    selected(text, key, default)
}

/// Read a document from one resolved package's captured pin envelope. Host-side consumers
/// can use the same verified bytes as a child without setting process-wide environment.
pub fn selected(document: Option<&str>, key: &str, default: &str) -> Result<String, String> {
    let Some(document) = document else {
        return Ok(default.to_owned());
    };
    let files: BTreeMap<String, kyubi_fs::PinnedText> =
        serde_json::from_str(document).map_err(|_| "Invalid package data envelope")?;
    match files.get(key) {
        Some(file) => file.read().map_err(|e| format!("Package data {key}: {e}")),
        None => Ok(default.to_owned()),
    }
}

/// Decode a selected TOML document; malformed overrides never use the default.
pub fn toml<T: serde::de::DeserializeOwned>(key: &str, default: &str) -> Result<T, String> {
    toml::from_str(&text(key, default)?).map_err(|e: toml::de::Error| {
        format!(
            "Package data {key}: invalid TOML structure at bytes {:?}",
            e.span()
        )
    })
}
/// Decode a selected JSON document, using the same pinned text path.
pub fn json<T: serde::de::DeserializeOwned>(key: &str, default: &str) -> Result<T, String> {
    serde_json::from_str(&text(key, default)?).map_err(|e| {
        format!(
            "Package data {key}: invalid JSON {:?} at line {}, column {}",
            e.classify(),
            e.line(),
            e.column()
        )
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    #[test]
    fn absent_document_uses_default_but_bad_envelope_never_does() {
        assert_eq!(selected(None, "profile", "original").unwrap(), "original");
        assert_eq!(
            selected(Some("{}"), "profile", "original").unwrap(),
            "original"
        );
        assert!(
            selected(Some("broken"), "profile", "original")
                .unwrap_err()
                .contains("envelope")
        );
    }
    #[test]
    fn pinned_replacement_is_read_and_tampering_is_refused() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("profile.toml");
        std::fs::write(&path, "abc").unwrap();
        let pin = kyubi_fs::PinnedText {
            path: path.clone(),
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into(),
            bytes: 3.try_into().unwrap(),
        };
        let envelope = serde_json::to_string(&BTreeMap::from([("profile", pin)])).unwrap();
        assert_eq!(
            selected(Some(&envelope), "profile", "original").unwrap(),
            "abc"
        );
        std::fs::write(path, "abd").unwrap();
        assert!(
            selected(Some(&envelope), "profile", "original")
                .unwrap_err()
                .contains("changed since review")
        );
    }
}
