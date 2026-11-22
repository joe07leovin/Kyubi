//! One bounded browse of a source for its channels and their properties: the names reader and
//! the mapping export both take it.
use kyubi_adapter_contract::adapter_capabilities::BrowseFactory;
use kyubi_adapter_contract::discovery::{BrowseSnapshot, BrowseVariable, EngineeringProperties};
use std::collections::{HashMap, HashSet};

/// Capture one bounded independent traversal, rejecting repeated identities or
/// cursors, and always attempt to release the owned session before returning.
pub struct DiscoverySnapshot {
    /// The channels as the source named them.
    pub raw_names: Vec<kyubi_adapter_contract::adapter_capabilities::DiscoveredChannel>,
    /// What the browse found, with its limits and skipped entries.
    pub report: BrowseSnapshot,
    /// Engineering properties by channel.
    pub properties: HashMap<String, EngineeringProperties>,
    /// The channels on the wire.
    pub channels: Vec<kyubi_adapter_contract::adapter_source::WireChannel>,
}

/// Browses `definition` once within `capacity` and closes the session.
pub async fn discovery_snapshot(
    factory: &dyn BrowseFactory,
    definition: &kyubi_adapter_contract::adapter_capabilities::SourceDefinition,
    capacity: std::num::NonZeroUsize,
) -> anyhow::Result<DiscoverySnapshot> {
    let mut session = factory.browse(definition).await?;
    let result = async {
        let mut report = BrowseSnapshot {
            root: definition.connection.id.clone(),
            variables: Vec::new(),
            nodes_found: 0,
            limits_reached: Vec::new(),
            skipped: Vec::new(),
        };
        let mut properties = HashMap::new();
        let mut channels = Vec::new();
        let mut raw_names = Vec::new();
        let mut cursor = None;
        let mut cursors = HashSet::new();
        let mut identities = HashSet::new();
        loop {
            anyhow::ensure!(
                cursors.len() < capacity.get(),
                "Discovery exceeded the captured traversal budget; no export written"
            );
            let page = session.page(cursor).await?;
            let total = report
                .variables
                .len()
                .checked_add(report.skipped.len())
                .and_then(|count| count.checked_add(page.channels.len()))
                .and_then(|count| count.checked_add(page.issues.len()));
            anyhow::ensure!(
                total.is_some_and(|count| count <= capacity.get()),
                "Discovery snapshot exceeds configured admission.max_capacity; no export written"
            );
            for (channel, named) in page.channels {
                anyhow::ensure!(
                    named.channel.source_channel(&channel.device)? == channel
                        && channel.device.as_str() == definition.connection.id,
                    "Discovery metadata differs from its admitted channel identity"
                );
                anyhow::ensure!(
                    identities.insert(channel.id()),
                    "Discovery repeated an address across pages; restart traversal"
                );
                channels.push(named.channel.clone());
                raw_names.push(named.clone());
                let (variable, measurement) =
                    BrowseVariable::from_discovered(named).map_err(anyhow::Error::msg)?;
                anyhow::ensure!(
                    properties
                        .insert(variable.node.clone(), measurement)
                        .is_none(),
                    "Discovery supplied ambiguous mapping addresses; no export written"
                );
                report.variables.push(variable);
            }
            report.skipped.extend(page.issues);
            report.nodes_found = report.variables.len() + report.skipped.len();
            match page.next {
                Some(next) => {
                    anyhow::ensure!(
                        cursors.insert(next.clone()),
                        "Discovery repeated its continuation; restart traversal"
                    );
                    cursor = Some(next);
                }
                None => {
                    if !page.complete {
                        report
                            .limits_reached
                            .push("Adapter did not attest complete discovery".into());
                    }
                    return Ok::<_, anyhow::Error>(DiscoverySnapshot {
                        raw_names,
                        report,
                        properties,
                        channels,
                    });
                }
            }
        }
    }
    .await;
    let closed = session.close().await;
    result.and_then(|snapshot| {
        closed?;
        Ok(snapshot)
    })
}
