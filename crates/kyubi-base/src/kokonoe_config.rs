//! Declared installed destinations; protocol settings belong to their packages.
pub(crate) type KokonoeConfig = Vec<kyubi_adapter_contract::installed_sources::InstalledConnection>;
pub(crate) fn destinations(
    installed: &kyubi_adapter_contract::installed_sources::InstalledSources,
) -> Option<KokonoeConfig> {
    let destinations: Vec<_> = installed
        .connections
        .iter()
        .filter(|connection| {
            connection.enabled
                && connection.resource == kyubi_adapter_contract::adapter::ResourceKind::Sink
        })
        .cloned()
        .collect();
    (!destinations.is_empty()).then_some(destinations)
}
