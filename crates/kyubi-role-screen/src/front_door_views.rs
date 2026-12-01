//! Read-only screen composition over reviewed packages, the existing model and sealed values.
use super::*;
use kyubi_adapter_contract::adapter::PackageRepository as _;
use kyubi_context_contract::context::ContextResolver as _;

pub(super) fn bindings(
    path: &str,
    nodes: &BTreeMap<String, kyubi_base::model_show::Node>,
    rows: &[RawMappingRow],
    out: &mut HashMap<api::Name, Vec<usize>>,
) -> Result<(), api::Error> {
    let index: HashMap<_, _> = rows
        .iter()
        .enumerate()
        .map(|(i, row)| ((row.device.as_str(), row.address.as_str()), i))
        .collect();
    fn visit(
        path: &str,
        nodes: &BTreeMap<String, kyubi_base::model_show::Node>,
        index: &HashMap<(&str, &str), usize>,
        out: &mut HashMap<api::Name, Vec<usize>>,
    ) -> Result<(), api::Error> {
        for (key, node) in nodes {
            let here = format!("{path}/{key}");
            out.insert(
                node_id(&here)?,
                node.bindings
                    .iter()
                    .filter_map(|(device, address)| {
                        index.get(&(device.as_str(), address.as_str())).copied()
                    })
                    .collect(),
            );
            for (at, (device, address)) in node.detail_bindings.iter().enumerate() {
                if let Some(row) = index.get(&(device.as_str(), address.as_str())) {
                    out.insert(node_id(&format!("{here}#{at}"))?, vec![*row]);
                }
            }
            visit(&here, &node.children, index, out)?;
        }
        Ok(())
    }
    visit(path, nodes, &index, out)
}

pub(super) fn profiles(
    config: &Path,
    channels: &kyubi_collector::channels::Channels,
    limits: kyubi_adapter_contract::adapter::PackageLimits,
    shown: &HashMap<String, api::Presentation>,
) -> Result<HashMap<String, api::ConnectionView>, api::Error> {
    let repository = kyubi_config::packages::DirectoryPackages::in_state(
        &kyubi_collector::state::dir(config),
        limits,
    )
    .map_err(|_| api::Error::Unavailable)?;
    let packages = repository
        .installed()
        .map_err(|_| api::Error::Unavailable)?;
    Ok(channels
        .installed
        .connections
        .iter()
        .map(|connection| {
            let package = packages.iter().find(|package| {
                package.manifest.id == connection.adapter
                    && package.manifest.version == connection.version
                    && package.digest == connection.digest
            });
            let endpoint = package
                .filter(|package| {
                    package
                        .manifest
                        .setup
                        .validate_draft_details(&connection.settings)
                        .is_ok()
                })
                .and_then(|package| {
                    package
                        .manifest
                        .setup
                        .fields
                        .iter()
                        .find(|field| {
                            matches!(
                                field.kind,
                                kyubi_adapter_contract::connection_setup::SetupValueKind::Endpoint
                            )
                        })
                        .and_then(|field| connection.settings.values.get(&field.id))
                        .cloned()
                });
            let address = endpoint
                .or_else(|| {
                    package.and_then(|package| {
                        kyubi_adapter_contract::device_identity::address(
                            &package.manifest.setup,
                            &connection.settings,
                            connection.policy.device_address.as_deref(),
                        )
                        .ok()
                    })
                })
                .or_else(|| {
                    connection.policy.device_address.as_ref().and_then(|value| {
                        kyubi_adapter_contract::fault_control::canonical_device_address(value).ok()
                    })
                });
            let address = address.map(|value| {
                serde_json::from_str::<Vec<String>>(&value)
                    .map(|parts| parts.join(" / "))
                    .unwrap_or(value)
            });
            (
                connection.id.clone(),
                api::ConnectionView {
                    adapter: connection.adapter.clone(),
                    version: connection.version.clone(),
                    protocol: package.map_or_else(
                        || connection.adapter.clone(),
                        |p| {
                            let shapes: Vec<_> = p
                                .manifest
                                .compatibility
                                .serves
                                .iter()
                                .map(|served| served.shape.as_str())
                                .collect();
                            if connection.resource
                                == kyubi_adapter_contract::adapter::ResourceKind::Sink
                                && !shapes.is_empty()
                            {
                                shapes.join(" / ")
                            } else {
                                p.manifest.setup.label.clone()
                            }
                        },
                    ),
                    address,
                    tags: connection.channels.len() as u64,
                    enabled: connection.enabled,
                    presentation: package.and_then(|p| shown.get(&p.digest).cloned()),
                },
            )
        })
        .collect())
}
impl Ports {
    /// The site as the screens settings name it, else as its signed set-up named it (the name a
    /// person gave in set-up carries into Site; never "not named" once signed).
    pub(super) fn site_named(&self) -> Option<api::SiteView> {
        self.screens.site.clone().or_else(|| {
            let (_, draft) = self.setup_draft().ok()?;
            let signed = draft.signed.as_ref().is_some_and(|s| s.ok);
            let name = draft.site_name.filter(|n| signed && !n.trim().is_empty())?;
            Some(api::SiteView {
                id: name.clone(),
                label: name,
                purpose: String::new(),
            })
        })
    }

    pub(super) fn overview(
        &self,
        snapshot: Option<&kyubi_adapter_contract::operations::Snapshot>,
        channels: &kyubi_collector::channels::Channels,
        profiles: &HashMap<String, api::ConnectionView>,
        budget: api::ReadBudget,
    ) -> Result<api::SiteOverview, api::Error> {
        let p = self.prepared()?;
        let named: Vec<_> = p
            .rows
            .iter()
            .filter(|row| MappingStatus::parse(&row.status) == Some(MappingStatus::Confirmed))
            .collect();
        let names = self
            .tracker
            .names
            .read()
            .map_err(|_| api::Error::Unavailable)?;
        let points = self
            .tracker
            .points
            .read()
            .map_err(|_| api::Error::Unavailable)?;
        // Each mapping row twice (named, missing) and each point twice (observed, missing).
        self.visit(2 * (p.rows.len() + points.len()) + channels.installed_channels.len());
        let mut missing: std::collections::BTreeSet<(String, String)> = p
            .rows
            .iter()
            .filter(|row| MappingStatus::parse(&row.status) != Some(MappingStatus::Confirmed))
            .map(|row| (row.device.clone(), row.address.clone()))
            .collect();
        let confirmed: std::collections::BTreeSet<_> = named
            .iter()
            .map(|row| (row.device.as_str(), row.address.as_str()))
            .collect();
        let observed: std::collections::BTreeSet<_> = points
            .values()
            .filter(|record| matches!(record.record(), Record::RawPayload(_)))
            .filter_map(|record| names.channel_of(record).map(|channel| channel.id()))
            .collect();
        for channel in &channels.installed_channels {
            if !confirmed.contains(&(channel.device.as_str(), channel.address.as_str()))
                || !observed.contains(&channel.id())
            {
                missing.insert((channel.device.to_string(), channel.address.to_string()));
            }
        }
        for record in points.values() {
            if let Some(channel) = names.channel_of(record)
                && (matches!(record.record(), Record::DataGap(_))
                    || !confirmed.contains(&(channel.device.as_str(), channel.address.as_str())))
            {
                missing.insert((channel.device.to_string(), channel.address.to_string()));
            }
        }
        let all_outputs: Vec<_> = channels
            .installed
            .connections
            .iter()
            .filter(|connection| {
                connection.resource == kyubi_adapter_contract::adapter::ResourceKind::Sink
            })
            .collect();
        let outputs = all_outputs
            .iter()
            .take(budget.items.get())
            .filter_map(|connection| {
                let profile = profiles.get(&connection.id)?.clone();
                let observed =
                    snapshot.and_then(|s| s.faces.iter().find(|face| face.name == connection.id));
                Some(api::DestinationView {
                    id: connection.id.clone(),
                    profile,
                    state: observed.and_then(|face| face.state.clone()),
                    cause: observed.and_then(|face| face.diagnostic.clone()),
                    at_ms: observed.and_then(|face| face.puback_at.map(TimestampMs::get)),
                    backlog: observed.and_then(|face| face.backlog_records),
                    down_since_ms: observed.and_then(|face| face.down_since.map(TimestampMs::get)),
                })
            })
            .collect();
        let storage = snapshot.and_then(|s| s.storage.as_ref());
        use clap::CommandFactory as _;
        let command = kyubi_base::cli::Cli::command();
        let command_help = [
            ("install", "adapters", "install"),
            ("source", "connections", "template"),
        ]
        .into_iter()
        .filter_map(|(key, group, name)| {
            command
                .find_subcommand(group)
                .and_then(|group| group.find_subcommand(name))
                .map(|command| {
                    (
                        key.to_owned(),
                        command.clone().render_long_help().to_string(),
                    )
                })
        })
        .collect();
        Ok(api::SiteOverview {
            command_help,
            site: self.site_named(),
            collector: channels
                .edge_id(None)
                .map_err(|_| api::Error::Unavailable)?
                .to_string(),
            runtimes: snapshot.map_or(0, |s| {
                s.sources
                    .iter()
                    .filter(|source| {
                        source.epoch.is_some()
                            && source.link.is_some_and(|link| link.state == LinkState::Up)
                    })
                    .count() as u64
            }),
            needs_naming: p.unsure.len() as u64,
            named: named.len() as u64,
            assets: named
                .iter()
                .filter(|row| !row.equipment.is_empty())
                .map(|row| (&row.device, &row.equipment))
                .collect::<std::collections::BTreeSet<_>>()
                .len() as u64,
            missing: missing.len() as u64 + self.tracker.not_tracked.load(Ordering::Relaxed),
            log_bytes: storage.and_then(|s| s.wal_segment_bytes),
            capacity_bytes: storage.and_then(|s| s.total_bytes),
            storage_at_ms: storage.map(|s| s.at_ms),
            intake_paused_since_ms: storage.and_then(|s| s.intake_paused_since_ms),
            reserve_bytes: storage.and_then(|s| s.reserve_bytes),
            set_aside_values: storage.and_then(|s| s.set_aside_values),
            outputs,
            outputs_not_shown: all_outputs.len().saturating_sub(budget.items.get()) as u64,
        })
    }

    /// The latest reading of each `(source, address)` the tracker holds, as the screens show it.
    pub(super) fn latest_readings(
        &self,
        keys: &[(String, String)],
        inspection: kyubi_adapter_contract::configuration::InspectionPolicy,
    ) -> Result<HashMap<(String, String), api::ReadingView>, api::Error> {
        let names = self
            .tracker
            .names
            .read()
            .map_err(|_| api::Error::Unavailable)?;
        let points = self
            .tracker
            .points
            .read()
            .map_err(|_| api::Error::Unavailable)?;
        let wanted: std::collections::HashSet<(&str, &str)> = keys
            .iter()
            .map(|(device, address)| (device.as_str(), address.as_str()))
            .collect();
        Ok(points
            .values()
            .filter_map(|envelope| {
                let channel = names.channel_of(envelope)?;
                let key = (channel.device.as_str(), channel.address.as_str());
                if !wanted.contains(&key) {
                    return None;
                }
                let l = names.latest_of(envelope, inspection)?;
                Some((
                    (key.0.to_owned(), key.1.to_owned()),
                    api::ReadingView {
                        source: Some(key.0.to_owned()),
                        address: Some(key.1.to_owned()),
                        point: l.point,
                        meaning: l.meaning,
                        value: l.value,
                        unit: l.unit,
                        quality: l.quality,
                        at_ms: l.at_ms,
                        unconfirmed: l.unconfirmed,
                        gap: l.gap.map(|(cause, last_seen_ms)| api::GapView {
                            cause,
                            last_seen_ms,
                        }),
                        // A machine's measures are not grouped by name.
                        parts: Vec::new(),
                    },
                ))
            })
            .collect())
    }

    /// Each machine's newest reading among its signals, from the latest-reading tracker; only
    /// for the machines on the page asked for.
    pub(super) fn newest_readings(
        &self,
        p: &Prepared,
        machines: &mut [api::MachineView],
    ) -> Result<(), api::Error> {
        let policy = kyubi_collector::settings::effective(&self.config)
            .map_err(|_| api::Error::Unavailable)?;
        let keys: Vec<_> = machines
            .iter()
            .flat_map(|m| p.bindings.get(&m.node.id).into_iter().flatten())
            .map(|i| (p.rows[*i].device.clone(), p.rows[*i].address.clone()))
            .collect();
        let latest = self.latest_readings(&keys, policy.inspection)?;
        for machine in machines {
            machine.last = p
                .bindings
                .get(&machine.node.id)
                .into_iter()
                .flatten()
                .filter_map(|i| {
                    latest.get(&(p.rows[*i].device.clone(), p.rows[*i].address.clone()))
                })
                .max_by_key(|reading| reading.at_ms)
                .cloned();
        }
        Ok(())
    }

    pub(super) fn measures(
        &self,
        parent: &api::Name,
        after: Option<&api::Name>,
        limit: NonZeroUsize,
    ) -> Result<api::MeasuresView, api::Error> {
        let p = self.prepared()?;
        let (node, containing) = p.nodes.get(parent).ok_or(api::Error::NotFound)?;
        let indices = p.bindings.get(parent).cloned().unwrap_or_default();
        let start = offset(after, indices.len())?;
        let end = start.saturating_add(limit.get()).min(indices.len());
        let channels =
            kyubi_collector::workspace::load(&self.config).map_err(|_| api::Error::Unavailable)?;
        let policy = kyubi_collector::settings::effective(&self.config)
            .map_err(|_| api::Error::Unavailable)?;
        let keys: Vec<_> = indices[start..end]
            .iter()
            .map(|index| {
                (
                    p.rows[*index].device.clone(),
                    p.rows[*index].address.clone(),
                )
            })
            .collect();
        let latest = self.latest_readings(&keys, policy.inspection)?;
        let ontology = kyubi_collector::ontology::selected(channels.ontology.as_ref());
        let items = indices[start..end]
            .iter()
            .map(|index| {
                let row = &p.rows[*index];
                let schema = channels
                    .context
                    .mapping_schema()
                    .map_err(|_| api::Error::Unavailable)?;
                let fields: BTreeMap<_, _> = schema
                    .edit_fields()
                    .iter()
                    .map(|column| (column.clone(), row.cell(column).to_owned()))
                    .collect();
                let meaning = channels
                    .context
                    .point(&fields, &fields.keys().cloned().collect());
                let reading = latest
                    .get(&(row.device.clone(), row.address.clone()))
                    .cloned();
                Ok(api::MeasureView {
                    tag: api::TagRef {
                        device: row.device.clone(),
                        address: row.address.clone(),
                    },
                    measure: if row.signal_property.is_empty() {
                        if row.signal.is_empty() {
                            row.address.clone()
                        } else {
                            row.signal.clone()
                        }
                    } else {
                        row.signal_property.clone()
                    },
                    kind: meaning.sort.value().cloned(),
                    unit: (!row.uom.is_empty()).then(|| {
                        kyubi_context::mapping_ontology::unit_display(ontology.units(), &row.uom)
                            .to_owned()
                    }),
                    reading,
                })
            })
            .collect::<Result<Vec<_>, api::Error>>()?;
        Ok(api::MeasuresView {
            machine: p
                .machines
                .iter()
                .find(|machine| machine.node.id == *parent)
                .cloned()
                .map(Box::new),
            view: p.view,
            node: node.clone(),
            parent: containing.clone(),
            total: indices.len() as u64,
            page: api::Page {
                items,
                next: (end < indices.len())
                    .then(|| api::Name::new(end.to_string()))
                    .transpose()?,
            },
        })
    }
}

pub(super) fn machine_inventory(
    nodes: &HashMap<api::Name, (api::PlantNode, Option<api::PlantNode>)>,
    channels: &kyubi_collector::channels::Channels,
    bindings: &HashMap<api::Name, Vec<usize>>,
    rows: &[RawMappingRow],
    presence: &HashMap<api::Name, api::Presence>,
) -> Vec<api::MachineView> {
    let Some(owner) = channels.context.pack.owner_level.as_deref() else {
        return Vec::new();
    };
    let mut machines: Vec<_> = nodes
        .values()
        .filter(|(node, _)| node.level.as_deref() == Some(owner))
        .map(|(node, parent)| {
            let kind = node.class.clone();
            let requirements = kind
                .as_deref()
                .map(|kind| {
                    channels
                        .context
                        .expected(kind)
                        .into_iter()
                        .filter(|rule| {
                            rule.effect
                                == kyubi_context_contract::context::ExpectationEffect::Required
                        })
                        .map(|rule| rule.sentence)
                        .collect()
                })
                .unwrap_or_default();
            api::MachineView {
                node: node.clone(),
                place: parent
                    .as_ref()
                    .map(|parent| parent.label.clone())
                    .unwrap_or_default(),
                schema: channels.context.pack.id.clone(),
                kind,
                requirements,
                sources: bindings
                    .get(&node.id)
                    .map(|indices| {
                        indices
                            .iter()
                            .map(|i| rows[*i].device.clone())
                            .collect::<std::collections::BTreeSet<_>>()
                            .into_iter()
                            .collect()
                    })
                    .unwrap_or_default(),
                last: None,
                // A node the tree does not speak for is one only tags say exists.
                presence: presence
                    .get(&node.id)
                    .copied()
                    .unwrap_or(api::Presence::Undeclared),
            }
        })
        .collect();
    machines.sort_by(|a, b| {
        (&a.place, &a.node.label, &a.node.id).cmp(&(&b.place, &b.node.label, &b.node.id))
    });
    machines
}
