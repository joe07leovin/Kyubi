//! One unchanged read-only business contract. Packages supply only simulator
//! mutations and acquisition; assertions and retained-delivery tests live here.
use crate::{
    business_reader::Limits,
    delivery::DeliveryError,
    mapping::{FieldCause, JsonMapping},
    outbox::Outbox,
    plugin::read::DecodedPage,
    traversal::{RetainedPage, traverse},
};
/// Semantic mutations; field names/values remain in the package fixture.
#[derive(Clone, Copy, Debug)]
pub enum Case {
    /// An unknown source field must remain raw and visibly unmapped.
    Unmapped,
    /// Rename is a proposal, not a change to the existing mapping.
    Renamed,
    /// Removed fields leave older raw records readable.
    Removed,
    /// A JSON type changed.
    Type,
    /// Date presentation changed.
    DateFormat,
    /// Number presentation changed.
    NumberFormat,
    /// Unit presentation changed.
    UnitFormat,
    /// Required field missing.
    Required,
    /// Empty value, never guessed.
    Empty,
    /// Identifier reformatted; exact spelling survives.
    ReformattedId,
    /// Repeat revision recognized.
    DuplicateId,
    /// Two independent sources disagree; neither wins.
    Disagreement,
    /// Source layout changes on the running simulator.
    Layout,
    /// Retained delivery resumes after an ambiguous result and restart.
    Restart,
}
/// Observed source bytes alongside the existing validated page.
pub struct Observation {
    /// Exact HTTP entity bytes supplied by the fixture.
    pub raw: Vec<u8>,
    /// Existing envelope decoder result.
    pub page: DecodedPage,
}
/// Implemented by each package's disposable simulator, never by shared code.
pub trait Fixture {
    /// Package mapping table.
    fn mapping(&self) -> &[u8];
    /// Captured package policy.
    fn limits(&self) -> Result<Limits, String>;
    /// Read the baseline or a mutated record from the live source. `other`
    /// selects another source binding, not a preferred source.
    fn observe(&mut self, mutation: Option<Case>, other: bool) -> Result<Observation, String>;
}
/// Run a named scenario using real decoding, unchanged mappings and the existing
/// SQLite recovery mechanism. WAL durability is separately proven by smoke.
pub fn contract(fixture: &mut impl Fixture, case: Case) -> Result<(), String> {
    let limits = fixture.limits()?;
    let mapping =
        JsonMapping::compile(fixture.mapping(), limits.mapping).map_err(|e| e.to_string())?;
    let original = fixture.observe(None, false)?;
    let old = original
        .page
        .submissions
        .first()
        .ok_or("Missing baseline")?
        .encode()
        .map_err(|e| e.to_string())?;
    let baseline = mapping.inspect(&original.raw).map_err(|e| e.to_string())?;
    if !baseline.proposals.is_empty() {
        return Err("Baseline has unreviewed fields".into());
    }
    let changed = fixture.observe(Some(case), false)?;
    let value = changed
        .page
        .submissions
        .first()
        .ok_or("Mutation lost the record")?;
    if value.payload != changed.raw {
        return Err("Source bytes were changed or dropped".into());
    }
    let report = mapping.inspect(&value.payload).map_err(|e| e.to_string())?;
    if report.raw != changed.raw
        || mapping
            .inspect(&crate::decode(&old).map_err(|e| e.to_string())?.payload)
            .map_err(|e| e.to_string())?
            .mapped
            != baseline.mapped
    {
        return Err("Old records/mapping changed".into());
    }
    let has = |cause| report.proposals.iter().any(|issue| issue.cause == cause);
    let accepted = match case {
        Case::Unmapped => has(FieldCause::Unmapped),
        Case::Renamed | Case::Layout => has(FieldCause::Unmapped) && has(FieldCause::Missing),
        Case::Removed | Case::Required => has(FieldCause::Missing),
        Case::Type => has(FieldCause::Type),
        Case::DateFormat | Case::NumberFormat | Case::UnitFormat | Case::ReformattedId => {
            has(FieldCause::Format)
        }
        Case::Empty => has(FieldCause::Empty),
        Case::DuplicateId | Case::Restart | Case::Disagreement => true,
    };
    if !accepted {
        return Err(format!("Missing explicit cause for {case:?}"));
    }
    if matches!(case, Case::ReformattedId)
        && value.identity.external_id
            == crate::decode(&old)
                .map_err(|e| e.to_string())?
                .identity
                .external_id
    {
        return Err("Reformatted identifier was normalized".into());
    }
    let mut bodies = vec![value.encode().map_err(|e| e.to_string())?];
    if matches!(case, Case::Disagreement) {
        let other = fixture.observe(Some(case), true)?;
        let other = other
            .page
            .submissions
            .first()
            .ok_or("Other system record missing")?;
        if other.identity.instance == value.identity.instance
            || other.identity.external_id != value.identity.external_id
            || other.payload == value.payload
        {
            return Err("Sources were collapsed or disagreement missing".into());
        }
        bodies.push(other.encode().map_err(|e| e.to_string())?);
    }
    if matches!(case, Case::DuplicateId) {
        let repeated = fixture.observe(Some(case), false)?;
        if repeated
            .page
            .submissions
            .first()
            .ok_or("Missing repeat")?
            .encode()
            .map_err(|e| e.to_string())?
            != bodies[0]
        {
            return Err("Repeat identity/content changed".into());
        }
        bodies.push(bodies[0].clone());
    }
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let path = dir.path().join("outbox.db");
    let scope = value.identity.scope.as_str();
    // A disagreement has independent source ownership/outboxes. Never put two
    // source instances into one outbox or choose one as authoritative.
    if matches!(case, Case::Disagreement) {
        for (index, body) in bodies.iter().enumerate() {
            let value = crate::decode(body).map_err(|e| e.to_string())?;
            let mut outbox = Outbox::open(
                &dir.path().join(format!("{index}.db")),
                scope,
                value.identity.instance.as_str(),
                limits.outbox,
            )
            .map_err(|e| e.to_string())?;
            outbox
                .stage([body.as_slice()], None, None)
                .map_err(|e| e.to_string())?;
            if outbox
                .next_pending()
                .map_err(|e| e.to_string())?
                .ok_or("Source missing")?
                .body
                != *body
            {
                return Err("Disagreement lost".into());
            }
        }
        return Ok(());
    }
    let mut outbox = Outbox::open(
        &path,
        scope,
        value.identity.instance.as_str(),
        limits.outbox,
    )
    .map_err(|e| e.to_string())?;
    outbox
        .stage(bodies.iter().map(Vec::as_slice), None, None)
        .map_err(|e| e.to_string())?;
    let pending = outbox
        .next_pending()
        .map_err(|e| e.to_string())?
        .ok_or("No retained record")?;
    let failed = traverse(
        &mut outbox,
        limits.traversal,
        |_| Err(crate::traversal::TraversalError::Source),
        |_| Err(DeliveryError::Uncertain),
        || false,
    );
    if !matches!(
        failed,
        Err(crate::traversal::TraversalError::Delivery(
            DeliveryError::Uncertain
        ))
    ) {
        return Err("Ambiguity disappeared".into());
    }
    drop(outbox);
    let mut outbox = Outbox::open(
        &path,
        scope,
        value.identity.instance.as_str(),
        limits.outbox,
    )
    .map_err(|e| e.to_string())?;
    if outbox
        .next_pending()
        .map_err(|e| e.to_string())?
        .ok_or("Lost restart record")?
        .body
        != pending.body
    {
        return Err("Restart altered retained bytes".into());
    }
    let result=traverse(&mut outbox,limits.traversal,|_|Ok(RetainedPage{bodies:vec![],next_token:None}),|entry| {
        // Fixture-only durable receipt: smoke uses the actual WAL ingress.
        serde_json::to_vec(&serde_json::json!({"version":1,"durable":true,"identity_digest":entry.key.identity.to_string(),"content_digest":entry.key.content.to_string(),"record_ref":{"log":"fixture/raw","seq":1},"record_hash":"ab".repeat(32)})).map_err(|_|DeliveryError::Configuration)
    },||false).map_err(|e|e.to_string())?;
    if result.acknowledged != 1 || outbox.has_page().map_err(|e| e.to_string())? {
        return Err("Recovery lost or repeated a unique record".into());
    }
    Ok(())
}
/// Keep this unchanged in copied packages; every scenario has a test name.
#[macro_export]
macro_rules! business_contract_tests {
    ($fixture:expr) => {
        macro_rules! case {
            ($name:ident,$variant:ident) => {
                #[test]
                fn $name() -> Result<(), String> {
                    $crate::conformance::contract(
                        &mut ($fixture)?,
                        $crate::conformance::Case::$variant,
                    )
                }
            };
        }
        case!(unmapped_field_retained, Unmapped);
        case!(renamed_field_proposed_old_records_readable, Renamed);
        case!(removed_field_proposed_old_records_readable, Removed);
        case!(changed_type_refused_record_retained, Type);
        case!(changed_date_format_refused_record_retained, DateFormat);
        case!(changed_number_format_refused_record_retained, NumberFormat);
        case!(changed_unit_format_refused_record_retained, UnitFormat);
        case!(missing_required_field_record_retained, Required);
        case!(empty_value_record_retained, Empty);
        case!(reformatted_id_exact_and_visible, ReformattedId);
        case!(duplicate_id_recognizable, DuplicateId);
        case!(two_systems_disagree_neither_selected, Disagreement);
        case!(layout_changes_while_running, Layout);
        case!(restart_no_loss_repeat_recognizable, Restart);
    };
}
