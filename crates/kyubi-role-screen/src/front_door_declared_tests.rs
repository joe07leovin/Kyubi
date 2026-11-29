//! Declared items through the real engine: a made-up drawing with far more items than the
//! test plant has machines is uploaded and confirmed, and every item is in the tree; a tag
//! mapped later lands on the same machine; a withdrawal closes what was declared.
use super::*;
use api::Uploads as _;
use base64::Engine as _;
use std::collections::BTreeSet;

const HALL: &str = include_str!("../../../testdata/documents/filter-hall.dexpi.xml");
const ITEMS: usize = 24;

fn upload(ports: &Ports, name: &str, xml: &str) -> String {
    run(ports.upload(
        &person("engineer"),
        api::DocumentUpload {
            name: name.into(),
            kind: Some("dexpi".into()),
            from: None,
            content: base64::engine::general_purpose::STANDARD.encode(xml.as_bytes()),
        },
    ))
    .unwrap()
    .version
}

/// The machines as the Model › Plant screen is answered them.
fn machines(ports: &Ports) -> Vec<api::MachineView> {
    match ports
        .look_now(
            api::LookQuery::Machines {
                after: None,
                limit: NonZeroUsize::new(200).unwrap(),
            },
            budget(),
        )
        .unwrap()
    {
        api::LookReply::Machines(view) => {
            assert_eq!(view.total as usize, view.page.items.len(), "one page");
            view.page.items
        }
        other => panic!("{other:?}"),
    }
}

fn named<'a>(machines: &'a [api::MachineView], label: &str) -> &'a api::MachineView {
    machines
        .iter()
        .find(|m| m.node.label == label)
        .unwrap_or_else(|| panic!("no machine {label}"))
}

/// A plant with two mapped machines, and the drawing: its 24 invented items plus those two
/// machines under their own names, tied by one more pipe.
fn plant_and_drawing(dir: &Path) -> (Arc<Ports>, Vec<api::MachineView>, String) {
    plant_and_drawing_with_config(stored_prefill(dir))
}

fn plant_and_drawing_with_config(config: PathBuf) -> (Arc<Ports>, Vec<api::MachineView>, String) {
    crate::ask_setup::data_keys(&config);
    let ports = ports(&config);
    confirm_two_machines(&ports);
    let before = machines(&ports);
    assert!(before.len() >= 2 && before.len() < ITEMS);
    let (a, b) = (&before[0].node.label, &before[1].node.label);
    let xml = HALL.replace(
        "</PlantModel>",
        &format!(
            "<Equipment ID='EQ-A' TagName='{a}'/><Equipment ID='EQ-B' TagName='{b}'/>\
             <Connection ID='C-AB' FromID='EQ-A' ToID='EQ-B'/></PlantModel>"
        ),
    );
    let version = upload(&ports, "filter-hall.dexpi.xml", &xml);
    (ports, before, version)
}

fn decide(ports: &Ports, version: &str, confirmed: bool) {
    let doc = shown(ports, version);
    ports
        .decide_document(version, confirmed, "engineer", doc.digest, AT)
        .unwrap();
}

/// A drawing confirmed the way it was before 2026-11-29, with its pipes left waiting one by
/// one: what a site that confirmed a drawing then still holds, and how the waiting
/// proposals behave.
fn decide_leaving_pipes(ports: &Ports, version: &str) {
    let doc = shown(ports, version);
    ports
        .documents
        .decide(
            version,
            true,
            "engineer",
            doc.digest,
            AT,
            &ports.filing_targets(),
        )
        .unwrap();
    ports.declare_items("engineer", AT).unwrap();
}

fn proposals_until(
    ports: &Ports,
    ready: impl Fn(&api::LinkProposalsView) -> bool,
) -> api::LinkProposalsView {
    let mut waiting = link_proposals(ports);
    for _ in 0..1200 {
        if ready(&waiting) {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
        waiting = link_proposals(ports);
    }
    waiting
}

/// Review and apply a decision on a waiting relationship; whether it was kept.
fn decide_link(ports: &Ports, digest: api::Digest, proposal: &api::Name, approve: bool) -> bool {
    let change = link_change(
        digest,
        api::RelationshipChange::DecideRelationship {
            proposal: proposal.clone(),
            approve,
            because: None,
        },
    );
    let done: Result<api::Progress, api::Error> = run(async {
        let digest = review(ports, &person("engineer"), change).await?;
        apply(ports, &person("engineer"), digest).await
    });
    matches!(done, Ok(api::Progress::Complete { .. }))
}

#[test]
fn a_decision_sealed_before_a_stop_has_its_items_declared_at_the_next_start() {
    let dir = TempDir::new().unwrap();
    let (ports, before, version) = plant_and_drawing(dir.path());
    let doc = shown(&ports, &version);
    // The decision alone, as when the program stops before its declarations are sealed.
    ports
        .documents
        .decide(
            &version,
            true,
            "engineer",
            doc.digest,
            AT,
            &ports.filing_targets(),
        )
        .unwrap();
    assert_eq!(machines(&ports).len(), before.len());
    let config = ports.config.clone();
    stop(ports);
    let reopened = self::ports(&config);
    let mut now = machines(&reopened);
    for _ in 0..1200 {
        if now.len() == before.len() + ITEMS {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
        now = machines(&reopened);
    }
    assert_eq!(now.len(), before.len() + ITEMS, "every item is in the tree");
    // A second start finds nothing more to do: no machine is added or lost.
    let config = reopened.config.clone();
    stop(reopened);
    let again = self::ports(&config);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(machines(&again).len(), before.len() + ITEMS);
    stop(again);
}

#[test]
fn every_item_of_a_confirmed_drawing_is_in_the_tree_and_two_declared_items_can_be_related() {
    let dir = TempDir::new().unwrap();
    let (ports, before, version) = plant_and_drawing(dir.path());
    assert!(
        before
            .iter()
            .all(|m| m.presence == api::Presence::Undeclared)
    );
    let doc = shown(&ports, &version);
    assert_eq!(
        doc.proposed
            .iter()
            .filter(|k| k.starts_with("item-machine:"))
            .count(),
        2,
        "the two machines the plant has are matched by name; nothing else is"
    );
    // Read and not confirmed: the tree is as it was.
    assert_eq!(machines(&ports), before);
    decide(&ports, &version, true);
    let after = machines(&ports);
    assert_eq!(
        after.len(),
        before.len() + ITEMS,
        "every item is in the tree"
    );
    // A reader in another process (the generator, an output) sees the decision and every
    // declaration at once: the recorded head covers them, not only the writer's memory.
    let log = kyubi_collector::log_view::open(
        &kyubi_collector::state::dir(&ports.config).join("documents-log"),
        &std::sync::Arc::new(kyubi_documents::owners()),
    )
    .unwrap();
    assert_eq!(log.acked_head().unwrap(), log.durable_head().unwrap());
    let declared = log
        .rows_since_blocking(None, kyubi_core::Limit::new(10_000).unwrap())
        .unwrap()
        .iter()
        .filter(|row| {
            matches!(
                row.open::<kyubi_documents::DocumentRecord>(),
                Some(Ok(kyubi_documents::DocumentRecord::ItemDeclared(_)))
            )
        })
        .count();
    assert_eq!(declared, ITEMS);
    // The machines the plant had keep their identity and everything else about them. The
    // two the drawing names are now named by a source as well as measured.
    for (at, machine) in before.iter().enumerate() {
        let now = after.iter().find(|m| m.node.id == machine.node.id).unwrap();
        let presence = if at < 2 {
            api::Presence::Measured
        } else {
            api::Presence::Undeclared
        };
        assert_eq!(
            now,
            &api::MachineView {
                presence,
                ..machine.clone()
            },
            "{} changed",
            machine.node.label
        );
    }
    let declared: Vec<_> = after
        .iter()
        .filter(|m| m.presence == api::Presence::DeclaredOnly)
        .collect();
    assert_eq!(declared.len(), ITEMS);
    // Known, not measured: no tag, no source, and where the rule puts an item whose source
    // gives no place, in one group named after the document.
    let group = &declared[0].place;
    assert!(group.contains("filter-hall"), "{group}");
    assert!(before.iter().all(|m| &m.place != group));
    assert!(
        declared
            .iter()
            .all(|m| m.node.measures == 0 && m.sources.is_empty() && &m.place == group)
    );
    // Its type is the dictionary's number for the source's own word, shown by that
    // dictionary's name for the number; a word the dictionary does not know is no type.
    let p = ports.prepared().unwrap();
    let dictionary = p.dictionary.as_ref().unwrap();
    let tank = dictionary.concept_named_by("dexpi", "Tank").unwrap().0;
    assert_eq!(
        named(&after, "t-302").kind.as_deref(),
        dictionary.equipment_class(tank.get())
    );
    assert!(named(&after, "t-302").kind.is_some());
    assert_eq!(named(&after, "f-321").kind, None);
    // A declared machine opens like any other: no signals yet, and no error.
    let pump = named(&after, "p-311").node.clone();
    let filter = named(&after, "f-321").node.clone();
    match ports
        .look_now(
            api::LookQuery::Measures {
                parent: pump.id.clone(),
                after: None,
                limit: NonZeroUsize::new(10).unwrap(),
            },
            budget(),
        )
        .unwrap()
    {
        api::LookReply::Measures(view) => {
            assert_eq!(view.total, 0);
            assert_eq!(
                view.machine.map(|m| m.presence),
                Some(api::Presence::DeclaredOnly)
            );
        }
        other => panic!("{other:?}"),
    }
    // The drawing's pipes between two declared items are approved with the drawing (the
    // owner, 2026-11-29), each the confirming person's own claim; none waits.
    assert!(
        relationships_of(&ports, &pump.id)
            .links_out
            .iter()
            .any(|link| link.node.id == filter.id),
        "the pipe from P-311 to F-321 is approved with its drawing"
    );
    assert_eq!(link_proposals(&ports).total, 0);
    // An item never relates to itself, whatever the drawing says.
    let paths = ports.prepared().unwrap().paths.clone();
    assert!(
        ports
            .confirmed_links()
            .unwrap()
            .iter()
            .all(|link| link.from != link.to)
    );
    assert!(!paths.is_empty());
    // The declarations are in the log, not in memory: a restart shows the same tree.
    stop(ports);
    let reopened = self::ports(&dir.path().join("channels.toml"));
    shown(&reopened, &version);
    assert_eq!(machines(&reopened), after);
}

/// Map one more tag of the demo plant to the machine at `area`/`unit`/`equipment`.
fn map_a_tag_to(ports: &Ports, place: &[(String, String)], class: &str) {
    let view = unsure(ports);
    let clean: Vec<api::TagRef> = view
        .page
        .items
        .iter()
        .filter(|item| item.problems.is_empty())
        .map(|item| item.tag.clone())
        .collect();
    let mut refused = Vec::new();
    for tag in clean {
        let now = unsure(ports);
        let p = ports.prepared().unwrap();
        let row = p
            .rows
            .iter()
            .find(|r| r.device == tag.device && r.address == tag.address)
            .unwrap();
        let levels = p.context.pack.levels.clone().unwrap_or_default();
        let mut cells: BTreeMap<String, String> = levels
            .iter()
            .map(|l| l.field.clone().unwrap_or_else(|| l.id.clone()))
            .filter(|f| !row.cell(f).is_empty())
            .map(|f| (f.clone(), row.cell(&f).to_owned()))
            .collect();
        // The levels a tag fills itself; what the site has one value for is not a cell.
        for level in p.context.place_levels().iter().filter(|l| l.per_tag) {
            if let Some((_, segment)) = place.iter().find(|(id, _)| id == &level.id) {
                cells.insert(level.field.clone(), segment.clone());
            }
        }
        cells.insert("equipment_class".to_owned(), class.to_owned());
        let done: Result<api::Progress, api::Error> = run(async {
            let digest = review(
                ports,
                &person("operator"),
                change(
                    now.view,
                    api::MappingEdit::Correct {
                        tag,
                        cells,
                        evidence: String::new(),
                    },
                ),
            )
            .await?;
            apply(ports, &person("operator"), digest).await
        });
        if matches!(done, Ok(api::Progress::Complete { .. })) {
            return;
        }
        refused.push(done);
    }
    panic!("no tag of the demo plant could be mapped there: {refused:?}");
}

#[test]
fn a_tag_mapped_later_to_a_declared_machine_is_the_same_machine_and_a_withdrawal_closes_the_rest() {
    let dir = TempDir::new().unwrap();
    let (ports, before, version) = plant_and_drawing(dir.path());
    decide_leaving_pipes(&ports, &version);
    let declared = machines(&ports);
    let tank = named(&declared, "t-302").clone();
    let pump = named(&declared, "p-313").clone();
    assert_eq!(tank.presence, api::Presence::DeclaredOnly);
    let waiting = proposals_until(&ports, |view| {
        view.items
            .iter()
            .any(|item| item.from.id == tank.node.id && item.to.id == pump.node.id)
    });
    let proposal = waiting
        .items
        .iter()
        .find(|item| item.from.id == tank.node.id && item.to.id == pump.node.id)
        .unwrap();
    assert!(decide_link(&ports, waiting.digest, &proposal.id, true));
    // A tag is mapped to the place and the name the declaration holds.
    let place = ports.prepared().unwrap().paths[&tank.node.id].clone();
    map_a_tag_to(&ports, &place, tank.kind.as_deref().unwrap());
    let mapped = machines(&ports);
    let paths = ports.prepared().unwrap().paths.clone();
    let strangers: Vec<_> = mapped
        .iter()
        .filter(|m| !declared.iter().any(|d| d.node.id == m.node.id))
        .map(|m| &paths[&m.node.id])
        .collect();
    assert_eq!(
        mapped.len(),
        declared.len(),
        "the same machine, not a second one: {strangers:?} beside {place:?}"
    );
    let now = named(&mapped, "t-302");
    assert_eq!(now.presence, api::Presence::Measured);
    assert_eq!(now.node.id, tank.node.id, "its identity");
    assert_eq!(now.place, tank.place, "its position");
    assert_eq!(ports.prepared().unwrap().paths[&now.node.id], place);
    assert!(now.node.measures >= 1 && !now.sources.is_empty());
    assert_eq!(
        relationships_of(&ports, &now.node.id).links_out[0].node.id,
        pump.node.id,
        "its relationships"
    );
    // The source is withdrawn. What only it said is gone from the tree; the machine a tag
    // is mapped to stays, with its identity, now declared by no source.
    decide(&ports, &version, false);
    let left = machines(&ports);
    assert_eq!(left.len(), before.len() + 1);
    let now = named(&left, "t-302");
    assert_eq!(
        (now.presence, &now.node.id),
        (api::Presence::Undeclared, &tank.node.id)
    );
    assert!(left.iter().all(|m| m.presence == api::Presence::Undeclared));
    // The relationship to a machine that is gone stays sealed and is not shown; no look fails.
    assert_eq!(ports.confirmed_links().unwrap().len(), 1);
    assert!(relationships_of(&ports, &now.node.id).links_out.is_empty());
    // History stays readable: each closed declaration with who closed it and when.
    let (closed, by) = ports
        .documents
        .with_filed_documents(|documents| {
            let (closed, not_kept) = documents.closed_declarations();
            let closed: Vec<_> = closed.cloned().collect();
            assert_eq!(not_kept, 0);
            (closed.len(), closed[0].by.clone())
        })
        .unwrap();
    assert_eq!((closed, by.as_str()), (ITEMS, "engineer"));
    // Confirmed again, the same machines come back under the same identities.
    decide(&ports, &version, true);
    let again = machines(&ports);
    assert_eq!(again.len(), declared.len());
    assert_eq!(named(&again, "p-313").node.id, pump.node.id);
    assert_eq!(named(&again, "t-302").presence, api::Presence::Measured);
}

#[test]
fn a_source_withdrawn_while_a_relationship_to_its_item_is_being_confirmed_refuses_the_confirmation()
{
    let dir = TempDir::new().unwrap();
    let (ports, _, version) = plant_and_drawing(dir.path());
    decide_leaving_pipes(&ports, &version);
    let all = machines(&ports);
    let (pump, filter) = (
        named(&all, "p-311").node.id.clone(),
        named(&all, "f-321").node.id.clone(),
    );
    let between = |item: &api::LinkProposalView| item.from.id == pump && item.to.id == filter;
    let waiting = proposals_until(&ports, |view| view.items.iter().any(between));
    let proposal = waiting
        .items
        .iter()
        .find(|item| between(item))
        .unwrap()
        .id
        .clone();
    // The person has the approval checked and ready to apply...
    let ready = run(review(
        &ports,
        &person("engineer"),
        link_change(
            waiting.digest,
            api::RelationshipChange::DecideRelationship {
                proposal: proposal.clone(),
                approve: true,
                because: None,
            },
        ),
    ))
    .unwrap();
    // ...and the drawing is withdrawn before they do.
    decide(&ports, &version, false);
    let applied = run(apply(&ports, &person("engineer"), ready));
    assert!(
        !matches!(applied, Ok(api::Progress::Complete { .. })),
        "{applied:?}"
    );
    assert!(ports.confirmed_links().unwrap().is_empty());
    // Asked again on what they saw, it is refused the same way: nothing is sealed for a
    // machine that is gone.
    assert!(!decide_link(&ports, waiting.digest, &proposal, true));
    assert!(ports.confirmed_links().unwrap().is_empty());
    assert!(
        machines(&ports)
            .iter()
            .all(|m| m.presence == api::Presence::Undeclared)
    );
}

#[test]
fn a_hostile_drawing_declares_only_what_is_sound_and_never_ties_a_machine_to_itself() {
    let dir = TempDir::new().unwrap();
    let config = stored_prefill(dir.path());
    crate::ask_setup::data_keys(&config);
    let ports = ports(&config);
    confirm_two_machines(&ports);
    let before = machines(&ports);
    let long = "L".repeat(200);
    let xml = format!(
        "<PlantModel>\
         <Equipment ID='EQ-X1' TagName='X-900'/><Equipment ID='EQ-X2' TagName='X-900'/>\
         <Connection ID='C-SAME' FromID='EQ-X1' ToID='EQ-X2'/>\
         <Connection ID='C-OWN' FromID='EQ-X1' ToID='EQ-X1'/>\
         <Equipment ID='EQ-D' TagName='D-1'/><Equipment ID='EQ-D' TagName='D-2'/>\
         <Equipment ID='EQ-L' TagName='{long}'/>\
         <Equipment ID='EQ-OK' TagName='K-1'/>\
         <Connection ID='C-OK' FromID='EQ-OK' ToID='EQ-X1'/>\
         </PlantModel>"
    );
    let version = upload(&ports, "hostile.dexpi.xml", &xml);
    decide(&ports, &version, true);
    let after = machines(&ports);
    // Two items under one name are one machine; the item whose identifier the file uses
    // twice and the one whose name is too long are not declared, and nothing is cut.
    let new: Vec<&str> = after
        .iter()
        .filter(|m| !before.iter().any(|b| b.node.id == m.node.id))
        .map(|m| m.node.label.as_str())
        .collect();
    assert_eq!(new, ["k-1", "x-900"]);
    let declared = ports
        .documents
        .with_filed_documents(|documents| documents.declared().count())
        .unwrap();
    assert_eq!(declared, 3, "X-900 twice and K-1");
    // The one sound tie is approved with the drawing; the tie between two items that are one machine and the
    // tie of an item to itself make nothing.
    let (sound, same) = (
        named(&after, "k-1").node.id.clone(),
        named(&after, "x-900").node.id.clone(),
    );
    let ties = &relationships_of(&ports, &sound).links_out;
    assert_eq!(ties.len(), 1, "{ties:?}");
    assert_eq!(ties[0].node.id, same);
    assert!(
        ports
            .confirmed_links()
            .unwrap()
            .iter()
            .all(|link| link.from != link.to)
    );
}

#[test]
fn a_drawing_confirmed_before_its_pipes_were_approved_with_it_has_them_approved_at_the_next_start()
{
    let dir = TempDir::new().unwrap();
    let (ports, _, version) = plant_and_drawing(dir.path());
    decide_leaving_pipes(&ports, &version);
    let waiting = proposals_until(&ports, |view| view.total > 0);
    assert!(waiting.total > 0);
    assert!(ports.confirmed_links().unwrap().is_empty());
    let config = ports.config.clone();
    stop(ports);
    let reopened = self::ports(&config);
    let mut links = reopened.confirmed_links().unwrap();
    // Startup publishes each approved pipe in order. Wait for the final pipe.
    for _ in 0..1200 {
        if links.len() >= waiting.total as usize {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
        links = reopened.confirmed_links().unwrap();
    }
    assert_eq!(links.len(), waiting.total as usize);
    assert_eq!(link_proposals(&reopened).total, 0);
    // A second start approves nothing more.
    assert_eq!(reopened.approve_confirmed_drawings().unwrap(), 0);
    stop(reopened);
}

/// Owner flow: the normal confirm path seals the drawing; an independent generator read
/// sees all its machines and pipes and emits their real FUXA files.
#[test]
fn owner_flow_drawing_confirm_machines_pipes_and_fuxa_set() {
    use kyubi_adapter_contract::{
        adapter_source::{WireChannel, WireProtocol},
        connection_setup::SetupDraft,
        installed_sources::InstalledConnection,
    };
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    let channels = kyubi_collector::workspace::load(&config).unwrap();
    assert!(kyubi_collector::workspace::sources(&channels).is_empty());
    let catalog = kyubi_base::mapping_import::configured_channels(&channels, true).unwrap();
    let first = catalog.first().unwrap();
    // The screen's demo mode alone does not configure a source for an independent reader.
    // Persist the same complete catalogue before importing; no demo exception in the generator.
    let source = InstalledConnection {
        resource: Default::default(),
        id: first.device.to_string(),
        adapter: first.adapter.clone(),
        version: "1.0.0".into(),
        digest: "ab".repeat(32),
        runtime: None,
        enabled: true,
        settings: SetupDraft {
            adapter: first.adapter.clone(),
            values: BTreeMap::new(),
        },
        channels: catalog
            .iter()
            .map(|channel| WireChannel {
                protocol: WireProtocol {
                    namespace: channel.adapter.clone(),
                },
                address: channel.address.to_string(),
                encoding: channel.encoding.name().into(),
                settings: BTreeMap::new(),
            })
            .collect(),
        policy: kyubi_config::input::parse_toml(kyubi_config::installed_sources::DEFAULTS).unwrap(),
    };
    let mut document: toml::Value =
        toml::from_str(&std::fs::read_to_string(&config).unwrap()).unwrap();
    document.as_table_mut().unwrap().insert(
        "source".into(),
        toml::Value::try_from(vec![source]).unwrap(),
    );
    std::fs::write(&config, toml::to_string(&document).unwrap()).unwrap();
    let config = stored_prefill_with(dir.path(), config);
    let (ports, before, version) = plant_and_drawing_with_config(config.clone());
    let prepared = ports.prepared().unwrap();
    let confirmed: Vec<_> = prepared
        .rows
        .iter()
        .filter(|row| {
            kyubi_context::mapping_rules::MappingStatus::parse(&row.status)
                == Some(kyubi_context::mapping_rules::MappingStatus::Confirmed)
        })
        .cloned()
        .collect();
    // Diagnose the original four problems without accepting orphaned mappings: with the
    // old empty catalogue each confirmed row fails only for its unconfigured address.
    let missing =
        kyubi_context::context_mapping::check(&prepared.context, &[], &confirmed).unwrap_err();
    assert_eq!(missing.len(), confirmed.len(), "{missing:?}");
    assert!(
        missing.iter().all(|problem| matches!(&problem.kind,
        kyubi_context::mapping_rules::MappingProblemKind::Context { field, reason }
            if field == "address" && reason == "channel is not configured")),
        "{missing:?}"
    );
    eprintln!("original unconfigured-catalogue mapping problems: {missing:?}");
    let channels = kyubi_collector::workspace::load(&config).unwrap();
    let checked = kyubi_context::context_mapping::check(
        &channels.context,
        &kyubi_collector::workspace::sources(&channels),
        &confirmed,
    );
    assert!(checked.is_ok(), "configured test site mapping: {checked:?}");
    assert_eq!(
        kyubi_role_generate::views(&config).unwrap().machines.len(),
        before.len()
    );
    decide(&ports, &version, true);
    let model = kyubi_role_generate::views(&config).unwrap();
    assert_eq!(model.machines.len(), before.len() + ITEMS);
    assert!(
        !model.relations.is_empty(),
        "the confirmed drawing's pipes must reach the generator"
    );
    let out = dir.path().join("fuxa-owner-flow");
    let packs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../generate");
    // The FUXA pack reads a selected output (its broker, topics and keys); the output's own
    // answer is proven in the MQTT package's tests, so it is stated here as that answer.
    let mut screen = model.clone();
    screen.outputs = Some(
        [
            ("endpoint_host", "127.0.0.1"),
            ("endpoint_port", "8883"),
            ("endpoint_tls", "true"),
            ("root", "kokonoe"),
            ("suffix", "state"),
            ("field_value", "value"),
            ("field_source_time", "source_time"),
        ]
        .into_iter()
        .map(|(role, name)| (role.to_owned(), name.to_owned()))
        .collect(),
    );
    assert!(
        kyubi_role_generate::write_model_set(&screen, &packs, "fuxa-process", &out).unwrap() > 0
    );
    let site: serde_json::Value =
        serde_json::from_slice(&std::fs::read(out.join("site.json")).unwrap()).unwrap();
    let generated: BTreeSet<_> = site["machines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_str().unwrap())
        .collect();
    let expected: BTreeSet<_> = model.machines.iter().map(|item| item.id.as_str()).collect();
    assert_eq!(
        generated, expected,
        "every declared-only machine must be emitted too"
    );
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(out.join("generated-set.json")).unwrap()).unwrap();
    let expected_edges: BTreeSet<_> = model
        .relations
        .iter()
        .map(|edge| (edge.from.clone(), edge.to.clone(), edge.kind.clone()))
        .collect();
    let mut rendered_edges = BTreeSet::new();
    let mut rendered_machines = BTreeSet::new();
    let mut glyphs = 0;
    for file in manifest["files"].as_array().unwrap() {
        let relative = file["path"].as_str().unwrap();
        let path = out.join(relative);
        if path.file_name().and_then(|name| name.to_str()) != Some("area.json") {
            continue;
        }
        let area: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let svg = std::fs::read_to_string(path.with_extension("svg")).unwrap();
        let members = area["machines"].as_array().unwrap();
        // A machine appears in its own area and ancestor overview pages. Check every
        // occurrence's SVG, then compare unique identities, not all-page glyph totals.
        assert_eq!(svg.matches("<use ").count(), members.len(), "{relative}");
        glyphs += members.len();
        let mut page_machines = BTreeSet::new();
        for machine in members {
            let id = machine["id"].as_str().unwrap();
            assert!(generated.contains(id), "unexpected rendered machine {id}");
            assert!(
                page_machines.insert(id),
                "duplicate machine {id} in {relative}"
            );
            let xid = machine["xid"].as_str().unwrap();
            let caption = format!("<tspan id=\"caption-{xid}\"/>");
            assert_eq!(
                svg.matches(caption.as_str()).count(),
                1,
                "{id} in {relative}"
            );
            let prefix = svg.split_once(caption.as_str()).unwrap().0;
            let block = &prefix[prefix.rfind("<g transform=\"translate(").unwrap()..];
            let glyph = machine["glyph"].as_str().unwrap();
            assert!(
                block.contains(&format!("<use xlink:href=\"#{glyph}\"")),
                "machine {id} must have its own glyph in {relative}"
            );
            rendered_machines.insert(id.to_owned());
        }
        let edges = area["edges"].as_array().unwrap();
        let mut page_edges = BTreeSet::new();
        for edge in edges {
            let key = (
                edge["from"].as_str().unwrap().to_owned(),
                edge["to"].as_str().unwrap().to_owned(),
                edge["kind"].as_str().unwrap().to_owned(),
            );
            assert!(
                expected_edges.contains(&key),
                "unexpected pipe {key:?} in {relative}"
            );
            assert!(
                page_edges.insert(key.clone()),
                "duplicate pipe {key:?} in {relative}"
            );
            rendered_edges.insert(key);
        }
        // Pipe elements precede machine groups and follow symbol definitions; do not count
        // a symbol's internal paths. Overview pages legitimately show the same pipe again.
        let routes = svg
            .split_once("</defs>")
            .unwrap()
            .1
            .split("<g transform=")
            .next()
            .unwrap();
        assert_eq!(
            routes.matches("<path ").count() + routes.matches("<polyline ").count(),
            edges.len(),
            "every pipe in {relative} must have its rendered path"
        );
    }
    assert_eq!(
        rendered_machines,
        expected
            .into_iter()
            .map(str::to_owned)
            .collect::<BTreeSet<_>>(),
        "every measured or declared-only machine must actually be drawn"
    );
    assert_eq!(
        rendered_edges, expected_edges,
        "every confirmed pipe must reach a generated process view"
    );
    eprintln!(
        "FUXA: {} unique machines, {glyphs} page glyphs, {} unique pipes",
        rendered_machines.len(),
        rendered_edges.len()
    );
    assert!(
        out.join("project.sql").is_file(),
        "the FUXA import must be produced"
    );
    stop(ports);
}
