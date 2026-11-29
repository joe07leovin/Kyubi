//! Site › Tags on a real box: the mapping's tags read as the naming pattern (the front door's
//! shared builder over kyubi-syntax), and placing by that pattern as an edit of the mapping
//! (reviewed, applied, sealed as one confirmed group); an undo is another edit that puts the
//! tags back to wait, never a change of history.
use super::*;

/// A row's place: each schema column that holds a value.
fn place_of(p: &Prepared, row: &RawMappingRow) -> Vec<(String, String)> {
    p.columns
        .iter()
        .map(|c| (c.column.clone(), row.cell(&c.column).trim().to_owned()))
        .filter(|(_, v)| !v.is_empty())
        .collect()
}

impl Ports {
    /// The tags as the Tags screen reads them, with their newest values.
    pub(super) fn tag_items(
        &self,
        p: &Prepared,
    ) -> Result<Vec<kyubi_front_door::tag_pattern::Item>, api::Error> {
        let policy = kyubi_collector::settings::effective(&self.config)
            .map_err(|_| api::Error::Unavailable)?;
        let hub = kyubi_context_hub::Settings::for_config(&self.config)
            .map_err(|_| api::Error::Unavailable)?;
        let names = self
            .tracker
            .names
            .read()
            .map_err(|_| api::Error::Unavailable)?
            .clone();
        let points = self
            .tracker
            .points
            .read()
            .map_err(|_| api::Error::Unavailable)?;
        let mut latest: HashMap<(String, String), (Option<String>, Option<i64>)> = HashMap::new();
        for envelope in points.values() {
            if let (Some(channel), Some(l)) = (
                names.channel_of(envelope),
                names.latest_of(envelope, policy.inspection),
            ) {
                let text = l.value.map(|v| match l.unit {
                    Some(u) if !u.is_empty() => format!("{v} {u}"),
                    _ => v,
                });
                latest.insert(
                    (
                        channel.device.to_string(),
                        channel.address.as_str().to_owned(),
                    ),
                    (text, l.at_ms),
                );
            }
        }
        drop(points);
        let evidence = self.source_name_evidence(p);
        Ok(p.rows
            .iter()
            .filter(|row| MappingStatus::parse(&row.status) != Some(MappingStatus::Ignore))
            .map(|row| {
                let placed = !is_unsure(row);
                let (last, at_ms) = latest
                    .get(&(row.device.clone(), row.address.clone()))
                    .cloned()
                    .unwrap_or((None, None));
                let language = evidence
                    .words
                    .get(&(row.device.clone(), row.address.clone()));
                let mut guessed: Vec<(String, String)> = row
                    .guessed
                    .split(';')
                    .filter_map(|pair| {
                        pair.split_once('=')
                            .map(|(c, v)| (c.trim().to_owned(), v.trim().to_owned()))
                    })
                    .filter(|(_, v)| !v.is_empty())
                    .collect();
                if let Some(language) = language {
                    for (column, value) in &language.cells {
                        if row.cell(column).trim().is_empty()
                            && !guessed.iter().any(|(existing, _)| existing == column)
                        {
                            guessed.push((column.clone(), value.clone()));
                        }
                    }
                }
                let guess: Vec<String> = guessed.iter().map(|(_, v)| v.clone()).collect();
                kyubi_front_door::tag_pattern::Item {
                    tag: api::TagRef {
                        device: row.device.clone(),
                        address: row.address.clone(),
                    },
                    name: row.source_name().to_owned(),
                    unit: (!row.uom.trim().is_empty()).then(|| row.uom.trim().to_owned()),
                    placed,
                    place: if placed { Vec::new() } else { guess },
                    guessed: if placed { Vec::new() } else { guessed },
                    held: if placed {
                        None
                    } else {
                        evidence
                            .waits
                            .get(&(row.device.clone(), row.address.clone()))
                            .cloned()
                    },
                    cells: if placed { place_of(p, row) } else { Vec::new() },
                    confidence: if placed || row.guessed.is_empty() {
                        None
                    } else {
                        hub.confidence(&row.confidence)
                            .map(|weight| (100.0 * weight).round() as u8)
                    },
                    why: if placed {
                        String::new()
                    } else {
                        std::iter::once(row.reason.as_str())
                            .filter(|s| !s.is_empty())
                            .chain(
                                language
                                    .into_iter()
                                    .flat_map(|l| l.reasons.iter().map(String::as_str)),
                            )
                            .collect::<Vec<_>>()
                            .join("; ")
                    },
                    last,
                    at_ms,
                }
            })
            .collect())
    }

    pub(super) fn tag_pattern(
        &self,
        pattern: Option<&api::NamePattern>,
        show: api::TagShow,
        search: Option<&str>,
        after: Option<&api::Name>,
        limit: NonZeroUsize,
    ) -> Result<api::TagPatternView, api::Error> {
        let p = self.prepared()?;
        let settings = kyubi_syntax::Settings::for_config(&self.config)
            .map_err(|_| api::Error::Unavailable)?;
        let items = self.tag_items(&p)?;
        let profile = self.naming_profile(&items, &settings);
        let evidence = self.behaviour.evidence();
        let schema = p.context.mapping_schema().map_err(|e| {
            tracing::warn!("Site › Tags cannot read the schema: {e}");
            api::Error::Unavailable
        })?;
        // The place levels a position can be, top first: the schema's levels it shows.
        let hierarchy: Vec<String> = schema
            .path_fields()
            .iter()
            .filter(|f| p.columns.iter().any(|c| c.column.eq_ignore_ascii_case(f)))
            .cloned()
            .collect();
        // A position is offered only the place levels, in the schema's order.
        let levels: Vec<api::ColumnView> = hierarchy
            .iter()
            .filter_map(|f| p.columns.iter().find(|c| c.column.eq_ignore_ascii_case(f)))
            .cloned()
            .collect();
        let measure = |value: &str| measure_of(&p.ontology, &schema, value);
        // From the pack's own data: the place levels a tag needs that the site has no value for
        // (they must come from the names), and how people name the levels the site gives once.
        let place = p.context.place_levels();
        let defaults = p.context.defaults();
        let has_default = |field: &str| defaults.get(field).is_some_and(|v| !v.trim().is_empty());
        let needed: Vec<String> = place
            .iter()
            .filter(|l| l.per_tag && l.required && !has_default(&l.field))
            .filter(|l| hierarchy.contains(&l.field))
            .map(|l| l.field.clone())
            .collect();
        let site_wide: Vec<String> = place
            .iter()
            .filter(|l| !l.per_tag)
            .map(|l| l.label.clone())
            .collect();
        // The levels the site names once that a tag needs and the site has not given yet.
        let site_missing: Vec<api::ColumnView> = place
            .iter()
            .filter(|l| !l.per_tag && l.required && !has_default(&l.field))
            .map(|l| api::ColumnView {
                column: l.field.clone(),
                header: l.label.clone(),
            })
            .collect();
        let mut view = kyubi_front_door::tag_pattern::view(
            &items,
            &kyubi_front_door::tag_pattern::Ask {
                pattern,
                show,
                search,
                after,
                limit,
                levels: &levels,
                profile: profile.as_ref(),
                evidence: &evidence,
                settings: &settings,
                view: p.view,
                hierarchy: &hierarchy,
                measure: &measure,
                needed: &needed,
                site_wide: &site_wide,
            },
        )?;
        view.missing.splice(0..0, site_missing);
        Ok(view)
    }

    /// How the tags' sources build their names: the naming profile (syntax/profiles beside the
    /// program) that every listed tag's source package declares, if one does.
    fn naming_profile(
        &self,
        items: &[kyubi_front_door::tag_pattern::Item],
        settings: &kyubi_syntax::Settings,
    ) -> Option<kyubi_syntax::roles::Profile> {
        let folder =
            kyubi_collector::deploy_folder::data_folder("syntax", "profiles")?.join("profiles");
        let profiles = kyubi_syntax::roles::Profile::load_all(&folder, settings.pack_bytes)
            .inspect_err(|e| tracing::warn!("the naming profiles cannot be read: {e}"))
            .ok()?;
        let channels = kyubi_collector::workspace::load(&self.config).ok()?;
        let sources: std::collections::BTreeSet<&str> =
            items.iter().map(|i| i.tag.device.as_str()).collect();
        let connections: Vec<_> = sources
            .iter()
            .map(|id| channels.installed.connections.iter().find(|c| c.id == *id))
            .collect::<Option<_>>()?;
        profiles.into_iter().find(|profile| {
            !connections.is_empty()
                && connections
                    .iter()
                    .all(|c| profile.applies(&c.adapter, &c.settings.values))
        })
    }

    /// The rows a placing changes: each tag set to its place and confirmed; an undo doubts them.
    pub(super) fn placed_rows(
        &self,
        p: &Prepared,
        edit: &api::MappingEdit,
        rows: &mut [RawMappingRow],
    ) -> Result<Vec<usize>, api::Error> {
        let index = |tag: &api::TagRef| {
            p.rows
                .iter()
                .position(|r| r.device == tag.device && r.address == tag.address)
        };
        match edit {
            api::MappingEdit::Place {
                pattern,
                tags,
                count,
                digest,
                cells,
                evidence,
                ..
            } => {
                let settings = kyubi_syntax::Settings::for_config(&self.config)
                    .map_err(|_| api::Error::Unavailable)?;
                let pattern = kyubi_front_door::tag_pattern::pattern(pattern, &settings)?;
                let plain = |t: &str| {
                    t.len() <= self.screens.cell_bytes.get() && !t.chars().any(char::is_control)
                };
                let level = |c: &str| p.columns.iter().any(|l| l.column.eq_ignore_ascii_case(c));
                if cells.keys().any(|c| !level(c))
                    || pattern
                        .positions
                        .iter()
                        .any(|q| !q.role.is_empty() && !level(&q.role))
                {
                    return Err(api::Reason::LevelNotInSchema.into());
                }
                if cells.values().any(|v| v.trim().is_empty() || !plain(v)) {
                    return Err(api::Reason::ValueNotPlain.into());
                }
                // A tag its source's signed contract does not read waits: never placed here.
                let source = self.source_name_evidence(p);
                let waits = &source.waits;
                let held =
                    |r: &RawMappingRow| waits.contains_key(&(r.device.clone(), r.address.clone()));
                let chosen: Vec<usize> = if tags.is_empty() {
                    p.rows
                        .iter()
                        .enumerate()
                        .filter(|(_, r)| {
                            is_unsure(r)
                                && !held(r)
                                && MappingStatus::parse(&r.status) != Some(MappingStatus::Ignore)
                        })
                        .filter(|(_, r)| pattern.place(r.source_name()).is_ok())
                        .map(|(i, _)| i)
                        .collect()
                } else {
                    tags.iter()
                        .map(|t| {
                            index(t)
                                .filter(|&i| is_unsure(&p.rows[i]) && !held(&p.rows[i]))
                                .ok_or(api::Error::NotFound)
                        })
                        .collect::<Result<_, _>>()?
                };
                // Exactly the tags shown, or nothing: a set that changed since is refused.
                let refs: Vec<api::TagRef> = chosen
                    .iter()
                    .map(|&i| api::TagRef {
                        device: p.rows[i].device.clone(),
                        address: p.rows[i].address.clone(),
                    })
                    .collect();
                if chosen.is_empty()
                    || chosen.len() as u64 != *count
                    || &kyubi_front_door::tag_pattern::digest(&refs) != digest
                {
                    return Err(api::Error::Conflict);
                }
                let now = (self.now)().get();
                let answers = self
                    .behaviour
                    .tagged(&p.rows, &chosen, &p.naming, &p.weights, now);
                for (&i, answer) in chosen.iter().zip(&answers) {
                    let at: Vec<(String, String)> = if !cells.is_empty() {
                        cells
                            .iter()
                            .map(|(c, v)| (c.clone(), v.trim().to_owned()))
                            .collect()
                    } else {
                        match pattern.place(p.rows[i].source_name()) {
                            Ok(at) => at,
                            // Not by the pattern: as Kyubi guessed it, or refused.
                            Err(_) if !answer.cells.is_empty() => Vec::new(),
                            Err(_) => return Err(api::Reason::NotPlaced.into()),
                        }
                    };
                    if at.iter().any(|(_, v)| !plain(v)) {
                        return Err(api::Reason::ValueNotPlain.into());
                    }
                    for (column, value) in &at {
                        rows[i].set_cell(column, value.clone());
                    }
                    if cells.is_empty()
                        && let Some(language) = source
                            .words
                            .get(&(rows[i].device.clone(), rows[i].address.clone()))
                    {
                        for (column, value) in &language.cells {
                            if rows[i].cell(column).trim().is_empty()
                                && !answer.cells.contains_key(column)
                                && !p.rows[i]
                                    .guessed
                                    .split(';')
                                    .filter_map(|pair| pair.split_once('='))
                                    .any(|(c, v)| {
                                        c.trim() == column
                                            && !v.trim().is_empty()
                                            && v.trim() != value
                                    })
                            {
                                rows[i].set_cell(column, value.clone());
                                rows[i].record_guess(column);
                            }
                        }
                    }
                    // Placing by a pattern the person confirmed: that is the evidence when
                    // they name no other.
                    self.behaviour.confirm(
                        &mut rows[i],
                        answer,
                        at.is_empty(),
                        self.behaviour.placing_evidence(evidence),
                        None,
                        &p.naming,
                    )?;
                }
                Ok(chosen)
            }
            api::MappingEdit::Unplace { tags } => {
                let reason = self.screens.placing_undone.clone();
                let mut undone = Vec::new();
                for tag in tags {
                    let i = index(tag).ok_or(api::Error::NotFound)?;
                    if MappingStatus::parse(&rows[i].status) == Some(MappingStatus::Confirmed)
                        && !is_unsure(&rows[i])
                    {
                        self.behaviour.doubt(&mut rows[i], &reason);
                        undone.push(i);
                    }
                }
                if undone.is_empty() {
                    return Err(api::Error::NotFound);
                }
                Ok(undone)
            }
            _ => Ok(Vec::new()),
        }
    }
}

/// What the dictionary and the naming pack read in one value of the measure position, the
/// way the pre-fill reads a tag's own name: its measure (or only its sort, PV a reading) and
/// the one unit the dictionary has for it.
fn measure_of(
    ontology: &kyubi_context::mapping_ontology::Ontology,
    schema: &kyubi_context::mapping_schema::MappingSchema,
    value: &str,
) -> Option<api::MeasureProposal> {
    let known = kyubi_context::mapping_prefill::Known::default();
    let variable = kyubi_adapter_contract::discovery::BrowseVariable {
        node: value.to_owned(),
        name: value.to_owned(),
        display_name: value.to_owned(),
        path: vec![value.to_owned()],
        parent_type: None,
        suggested: kyubi_core::PayloadEncoding::Json,
        names: None,
    };
    let mut row = RawMappingRow::default();
    kyubi_context::mapping_prefill::Prefill::new(ontology, &[], &known, schema)
        .fill_row(&mut row, &variable, None);
    let targets = &schema.namer().data().targets;
    let unit = Some(row.cell(&targets.units).to_owned()).filter(|u| !u.is_empty());
    let property = row.cell(&targets.property);
    let sort = match ontology.sort_field() {
        "" => "",
        field => row.cell(field),
    };
    let (measure, reason) = match (property.is_empty(), sort.is_empty()) {
        (false, _) => (
            property,
            format!("the dictionary reads {property} in {value}"),
        ),
        (true, false) => (sort, format!("the naming pack reads {value} as a {sort}")),
        (true, true) => return None,
    };
    Some(api::MeasureProposal {
        measure: measure.to_owned(),
        unit,
        reason,
    })
}
