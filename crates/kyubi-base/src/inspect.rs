//! Browser adapter over the existing detached WAL reader. No repair, sealing or protocol sessions.
use kyubi_adapter_contract::inspect::*;
use kyubi_business::business::BusinessObservation;
use kyubi_business::business_action_audit::BusinessActionAudit;
use kyubi_business::business_execution::BusinessExecutionRecord;
use kyubi_command_contract::command_execution::ExecutionEvent;
use kyubi_core::*;
use kyubi_wal::WalReader;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct BusinessSettings {
    log_dir: PathBuf,
}

struct BusinessIndex {
    capacity: usize,
    through: Option<ChainHead>,
    ids: Vec<SeqId>,
    saturated: bool,
}
impl Default for BusinessIndex {
    fn default() -> Self {
        Self::with_capacity(
            kyubi_collector::settings::bootstrap()
                .runtime
                .inspect_index_capacity
                .get(),
        )
    }
}

fn read_one(reader: &WalReader, id: SeqId) -> Result<Option<Envelope>, InspectError> {
    let after = SeqId::new(id.get() - 1).ok();
    let limit = Limit::new(1).map_err(|e| InspectError::InvalidRequest(e.to_string()))?;
    reader
        .rows_since_blocking(after, limit)
        .map(|rows| rows.into_iter().next().filter(|row| row.id() == id))
        .map_err(|e| InspectError::ReadFailed(e.to_string()))
}

impl BusinessIndex {
    fn with_capacity(capacity: usize) -> Self {
        Self {
            capacity,
            through: None,
            ids: Vec::new(),
            saturated: false,
        }
    }
    fn validate(
        &mut self,
        reader: &WalReader,
        head: Option<ChainHead>,
    ) -> Result<(), InspectError> {
        if let Some(anchor) = self.through {
            let valid = match head {
                Some(head) if head.id() == anchor.id() => head == anchor,
                Some(head) if head.id() > anchor.id() => {
                    read_one(reader, anchor.id())?.is_some_and(|row| row.hash() == anchor.hash())
                }
                _ => false,
            };
            if !valid {
                *self = Self::with_capacity(self.capacity);
                return Err(InspectError::ReadFailed(
                    "Business index no longer matches the WAL. Refresh the page.".into(),
                ));
            }
        }
        Ok(())
    }

    fn remember(&mut self, through: ChainHead, ids: Vec<SeqId>) {
        if self.ids.len() + ids.len() > self.capacity {
            *self = Self {
                saturated: true,
                ..Self::with_capacity(self.capacity)
            };
        } else {
            self.ids.extend(ids);
            self.through = Some(through);
        }
    }

    fn page(
        &self,
        reader: &WalReader,
        after: Option<SeqId>,
        filter: &Filter,
        head: Option<SeqId>,
        policy: kyubi_adapter_contract::configuration::InspectionPolicy,
        // How records are shown: the business resources and the sample sources.
        (resources, samples): (&Resources, &kyubi_adapter_contract::sample_reading::Sources),
    ) -> Result<Option<Page>, InspectError> {
        let Some(anchor) = self.through.filter(|anchor| after < Some(anchor.id())) else {
            return Ok(None);
        };
        let start = self.ids.partition_point(|id| Some(*id) <= after);
        let mut through = anchor.id();
        let mut records = Vec::new();
        for (offset, &id) in self.ids[start..]
            .iter()
            .take(policy.scan_records.get())
            .enumerate()
        {
            let row = read_one(reader, id)?
                .filter(|row| BusinessObservation::is(&row.kind()))
                .ok_or_else(|| {
                    InspectError::ReadFailed(format!("Indexed business record {id} is unavailable"))
                })?;
            let evidence = preview_declared(reader.log(), &row, policy, resources, samples);
            if filter.matches(&evidence) {
                records.push(evidence);
            }
            if records.len() == policy.page_records.get()
                || (offset + 1 == policy.scan_records.get() && start + offset + 1 < self.ids.len())
            {
                through = id;
                break;
            }
        }
        Ok(Some(Page {
            log: reader.log().clone(),
            records,
            head,
            through: Some(through),
            more: head.is_some_and(|head| through < head),
        }))
    }
}

pub(crate) struct Backend {
    config: PathBuf,
    business: bool,
    policy: kyubi_adapter_contract::configuration::InspectionPolicy,
    diagnostics: tracing::Dispatch,
    readers: HashMap<LogKind, WalReader>,
    business_index: BusinessIndex,
    owners: kyubi_core::KindOwners,
    /// The sample sources, read once when the inspector is made.
    samples: kyubi_adapter_contract::sample_reading::Sources,
}
impl Backend {
    pub(crate) fn with_capacity(
        config: &Path,
        capacity: std::num::NonZeroUsize,
        business: bool,
    ) -> Self {
        Self {
            business,
            business_index: BusinessIndex::with_capacity(capacity.get()),
            ..Self::new(config)
        }
    }
    pub(crate) fn with_policy(
        mut self,
        policy: kyubi_adapter_contract::configuration::InspectionPolicy,
    ) -> Self {
        self.policy = policy;
        self
    }
    /// The owners of record kinds the core does not open, from the program.
    pub(crate) fn with_owners(mut self, owners: kyubi_core::KindOwners) -> Self {
        self.owners = owners;
        self
    }
    pub fn new(config: &Path) -> Self {
        Self {
            config: config.into(),
            business: false,
            policy: kyubi_adapter_contract::configuration::InspectionPolicy::default(),
            diagnostics: tracing::dispatcher::get_default(Clone::clone),
            readers: HashMap::new(),
            business_index: BusinessIndex::default(),
            owners: kyubi_core::KindOwners::default(),
            samples: kyubi_adapter_contract::sample_reading::Sources::shipped(),
        }
    }
    fn business_log_dir(&self) -> Result<Option<PathBuf>, InspectError> {
        let path = self.config.with_extension("business.toml");
        match std::fs::read_to_string(&path) {
            Ok(contents) => toml::from_str::<BusinessSettings>(&contents)
                .map(|settings| Some(settings.log_dir))
                .map_err(|e| InspectError::InvalidRequest(format!("{}: {e}", path.display()))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(InspectError::ReadFailed(format!("{}: {e}", path.display()))),
        }
    }
    fn reader(&mut self, kind: LogKind) -> Result<&WalReader, InspectError> {
        let diagnostics = self.diagnostics.clone();
        let _guard = tracing::dispatcher::set_default(&diagnostics);
        if !self.readers.contains_key(&kind) {
            let state = kyubi_collector::state::dir(&self.config);
            let path = match kind {
                LogKind::Raw => {
                    let channels = kyubi_collector::channels::Channels::load(&self.config)
                        .map_err(|e| InspectError::Unavailable(e.to_string()))?;
                    if self.business
                        && let Some(path) = self
                            .business_log_dir()?
                            .or_else(|| channels.business_log_dir.clone())
                    {
                        if path.is_absolute() {
                            path
                        } else {
                            self.config.with_file_name(path)
                        }
                    } else {
                        channels.log_dir()
                    }
                }
                LogKind::Mapping => kyubi_collector::mapping_history::dir_beside(
                    &kyubi_collector::state::store(&self.config),
                ),
                LogKind::Write => state.join("write"),
                _ => {
                    return Err(InspectError::InvalidRequest(
                        "only raw, mapping and write are enabled".into(),
                    ));
                }
            };
            match std::fs::metadata(path.join("MANIFEST")) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    return Err(InspectError::Unavailable(format!(
                        "{} log not present at {}",
                        kind.as_str(),
                        path.display()
                    )));
                }
                Err(e) => return Err(InspectError::ReadFailed(e.to_string())),
                Ok(_) => {}
            }
            let storage = kyubi_collector::settings::effective(&self.config)
                .map_err(|e| InspectError::ReadFailed(format!("{e:#}")))?
                .storage;
            let reader = kyubi_collector::log_view::open_with_policy(&path, storage, &self.owners)
                .map_err(|e| InspectError::ReadFailed(format!("{e:#}")))?;
            if reader.log().kind != kind {
                return Err(InspectError::ReadFailed("foreign log kind".into()));
            }
            self.readers.insert(kind, reader);
        }
        self.readers
            .get(&kind)
            .ok_or_else(|| InspectError::Unavailable("reader missing".into()))
    }
}
impl EvidenceRead for Backend {
    fn page(&mut self, request: &PageRequest) -> Result<Page, InspectError> {
        let policy = self.policy;
        let resources = resources(&self.config)?;
        let filter = Filter::parse_with_policy(&request.query, policy)?;
        let reader = self.reader(request.kind)?.clone();
        if request
            .expected
            .as_ref()
            .is_some_and(|log| log != reader.log())
        {
            return Err(InspectError::Unavailable(
                "referenced chain is not this workspace's log".into(),
            ));
        }
        let durable_head = reader
            .durable_head()
            .map_err(|e| InspectError::ReadFailed(e.to_string()))?;
        let head = durable_head.map(|h| h.id());
        let indexed = self.business
            && request.kind == LogKind::Raw
            && request.query.split_whitespace().any(|term| {
                term.strip_prefix("kind:")
                    .is_some_and(|kind| kind.eq_ignore_ascii_case("businessobservation"))
                    || term.starts_with("entity:")
            })
            && !self.business_index.saturated;
        if indexed {
            self.business_index.validate(&reader, durable_head)?;
            if let Some(page) = self.business_index.page(
                &reader,
                request.after,
                &filter,
                head,
                policy,
                (&resources, &self.samples),
            )? {
                return Ok(page);
            }
        }
        let extend = indexed && request.after == self.business_index.through.map(|h| h.id());
        let mut through = request.after;
        let samples = &self.samples;
        let mut records = Vec::new();
        let mut scanned = 0;
        let mut additions = Vec::new();
        let mut checkpoint = None;
        reader
            .visit_since_blocking(request.after, |row| {
                if head.is_none_or(|head| row.id() > head) {
                    return false;
                }
                scanned += 1;
                through = Some(row.id());
                let business = BusinessObservation::is(&row.kind());
                if extend {
                    checkpoint = Some(ChainHead::of(&row));
                    if business {
                        additions.push(row.id());
                    }
                }
                if !indexed || business {
                    let evidence =
                        preview_declared(reader.log(), &row, policy, &resources, samples);
                    if filter.matches(&evidence) {
                        records.push(evidence);
                    }
                }
                scanned < policy.scan_records.get() && records.len() < policy.page_records.get()
            })
            .map_err(|e| InspectError::ReadFailed(e.to_string()))?;
        if let Some(checkpoint) = checkpoint {
            self.business_index.remember(checkpoint, additions);
        }
        Ok(Page {
            log: reader.log().clone(),
            records,
            head,
            through,
            more: head.is_some_and(|head| through.is_none_or(|at| at < head)),
        })
    }
    fn head(&mut self, kind: LogKind) -> Result<Option<SeqId>, InspectError> {
        self.reader(kind)?
            .durable_head()
            .map(|h| h.map(|h| h.id()))
            .map_err(|e| InspectError::ReadFailed(e.to_string()))
    }
}
fn clipped(
    value: impl std::fmt::Display,
    policy: kyubi_adapter_contract::configuration::InspectionPolicy,
) -> String {
    {
        let mut out = String::new();
        for c in value.to_string().chars() {
            let c = if c.is_control() { ' ' } else { c };
            if out.len() + c.len_utf8() > policy.detail_text_max_bytes.get() {
                break;
            }
            out.push(c);
        }
        out
    }
}
// Bounded structural presentation for any JSON business adapter; no vendor field assumptions.
fn structured_fields(
    value: &serde_json::Value,
    policy: kyubi_adapter_contract::configuration::InspectionPolicy,
    fields: &mut Vec<(String, String)>,
) {
    use std::collections::VecDeque;
    let mut pending = VecDeque::from([(String::new(), value)]);
    let budget = policy.page_records.get();
    let mut visited = 0usize;
    while let Some((path, value)) = pending.pop_front() {
        if visited >= budget {
            fields.push((
                "Structured preview".into(),
                "Field preview budget reached; original evidence is retained".into(),
            ));
            break;
        }
        visited += 1;
        let remaining = budget.saturating_sub(visited + pending.len());
        match value {
            serde_json::Value::Object(object) => {
                for (key, value) in object.iter().take(remaining) {
                    pending.push_back((
                        if path.is_empty() {
                            key.clone()
                        } else {
                            format!("{path} / {key}")
                        },
                        value,
                    ));
                }
                if object.len() > remaining {
                    fields.push((
                        "Structured preview".into(),
                        "Additional fields omitted by configured preview budget".into(),
                    ));
                }
            }
            serde_json::Value::Array(array) => {
                for (index, value) in array.iter().take(remaining).enumerate() {
                    pending.push_back((format!("{path} / {index}"), value));
                }
                if array.len() > remaining {
                    fields.push((
                        clipped(&path, policy),
                        format!("{} array entries; preview bounded", array.len()),
                    ));
                }
            }
            serde_json::Value::String(text) => {
                fields.push((clipped(&path, policy), clipped(text, policy)))
            }
            serde_json::Value::Null => fields.push((clipped(&path, policy), "Not supplied".into())),
            other => fields.push((clipped(&path, policy), other.to_string())),
        }
    }
}

#[cfg(test)]
fn preview(log: &LogId, row: &Envelope) -> Evidence {
    preview_with_policy(
        log,
        row,
        kyubi_adapter_contract::configuration::InspectionPolicy::default(),
        &kyubi_adapter_contract::sample_reading::Sources::shipped(),
    )
}
type Resources =
    std::collections::BTreeMap<String, kyubi_business::business_presentation::Resource>;
fn resources(config: &Path) -> Result<Resources, InspectError> {
    (|| -> anyhow::Result<Resources> {
        let channels = kyubi_collector::workspace::load(config)?;
        let policy = kyubi_collector::settings::effective(config)?;
        let packages = kyubi_config::packages::DirectoryPackages::in_state(
            &kyubi_collector::state::dir(config),
            policy.packages,
        )
        .map_err(anyhow::Error::msg)?;
        use kyubi_adapter_contract::adapter::PackageRepository;
        let mut resources = Resources::new();
        for package in packages.installed().map_err(anyhow::Error::msg)? {
            if !channels
                .installed
                .connections
                .iter()
                .any(|c| c.enabled && c.digest == package.digest)
            {
                continue;
            }
            if let Some(presentation) = package
                .manifest
                .section::<kyubi_business::business_presentation::Declaration>(
            )? {
                for (id, resource) in presentation.resources {
                    anyhow::ensure!(
                        resources.get(&id).is_none_or(|old| old == &resource),
                        "Business packages disagree on resource presentation {id}"
                    );
                    resources.insert(id, resource);
                }
            }
        }
        Ok(resources)
    })()
    .map_err(|e| InspectError::Unavailable(format!("{e:#}")))
}
fn preview_declared(
    log: &LogId,
    envelope: &Envelope,
    policy: kyubi_adapter_contract::configuration::InspectionPolicy,
    resources: &Resources,
    samples: &kyubi_adapter_contract::sample_reading::Sources,
) -> Evidence {
    let mut evidence = preview_with_policy(log, envelope, policy, samples);
    if let Some(Ok(observation)) = envelope.open::<BusinessObservation>()
        && let Some(resource) = resources.get(observation.identity.entity_kind.as_str())
        && let Some(business) = &mut evidence.business
    {
        business.resource = resource.label.clone();
        if observation.payload_kind == kyubi_adapter_contract::submission::PayloadKind::Json
            && let Ok(value) = serde_json::from_slice::<serde_json::Value>(&observation.payload)
        {
            let field = |pointer: &str| {
                value.pointer(pointer).and_then(|v| match v {
                    serde_json::Value::String(s) => Some(clipped(s, policy)),
                    serde_json::Value::Number(_) | serde_json::Value::Bool(_) => {
                        Some(v.to_string())
                    }
                    _ => None,
                })
            };
            if let Some(label) = resource.identifier.as_deref().and_then(field) {
                business.label = label;
            }
            business.status = resource.status.as_deref().and_then(field);
            let mut shown = Vec::new();
            let labels = resource.order.iter().chain(
                resource
                    .fields
                    .keys()
                    .filter(|key| !resource.order.contains(key)),
            );
            for label in labels {
                let pointer = &resource.fields[label];
                let text = field(pointer).unwrap_or_else(|| "—".into());
                shown.push(text.clone());
                evidence.details.push((label.clone(), text));
            }
            if !shown.is_empty() {
                evidence.summary = shown.join(" | ");
            }
        }
    }
    evidence
}
fn preview_with_policy(
    log: &LogId,
    row: &Envelope,
    policy: kyubi_adapter_contract::configuration::InspectionPolicy,
    samples: &kyubi_adapter_contract::sample_reading::Sources,
) -> Evidence {
    let mut e = Evidence {
        reference: RecordRef {
            log: log.clone(),
            seq: row.id(),
        },
        hash: *row.hash(),
        previous: *row.prev_hash(),
        kind: row.kind(),
        at: None,
        device: None,
        channel: None,
        command: None,
        business: None,
        summary: String::new(),
        details: Vec::new(),
        links: Vec::new(),
    };
    let payload_label = format!(
        "Payload preview (first {} bytes)",
        policy.payload_hex_preview_bytes
    );
    let mut fields = Vec::new();
    let mut structured = Vec::new();
    match row.record() {
        Record::RawPayload(r) => {
            e.at = Some(r.t_wall);
            e.device = Some(r.channel.device.to_string());
            e.channel = Some(r.channel.id().to_string());
            e.summary = clipped(
                format!("{} / {}", r.channel.device, r.channel.address),
                policy,
            );
            fields.extend([
                ("Device", r.channel.device.to_string()),
                ("Adapter", format!("{:?}", r.channel.adapter)),
                ("Address", clipped(&r.channel.address, policy)),
                ("Encoding", format!("{:?}", r.channel.encoding)),
                (
                    "Value (declared encoding)",
                    kyubi_collector::log_view::payload_preview_with_policy(
                        samples,
                        &r.channel,
                        r.payload.as_bytes(),
                        policy,
                    ),
                ),
                ("Payload length", r.payload.as_bytes().len().to_string()),
                (payload_label.as_str(), {
                    let bytes = r.payload.as_bytes();
                    kyubi_fs::hex::encode(
                        &bytes[..bytes.len().min(policy.payload_hex_preview_bytes.get())],
                    )
                }),
                ("Local time ms", r.t_wall.get().to_string()),
                (
                    "Source time ms",
                    format!("{:?}", r.t_origin.map(TimestampMs::get)),
                ),
                ("Monotonic ns", r.t_mono.get().to_string()),
                ("Worker run", r.run.get().to_string()),
                ("Quality", format!("{:?}", r.source_quality)),
                ("Late", format!("{:?}", r.late)),
                ("Source id", format!("{:?}", r.source_id)),
            ]);
            if let Some(LateDelivery::Backfill { gap }) = &r.late {
                e.links.push(gap.clone());
            }
        }
        Record::DataGap(g) => {
            e.at = Some(g.detected_at);
            e.channel = Some(g.channel.to_string());
            e.summary = format!("{:?} / {}", g.cause, g.channel);
            fields.extend([
                ("Last seen ms", g.last_seen.get().to_string()),
                ("Detected ms", g.detected_at.get().to_string()),
            ]);
        }
        Record::TranslationTableRevision(r) => {
            e.at = Some(r.at);
            e.summary = r.to_string();
            fields.extend([
                ("Author", r.author.to_string()),
                ("Table digest", r.digest.to_string()),
                ("Changed", r.changed.clone()),
            ]);
        }
        Record::Unknown(unknown) => {
            if let Some(Ok(r)) =
                row.open::<kyubi_adapter_contract::runtime_config::RuntimeConfigChange>()
            {
                e.at = Some(r.at);
                e.summary = r.to_string();
                fields.extend([
                    ("Actor", r.by.to_string()),
                    ("Candidate", r.to.to_string()),
                    ("Previous", format!("{:?}", r.from)),
                    ("Reason", r.reason.clone()),
                ]);
                e.links.extend(r.imported.clone());
            } else if let Some(Ok(r)) = row.open::<BusinessExecutionRecord>() {
                e.at = Some(r.at());
                e.summary = r.to_string();
                fields.push(("Actor", r.actor().to_string()));
                e.links.push(r.request_ref().clone());
                use kyubi_business::business_execution::BusinessExecutionEvent;
                match r.event() {
                    BusinessExecutionEvent::Intent { approval, baseline } => {
                        e.links.extend([approval.clone(), baseline.record.clone()]);
                    }
                    BusinessExecutionEvent::ManualCheckRequired { previous }
                    | BusinessExecutionEvent::Outcome { previous, .. } => {
                        e.links.push(previous.clone())
                    }
                    BusinessExecutionEvent::Confirmed { previous, evidence } => {
                        e.links.extend([previous.clone(), evidence.record.clone()]);
                    }
                }
            } else if let Some(Ok(r)) = row.open::<BusinessActionAudit>() {
                e.at = Some(r.at());
                e.summary = r.to_string();
                fields.push(("Actor", r.actor().to_string()));
                e.links.extend(r.request_ref().cloned());
                e.links.extend(r.observation_ref().cloned());
                if let Some(request) = r.request() {
                    e.command = Some(request.id().as_str().to_owned());
                    fields.extend([
                        ("Command", request.id().as_str().into()),
                        ("Source", request.target().instance.as_str().into()),
                        ("Resource", request.target().external_id.as_str().into()),
                        ("Action", request.action().as_str().into()),
                        ("Policy", request.context().policy.to_string()),
                        ("Parameters bytes", request.parameters().len().to_string()),
                    ]);
                }
            } else if let Some(Ok(r)) = row.open::<BusinessObservation>() {
                e.at = Some(r.received_at);
                let business = BusinessPreview {
                    group: BusinessGroup {
                        scope: r.identity.scope.as_str().into(),
                        instance: r.identity.instance.as_str().into(),
                        entity: r.identity.entity_kind.as_str().into(),
                    },
                    external_id: r.identity.external_id.as_str().into(),
                    resource: r.identity.entity_kind.as_str().into(),
                    label: r.identity.external_id.as_str().into(),
                    status: None,
                    deleted: r.operation == kyubi_adapter_contract::submission::Operation::Deleted,
                };
                e.summary = format!(
                    "business {}/{} {}",
                    r.identity.scope.as_str(),
                    r.identity.instance.as_str(),
                    r.identity.external_id.as_str()
                );
                if r.payload_kind == kyubi_adapter_contract::submission::PayloadKind::Json
                    && let Ok(payload) = serde_json::from_slice::<serde_json::Value>(&r.payload)
                {
                    structured_fields(&payload, policy, &mut structured);
                }
                e.business = Some(business);
                fields.extend([
                    ("Scope", r.identity.scope.as_str().to_owned()),
                    ("Instance", r.identity.instance.as_str().to_owned()),
                    ("Entity kind", r.identity.entity_kind.as_str().to_owned()),
                    ("External ID", r.identity.external_id.as_str().to_owned()),
                    ("Source revision", format!("{:?}", r.identity.revision)),
                    ("Operation", format!("{:?}", r.operation)),
                    ("Config digest", r.config_digest.to_string()),
                    ("Content digest", r.content_digest.to_string()),
                    (
                        "Source update time ms",
                        format!("{:?}", r.source_updated_at_ms),
                    ),
                    ("Payload length", r.payload.len().to_string()),
                    (
                        payload_label.as_str(),
                        kyubi_fs::hex::encode(
                            &r.payload
                                [..r.payload.len().min(policy.payload_hex_preview_bytes.get())],
                        ),
                    ),
                ]);
            } else if let Some(Ok(r)) = row.open::<kyubi_command_contract::command::CommandAudit>()
            {
                e.at = Some(r.at());
                e.command = Some(r.id().as_str().to_owned());
                e.summary = r.to_string();
                e.links.extend(r.request_ref().cloned());
                if let Some(request) = r.request() {
                    e.device = Some(request.target().device.to_string());
                    e.channel = Some(request.target().id().to_string());
                    fields.push(("Request", format!("{request:?}")));
                }
            } else if let Some(Ok(r)) =
                row.open::<kyubi_command_contract::command_execution::CommandExecutionRecord>()
            {
                e.at = Some(r.at());
                e.summary = r.to_string();
                match r.event() {
                    ExecutionEvent::ManualCheckRequired { id, previous }
                    | ExecutionEvent::Cancelled { id, previous, .. }
                    | ExecutionEvent::NotReached { id, previous } => {
                        e.command = Some(id.as_str().into());
                        e.links.push(previous.clone());
                    }
                    ExecutionEvent::Sending { id, approval } => {
                        e.command = Some(id.as_str().to_owned());
                        e.links.push(approval.clone());
                    }
                    ExecutionEvent::Found {
                        id,
                        previous,
                        record,
                        ..
                    } => {
                        e.command = Some(id.as_str().to_owned());
                        e.links.extend([previous.clone(), record.clone()]);
                    }
                    ExecutionEvent::Attempt {
                        id,
                        approval,
                        baseline,
                    } => {
                        e.command = Some(id.as_str().to_owned());
                        e.links.extend([approval.clone(), baseline.record.clone()]);
                    }
                    ExecutionEvent::Result { id, previous, .. } => {
                        e.command = Some(id.as_str().to_owned());
                        e.links.push(previous.clone());
                    }
                    ExecutionEvent::Confirmed {
                        id,
                        previous,
                        observation,
                    }
                    | ExecutionEvent::ConfirmedWithin {
                        id,
                        previous,
                        observation,
                        ..
                    }
                    | ExecutionEvent::Reached {
                        id,
                        previous,
                        observation,
                    } => {
                        e.command = Some(id.as_str().to_owned());
                        e.links
                            .extend([previous.clone(), observation.record.clone()]);
                    }
                    ExecutionEvent::IngressRefused { id, .. } => {
                        e.command = id.as_ref().map(|id| id.as_str().to_owned())
                    }
                }
                fields.push(("Execution", format!("{:?}", r.event())));
            } else if let Some(Ok(s)) = row.open::<kyubi_context_contract::context_rows::Snapshot>()
            {
                e.at = Some(kyubi_core::TimestampMs::new(s.valid_from));
                e.summary = format!(
                    "Context {} · {} types · {} things",
                    s.version,
                    s.schema.len(),
                    s.things.len()
                );
                fields.push(("Context version", s.version.clone()));
            } else if let Some(Ok(a)) =
                row.open::<kyubi_context_contract::access_audit::AccessAudit>()
            {
                e.at = Some(a.at);
                e.summary = a.to_string();
            } else if let Some(Ok(r)) =
                row.open::<kyubi_context_contract::context_audit::MappingChange>()
            {
                e.at = Some(r.at);
                e.summary = kyubi_collector::mapping_history::describe(&r);
                fields.extend([
                    ("Actor", r.by.to_string()),
                    ("File", r.file.clone()),
                    ("Approvals", format!("{:?}", r.approved)),
                    ("Provenance", format!("{:?}", r.provenance)),
                ]);
            } else if let Some(Ok(r)) = row.open::<kyubi_history_contract::GapRecovery>() {
                e.summary = format!("{:?}", r.outcome);
                e.links.push(r.gap.clone());
                fields.push(("Recovery", format!("{r:?}")));
            } else {
                e.summary = unknown.kind().describe();
            }
        }
        Record::SourcePosition(r) => {
            e.at = Some(r.at);
            e.device = Some(r.device.to_string());
            e.summary = "Source sealed through".into();
            fields.extend([
                ("Connection", r.device.to_string()),
                ("Origin", r.origin.to_string()),
                ("Recorded at", r.at.get().to_string()),
            ]);
        }
        Record::SourceLifecycle(r) => {
            e.at = Some(r.at);
            e.device = Some(r.device.to_string());
            e.summary = r.to_string();
            fields.extend([
                ("Actor", r.by.to_string()),
                ("Origin", r.origin.to_string()),
                ("Snapshot", r.selected.to_string()),
                ("History", format!("{:?}", r.history)),
            ]);
            if let kyubi_core::source_lifecycle::SourceHistory::Since(at) = &r.history {
                e.links.push(at.clone());
            }
            use kyubi_core::source_lifecycle::SourceTransition;
            match &r.transition {
                SourceTransition::Closed(at) | SourceTransition::Failed(at) => {
                    e.links.push(at.clone())
                }
                _ => {}
            }
        }
        Record::CheckResult {
            subject,
            check,
            outcome,
        } => {
            e.summary = format!("{} / {outcome:?}", check.as_str());
            e.links.push(subject.clone());
        }
        Record::Tombstone {
            subject,
            reason,
            actor,
            note,
        } => {
            e.summary = format!("{reason:?} / {actor}");
            fields.push(("Note", note.clone()));
            e.links.push(subject.clone());
        }
    }
    e.summary = clipped(e.summary, policy);
    e.details = fields
        .into_iter()
        .map(|(k, v)| (k.into(), clipped(v, policy)))
        .chain(structured)
        .collect();
    e
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[allow(clippy::unwrap_used)]
    fn business_projection_uses_declared_resource_labels_and_pointers() {
        let observation = kyubi_ingest_json::decode(include_bytes!(
            "../../../fixtures/business/submission-v1.json"
        ))
        .unwrap()
        .observation(TimestampMs::new(7));
        let envelope = Envelope::seal(
            SeqId::FIRST,
            Hash32::from_bytes([0; 32]),
            Record::of(&observation).unwrap(),
        );
        let log = LogId::raw(EdgeId::new("fixture").unwrap());
        let resources = Resources::from([(
            "work_order".into(),
            kyubi_business::business_presentation::Resource {
                label: "Requests".into(),
                order: Default::default(),
                identifier: Some("/id".into()),
                status: Some("/status".into()),
                fields: std::collections::BTreeMap::from([("State".into(), "/status".into())]),
            },
        )]);
        let result = preview_declared(
            &log,
            &envelope,
            Default::default(),
            &resources,
            &kyubi_adapter_contract::sample_reading::Sources::shipped(),
        );
        let business = result.business.unwrap();
        assert_eq!(business.resource, "Requests");
        assert_eq!(business.label, "WO-1042");
        assert_eq!(business.status.as_deref(), Some("Open"));
        assert!(result.details.contains(&("State".into(), "Open".into())));
        assert_eq!(result.hash, *envelope.hash());
        assert_eq!(
            preview(&log, &envelope).business.unwrap().resource,
            "work_order"
        );
    }
    #[test]
    fn business_action_decision_shows_actor_and_request_and_read_evidence_links() {
        let fixture = include_str!("../../kyubi-business/tests/fixtures/business-action-v1.txt");
        let hex = fixture
            .lines()
            .find_map(|line| line.strip_prefix("action_stored2 "))
            .unwrap();
        let bytes = hex
            .as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
            .collect::<Vec<_>>();
        let envelope = Envelope::decode(&bytes).unwrap();
        let log: LogId = "action-test/write".parse().unwrap();
        let evidence = preview(&log, &envelope);
        assert!(evidence.summary.contains("approved by reviewer"));
        assert_eq!(evidence.links.len(), 2);
        assert_eq!(evidence.links[0].to_string(), "action-test/write#1");
        assert_eq!(evidence.links[1].to_string(), "action-test/raw#7");
    }
    #[test]
    fn business_execution_shows_uncertainty_and_independent_confirmation_links() {
        let fixture = include_str!("../../kyubi-business/tests/fixtures/business-execution-v1.txt");
        let log: LogId = "execution-test/write".parse().unwrap();
        for (key, summary, links) in [
            ("execution_stored6 ", "uncertain; reconcile before retry", 2),
            ("execution_stored8 ", "confirmed by independent readback", 3),
        ] {
            let hex = fixture
                .lines()
                .find_map(|line| line.strip_prefix(key))
                .unwrap();
            let bytes = hex
                .as_bytes()
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
                .collect::<Vec<_>>();
            let envelope = Envelope::decode(&bytes).unwrap();
            let evidence = preview(&log, &envelope);
            assert!(evidence.summary.contains(summary));
            assert_eq!(evidence.links.len(), links);
            assert_eq!(evidence.links[0].to_string(), "execution-test/write#1");
            if links == 3 {
                assert_eq!(evidence.links[2].to_string(), "execution-test/raw#8");
            }
        }
    }
    use kyubi_wal::{LogMode, Sealing, WalConfig, WalWriter};
    use std::sync::Arc;
    async fn fixture() -> (tempfile::TempDir, Backend, WalWriter<Sealing>) {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        std::fs::create_dir_all(&state).unwrap();
        let config = dir.path().join("channels.toml");
        std::fs::write(
            &config,
            format!(
                "[edge]\nid=\"test-edge\"\nstate_dir={:?}\nlog_dir={:?}\n",
                state,
                state.join("raw")
            ),
        )
        .unwrap();
        let cfg = WalConfig::builder(
            state.join("raw"),
            LogId::raw(EdgeId::new("test-edge").unwrap()),
            LogMode::Sealing,
            Arc::new(kyubi_collector::log_view::NoAlarms),
        )
        .plaintext("test fixture")
        .build()
        .unwrap();
        let writer = WalWriter::<Sealing>::open(cfg).await.unwrap();
        (dir, Backend::new(&config), writer)
    }
    fn reading(n: u64, payload: usize) -> Record {
        Record::RawPayload(RawReading {
            channel: SourceChannel {
                device: DeviceId::new("plc-a").unwrap(),
                adapter: "fixture".into(),
                address: ChannelAddress::new("nsu=urn:test;s=Level").unwrap(),
                encoding: PayloadEncoding::F64Be,
            },
            payload: Payload::from(vec![7; payload]),
            run: RunId::new(1),
            t_wall: TimestampMs::new(n as i64),
            t_mono: MonoNs::new(n),
            t_origin: None,
            source_id: None,
            source_quality: None,
            late: None,
        })
    }
    fn request() -> PageRequest {
        PageRequest {
            kind: LogKind::Raw,
            expected: None,
            after: None,
            query: String::new(),
        }
    }
    #[tokio::test]
    async fn concurrent_writer_pages_preview_bounds_filters_and_foreign_links() {
        let (_dir, mut backend, mut writer) = fixture().await;
        writer
            .append(vec![reading(1, 100_000), reading(2, 8)])
            .await
            .unwrap();
        writer.record_acked_head().await.unwrap();
        let first = backend.page(&request()).unwrap();
        assert_eq!(first.records.len(), 2);
        assert_eq!(
            first.records[0]
                .details
                .iter()
                .find(|(k, _)| k.starts_with("Payload preview"))
                .unwrap()
                .1
                .len(),
            512
        );
        assert_eq!(
            first.records[0].hash,
            *writer
                .reader()
                .rows_since_blocking(None, Limit::new(1).unwrap())
                .unwrap()[0]
                .hash()
        );
        writer.append(vec![reading(3, 8)]).await.unwrap();
        writer.record_acked_head().await.unwrap();
        assert_eq!(backend.head(LogKind::Raw).unwrap().unwrap().get(), 3);
        let mut next = request();
        next.after = first.through;
        assert_eq!(
            backend.page(&next).unwrap().records[0].reference.seq.get(),
            3
        );
        next.after = None;
        next.query = "device:plc-a kind:Raw after:2 before:3".into();
        assert_eq!(backend.page(&next).unwrap().records.len(), 2);
        next.expected = Some(LogId::raw(EdgeId::new("foreign").unwrap()));
        assert!(matches!(
            backend.page(&next),
            Err(InspectError::Unavailable(_))
        ));
        assert!(matches!(
            backend.head(LogKind::Mapping),
            Err(InspectError::Unavailable(_))
        ));
        writer.close().await.unwrap();
    }
    #[tokio::test]
    async fn large_logs_keep_only_a_page_and_filtered_scan_advances() {
        let (_dir, mut backend, mut writer) = fixture().await;
        for start in (1..=600).step_by(100) {
            writer
                .append((start..start + 100).map(|n| reading(n, 8)).collect())
                .await
                .unwrap();
        }
        writer.record_acked_head().await.unwrap();
        let first = backend.page(&request()).unwrap();
        assert_eq!(first.records.len(), PAGE_LIMIT);
        assert!(first.more);
        let mut empty = request();
        empty.query = "device:absent".into();
        let page = backend.page(&empty).unwrap();
        assert!(page.records.is_empty());
        assert_eq!(page.through.unwrap().get(), SCAN_LIMIT as u64);
        assert!(page.more);
        empty.after = page.through;
        let last = backend.page(&empty).unwrap();
        assert!(!last.more);
        assert_eq!(last.through.unwrap().get(), 600);
        writer.close().await.unwrap();
    }
    #[tokio::test]
    async fn business_index_skips_a_scanned_telemetry_prefix_and_extends_after_append() {
        let (_dir, mut backend, mut writer) = fixture().await;
        backend.business = true;
        for start in (1..=600).step_by(100) {
            writer
                .append((start..start + 100).map(|n| reading(n, 8)).collect())
                .await
                .unwrap();
        }
        let business = || {
            Record::of(
                &kyubi_ingest_json::decode(include_bytes!(
                    "../../../fixtures/business/submission-v1.json"
                ))
                .unwrap()
                .observation(TimestampMs::new(700)),
            )
            .unwrap()
        };
        writer.append(vec![business()]).await.unwrap();
        writer.record_acked_head().await.unwrap();
        let mut query = request();
        query.query = "kind:businessobservation".into();
        let cold = backend.page(&query).unwrap();
        assert!(cold.records.is_empty());
        assert_eq!(cold.through.unwrap().get(), SCAN_LIMIT as u64);
        query.after = cold.through;
        let found = backend.page(&query).unwrap();
        assert_eq!(found.records.len(), 1);
        assert_eq!(found.records[0].reference.seq.get(), 601);
        assert!(!found.more);

        query.after = None;
        let warm = backend.page(&query).unwrap();
        assert_eq!(warm.through, found.through);
        assert_eq!(warm.records[0].hash, found.records[0].hash);
        assert_eq!(backend.business_index.ids.len(), 1);

        writer
            .append(vec![reading(602, 8), business()])
            .await
            .unwrap();
        writer.record_acked_head().await.unwrap();
        let old_prefix = backend.page(&query).unwrap();
        assert!(old_prefix.more);
        query.after = old_prefix.through;
        let tail = backend.page(&query).unwrap();
        assert_eq!(tail.records.len(), 1);
        assert_eq!(tail.records[0].reference.seq.get(), 603);
        assert_eq!(backend.business_index.ids.len(), 2);
        let reader = backend.reader(LogKind::Raw).unwrap().clone();
        assert!(backend.business_index.validate(&reader, None).is_err());
        assert!(backend.business_index.ids.is_empty());
        writer.close().await.unwrap();
    }
    #[tokio::test]
    async fn corruption_is_reported_without_repair_or_byte_mutation() {
        let (dir, mut backend, mut writer) = fixture().await;
        writer.append(vec![reading(1, 8)]).await.unwrap();
        writer.close().await.unwrap();
        let raw = dir.path().join("state/raw");
        let segment = std::fs::read_dir(&raw)
            .unwrap()
            .map(|p| p.unwrap().path())
            .find(|p| p.extension().is_some_and(|s| s == "seg"))
            .unwrap();
        let mut bytes = std::fs::read(&segment).unwrap();
        let at = bytes.len() - 1;
        bytes[at] ^= 1;
        std::fs::write(&segment, &bytes).unwrap();
        assert!(matches!(
            backend.page(&request()),
            Err(InspectError::ReadFailed(_))
        ));
        assert_eq!(std::fs::read(&segment).unwrap(), bytes);
    }
    #[tokio::test]
    async fn inspection_policy_reaches_real_reader_and_preview_without_changing_refs() {
        let (_dir, mut backend, mut writer) = fixture().await;
        writer
            .append((1..=7).map(|n| reading(n, 32)).collect())
            .await
            .unwrap();
        writer.record_acked_head().await.unwrap();
        let policy = kyubi_adapter_contract::configuration::InspectionPolicy {
            page_records: std::num::NonZeroUsize::new(2).unwrap(),
            scan_records: std::num::NonZeroUsize::new(3).unwrap(),
            payload_hex_preview_bytes: std::num::NonZeroUsize::new(3).unwrap(),
            ..Default::default()
        };
        backend = backend.with_policy(policy);
        let first = backend.page(&request()).unwrap();
        assert_eq!(first.records.len(), 2);
        assert_eq!(first.through.unwrap().get(), 2);
        assert_eq!(
            first.records[0]
                .details
                .iter()
                .find(|(k, _)| k.starts_with("Payload preview"))
                .unwrap()
                .1
                .len(),
            6
        );
        let mut filtered = request();
        filtered.query = "device:absent".into();
        let empty = backend.page(&filtered).unwrap();
        assert!(empty.records.is_empty());
        assert_eq!(empty.through.unwrap().get(), 3);
        filtered.after = empty.through;
        assert_eq!(backend.page(&filtered).unwrap().through.unwrap().get(), 6);
        let mut short = policy;
        short.detail_text_max_bytes = std::num::NonZeroUsize::new(5).unwrap();
        assert_eq!(clipped("ééé", short), "éé");
        assert_eq!(first.records[0].reference.seq.get(), 1);
        writer.close().await.unwrap();
    }
    #[tokio::test]
    async fn generic_business_fields_and_two_source_fixture() {
        let (dir, mut backend, mut writer) = fixture().await;
        backend.business = true;
        writer
            .append((1..=600).map(|n| reading(n, 8)).collect())
            .await
            .unwrap();
        for instance in ["cmms-a", "crm-ab"] {
            let mut submission: serde_json::Value = serde_json::from_slice(include_bytes!(
                "../../../fixtures/business/submission-v1.json"
            ))
            .unwrap();
            submission["instance"] = serde_json::json!(instance);
            let observation = kyubi_ingest_json::decode(&serde_json::to_vec(&submission).unwrap())
                .unwrap()
                .observation(TimestampMs::new(1000));
            writer
                .append(vec![Record::of(&observation).unwrap()])
                .await
                .unwrap();
        }
        writer.record_acked_head().await.unwrap();
        let mut query = request();
        query.query = "kind:BusinessObservation".into();
        let mut found = Vec::new();
        loop {
            let page = backend.page(&query).unwrap();
            found.extend(page.records);
            query.after = page.through;
            if !page.more {
                break;
            }
        }
        assert_eq!(found.len(), 2);
        assert_ne!(
            found[0].business.as_ref().unwrap().group.instance,
            found[1].business.as_ref().unwrap().group.instance
        );
        assert!(
            found[0]
                .details
                .iter()
                .any(|(k, v)| k == "status" && v == "Open")
        );
        writer.close().await.unwrap();
        let write_config = WalConfig::builder(
            dir.path().join("state/write"),
            LogId::write(EdgeId::new("test-edge").unwrap()),
            LogMode::Sealing,
            Arc::new(kyubi_collector::log_view::NoAlarms),
        )
        .plaintext("test fixture")
        .build()
        .unwrap();
        let mut action_writer = WalWriter::<Sealing>::open(write_config).await.unwrap();
        let action_fixture =
            include_str!("../../kyubi-business/tests/fixtures/business-action-v1.txt");
        for key in ["action_stored1 ", "action_stored2 "] {
            let hex = action_fixture
                .lines()
                .find_map(|line| line.strip_prefix(key))
                .unwrap();
            let bytes = hex
                .as_bytes()
                .as_chunks::<2>()
                .0
                .iter()
                .map(|part| u8::from_str_radix(std::str::from_utf8(part).unwrap(), 16).unwrap())
                .collect::<Vec<_>>();
            let envelope = Envelope::decode(&bytes).unwrap();
            action_writer
                .append(vec![envelope.record().clone()])
                .await
                .unwrap();
        }
        action_writer.close().await.unwrap();
        if let Some(destination) = std::env::var_os("KYUBI_UX_FIXTURE_DIR") {
            let destination = std::path::absolute(destination).unwrap();
            let allowed = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../data")
                .canonicalize()
                .unwrap();
            assert!(
                destination
                    .parent()
                    .and_then(|p| p.canonicalize().ok())
                    .as_ref()
                    == Some(&allowed)
                    && !destination.exists(),
                "Fixture must be a new directory in workspace data"
            );
            for chain in ["raw", "write"] {
                std::fs::create_dir_all(destination.join(chain)).unwrap();
                for entry in std::fs::read_dir(dir.path().join("state").join(chain)).unwrap() {
                    let entry = entry.unwrap();
                    assert!(entry.file_type().unwrap().is_file());
                    std::fs::copy(
                        entry.path(),
                        destination.join(chain).join(entry.file_name()),
                    )
                    .unwrap();
                }
            }
            std::fs::write(
                destination.join(".kyubi-ux-fixture"),
                "disposable business evidence",
            )
            .unwrap();
        }
    }
    #[tokio::test]
    async fn inspection_policy_controls_warm_business_index_pages() {
        let (_dir, mut backend, mut writer) = fixture().await;
        backend.business = true;
        backend.policy.page_records = std::num::NonZeroUsize::new(2).unwrap();
        backend.policy.scan_records = std::num::NonZeroUsize::new(3).unwrap();
        let business = || {
            Record::of(
                &kyubi_ingest_json::decode(include_bytes!(
                    "../../../fixtures/business/submission-v1.json"
                ))
                .unwrap()
                .observation(TimestampMs::new(7)),
            )
            .unwrap()
        };
        writer
            .append((0..7).map(|_| business()).collect())
            .await
            .unwrap();
        writer.record_acked_head().await.unwrap();
        let mut query = request();
        query.query = "kind:businessobservation".into();
        loop {
            let page = backend.page(&query).unwrap();
            assert!(page.records.len() <= 2);
            query.after = page.through;
            if !page.more {
                break;
            }
        }
        assert_eq!(backend.business_index.ids.len(), 7);
        query.after = None;
        let page = backend.page(&query).unwrap();
        assert_eq!(page.records.len(), 2);
        assert_eq!(page.through.unwrap().get(), 2);
        query.query = "kind:businessobservation entity:absent".into();
        let page = backend.page(&query).unwrap();
        assert!(page.records.is_empty());
        assert_eq!(page.through.unwrap().get(), 3);
        writer.close().await.unwrap();
    }
}
