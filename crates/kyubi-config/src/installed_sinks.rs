//! Operator-owned delivery admission defaults; packages own their operating settings.
/// Captured ceilings; not substituted for missing package declarations.
pub const DEFAULTS: &str = include_str!("../../../config/sink-process-defaults.toml");
/// Shipped handling of records a destination never accepts.
pub const SET_ASIDE: &str = include_str!("../../../config/set-aside.toml");
/// File name a site uses, in the delivery state folder, to replace [`SET_ASIDE`].
pub const SET_ASIDE_FILE: &str = "set-aside.toml";
/// Shipped handling of every destination on a bad day.
pub const DESTINATION_HOST: &str = include_str!("../../../config/destination-host.toml");
/// File name a site uses, in the delivery state folder, to replace [`DESTINATION_HOST`].
pub const DESTINATION_HOST_FILE: &str = "destination-host.toml";
/// One settings document for every destination: top-level values, and under
/// `[destinations.<id>]` the values one destination changes. The site's text replaces the
/// shipped text when present.
fn per_destination<T: serde::de::DeserializeOwned>(
    shipped: &str,
    site: Option<&str>,
    destination: &str,
) -> Result<T, crate::input::TomlInputError> {
    let text = site.unwrap_or(shipped);
    let mut document: toml::Table = crate::input::parse_toml(text)?;
    let overrides = match document.remove("destinations") {
        Some(toml::Value::Table(mut all)) => all.remove(destination),
        Some(_) => return Err(crate::input::TomlInputError::schema()),
        None => None,
    };
    if let Some(toml::Value::Table(values)) = overrides {
        document.extend(values);
    }
    crate::input::parse_toml(&toml::to_string(&document).unwrap_or_default())
}
/// The set-aside policy for one destination: the site's file if present, else the shipped one.
pub fn set_aside(
    site: Option<&str>,
    destination: &str,
) -> Result<kyubi_adapter_contract::adapter_sink::SetAsidePolicy, crate::input::TomlInputError> {
    per_destination(SET_ASIDE, site, destination)
}
/// The host policy for one destination: the site's file if present, else the shipped one.
pub fn destination_host(
    site: Option<&str>,
    destination: &str,
) -> Result<kyubi_adapter_contract::adapter_sink::HostPolicy, crate::input::TomlInputError> {
    let host: kyubi_adapter_contract::adapter_sink::HostPolicy =
        per_destination(DESTINATION_HOST, site, destination)?;
    // The memory budget is the whole host's: a destination section cannot change it.
    let whole: kyubi_adapter_contract::adapter_sink::HostPolicy =
        per_destination(DESTINATION_HOST, site, "")?;
    if host.delivery_memory_bytes != whole.delivery_memory_bytes {
        return Err(crate::input::TomlInputError::schema());
    }
    Ok(host)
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
        let host = super::destination_host(None, "any").unwrap();
        assert_eq!(
            host.start,
            kyubi_adapter_contract::adapter_sink::StartPoint::Beginning
        );
        let site = format!(
            "{}\n[destinations.db]\nstart = \"now\"\n",
            super::DESTINATION_HOST
        );
        let db = super::destination_host(Some(&site), "db").unwrap();
        assert_eq!(
            db.start,
            kyubi_adapter_contract::adapter_sink::StartPoint::Now
        );
        assert_eq!(
            db.slow_tries, host.slow_tries,
            "unnamed settings keep the file's values"
        );
        assert!(super::destination_host(Some("start = \"later\""), "x").is_err());
        let site = format!(
            "{}\n[destinations.db]\ndelivery_memory_bytes = 1\n",
            super::DESTINATION_HOST
        );
        assert!(
            super::destination_host(Some(&site), "db").is_err(),
            "the memory budget is the host's, not one destination's"
        );
    }
}
