//! Operator-owned delivery admission defaults; packages own their operating settings.
/// Captured ceilings; not substituted for missing package declarations.
pub const DEFAULTS: &str = include_str!("../../../config/sink-process-defaults.toml");
/// Shipped handling of records a destination never accepts.
pub const SET_ASIDE: &str = include_str!("../../../config/set-aside.toml");
/// File name a site uses, in the delivery state folder, to replace [`SET_ASIDE`].
pub const SET_ASIDE_FILE: &str = "set-aside.toml";
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SetAsideFile {
    refusals_in_row: std::num::NonZeroU32,
    store_bytes: std::num::NonZeroU64,
    #[serde(default)]
    destinations: std::collections::BTreeMap<String, kyubi_core::adapter_sink::SetAsidePolicy>,
}
/// The set-aside policy for one destination: the site's file if present, else the shipped one.
pub fn set_aside(
    site: Option<&str>,
    destination: &str,
) -> Result<kyubi_core::adapter_sink::SetAsidePolicy, crate::input::TomlInputError> {
    let file: SetAsideFile = crate::input::parse_toml(site.unwrap_or(SET_ASIDE))?;
    Ok(file.destinations.get(destination).cloned().unwrap_or(
        kyubi_core::adapter_sink::SetAsidePolicy {
            refusals_in_row: file.refusals_in_row,
            store_bytes: file.store_bytes,
        },
    ))
}
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    #[test]
    fn shipped_and_site_set_aside_settings_load() {
        let shipped = super::set_aside(None, "any").unwrap();
        assert_eq!(shipped.refusals_in_row.get(), 10);
        let site = "refusals_in_row = 5\nstore_bytes = 100\n[destinations.db]\nrefusals_in_row = 1\nstore_bytes = 7\n";
        assert_eq!(
            super::set_aside(Some(site), "db")
                .unwrap()
                .refusals_in_row
                .get(),
            1
        );
        assert_eq!(
            super::set_aside(Some(site), "other")
                .unwrap()
                .store_bytes
                .get(),
            100
        );
        assert!(super::set_aside(Some("refusals_in_row = 0\nstore_bytes = 1\n"), "x").is_err());
    }
}
