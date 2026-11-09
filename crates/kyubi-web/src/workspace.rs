//! Presentation application over existing workspace ports; no protocol dispatch.
use crate::{Application, Request, policy::Policy};
use kyubi_core::{
    ChannelAddress, DeviceId, LogKind, SeqId,
    connection_setup::{SetupDraft, SetupReport},
    inspect::{EvidenceRead, PageRequest},
    mapping_workspace::{MappingWorkspace, RowField, SignalKey},
    ports::{WorkspaceIo, WorkspaceReference, WorkspaceReferenceKind},
};
use serde_json::{Value, json};
use std::collections::BTreeSet;

mod catalogue;
#[cfg(test)]
mod runtime_tests;
use catalogue::Catalogue;

/// Composition-injected ports. Slow calls run only on the management worker.
pub struct Ports {
    /// Protocol-neutral installed-code review application, using captured package limits.
    pub packages: Result<kyubi_integration::PackageManager, String>,
    /// Typed ontology definitions; separate from formatted reference strings.
    pub ontology: Box<dyn FnMut() -> Result<crate::graph::Graph, String> + Send>,
    /// Whether this presentation owns the existing workspace draft lease.
    pub editable: bool,
    /// File-owned web preferences and budgets over the same validated policy model.
    pub web_settings: crate::policy::FilePolicy,
    /// Existing workspace edit owner; a locked TUI remains an explicit error.
    pub workspace: Result<Box<dyn WorkspaceIo>, String>,
    /// Original evidence reader.
    pub evidence: Box<dyn EvidenceRead>,
    /// Business-only original evidence reader.
    pub business: Box<dyn EvidenceRead>,
    /// Existing status encoder and freshness calculation.
    pub status: Box<dyn FnMut() -> Result<Value, String> + Send>,
    /// Existing pure reference projection, independent of edit ownership.
    pub reference:
        Box<dyn FnMut(WorkspaceReferenceKind) -> Result<WorkspaceReference, String> + Send>,
}

/// One mutable workspace session, serialized independently of HTTP input threads.
pub struct Services {
    ports: Ports,
    policy: Policy,
    draft: Option<MappingWorkspace>,
    catalogue: Catalogue,
    revision: u64,
    notice: String,
    saved: bool,
    preview: Option<String>,
    catalogue_error: Option<String>,
    runtime_job: u64,
    runtime_pending: bool,
    runtime_result: Option<Result<Value, String>>,
    setup_generation: u64,
    setup_context: Option<String>,
}
impl Services {
    /// Resume existing retained state without saving or changing active collection.
    pub fn new(mut ports: Ports, policy: Policy) -> Result<Self, String> {
        let mut draft = None;
        let mut notice = String::new();
        let mut saved = true;
        if let Ok(workspace) = ports.workspace.as_mut() {
            match workspace.resume(){Ok(Some(load))=>{draft=Some(load.workspace);notice=load.notice;saved=load.saved;},Ok(None)=>notice="Choose a connection and discover its data. No retained catalogue is available.".into(),Err(error)=>notice=error}
        }
        let mut catalogue = Catalogue::new(policy.catalogue_max_bytes.get())?;
        if let Some(draft) = &draft {
            catalogue.replace(draft)?;
        }
        Ok(Self {
            ports,
            policy,
            draft,
            catalogue,
            revision: 0,
            notice,
            saved,
            preview: None,
            catalogue_error: None,
            runtime_job: 0,
            runtime_pending: false,
            runtime_result: None,
            setup_generation: 0,
            setup_context: None,
        })
    }
    fn workspace(&mut self) -> Result<&mut Box<dyn WorkspaceIo>, String> {
        self.ports.workspace.as_mut().map_err(|e| e.clone())
    }
    fn start_runtime(
        &mut self,
        edit: Option<kyubi_core::configuration::SettingsEdit>,
    ) -> Result<Value, String> {
        if self.runtime_pending {
            if edit.is_some() {
                return Err(
                    "Runtime settings operation in progress; read its result before retrying"
                        .into(),
                );
            }
        } else {
            let next = self
                .runtime_job
                .checked_add(1)
                .ok_or("Runtime job identity exhausted; reopen web")?;
            self.workspace()?.start_settings(edit)?;
            self.runtime_job = next;
            self.runtime_pending = true;
            self.runtime_result = None;
        }
        Ok(json!({"pending":true,"job":self.runtime_job.to_string()}))
    }
    fn changed(&mut self) -> Result<(), String> {
        self.revision = self
            .revision
            .checked_add(1)
            .ok_or("Session revision exhausted; reopen web")?;
        self.preview = None;
        Ok(())
    }
    fn bind_setup_context(&mut self) -> Result<String, String> {
        self.setup_generation = self
            .setup_generation
            .checked_add(1)
            .ok_or("Setup identity exhausted; reopen web")?;
        let context = self.setup_generation.to_string();
        self.setup_context = Some(context.clone());
        Ok(context)
    }
    fn check_revision(&self, args: &Value) -> Result<(), String> {
        if args["revision"].as_u64() != Some(self.revision) {
            Err("Draft changed in another request. Reload and review before editing.".into())
        } else {
            Ok(())
        }
    }
    fn draft_arg(args: &Value) -> Result<SetupDraft, String> {
        serde_json::from_value(args["draft"].clone()).map_err(|_| "Invalid adapter draft".into())
    }
    fn report(report: SetupReport) -> Value {
        json!({"summary":report.summary,"details":report.details})
    }
    fn metadata(&mut self) -> Value {
        let connections = self.ports.workspace.as_ref().map(|w| {
            w.connections()
                .iter()
                .map(|c| json!({"id":c.id.as_str(),"description":c.description}))
                .collect::<Vec<_>>()
        });
        let adapters = self
            .ports
            .workspace
            .as_ref()
            .ok()
            .and_then(|w| w.setup_adapters().ok())
            .unwrap_or_default();
        json!({"connections":connections.unwrap_or_default(),"workspaceError":self.ports.workspace.as_ref().err(),"readOnly":!self.ports.editable,"adapters":adapters,"notice":self.notice,"saved":self.saved,"revision":self.revision,"policy":self.policy,"hasDraft":self.draft.is_some(),"catalogueError":self.catalogue_error,"total":self.catalogue.len(),"capabilities":{"companySchemaImport":false,"businessActions":false,"persistentEvidenceIndex":false}})
    }
    fn edit(&mut self, args: &Value) -> Result<Value, String> {
        self.check_revision(args)?;
        let ids = args["ids"]
            .as_array()
            .ok_or("Select exact source identities")?;
        if ids.len() > self.policy.selection_records.get() {
            return Err(
                "Edit selection exceeds the admitted selection budget; use bounded groups".into(),
            );
        }
        let keys = ids
            .iter()
            .map(|id| {
                Ok(SignalKey {
                    device: DeviceId::new(id["source"].as_str().ok_or("Missing source")?)
                        .map_err(|e| e.to_string())?,
                    address: ChannelAddress::new(id["address"].as_str().ok_or("Missing address")?)
                        .map_err(|e| e.to_string())?,
                })
            })
            .collect::<Result<BTreeSet<_>, String>>()?;
        let mut candidate = self.draft.clone().ok_or("Discover data before editing")?;
        let workspace = &mut candidate;
        workspace.clear_selection();
        for key in &keys {
            workspace
                .select(key.clone(), true)
                .map_err(|e| e.to_string())?;
        }
        if let Some(enabled) = args["collect"].as_bool() {
            workspace.collect_selected(enabled);
        }
        if let Some(fields) = args["fields"].as_object() {
            for (field, value) in fields {
                let field = match field.as_str() {
                    "site" => RowField::Site,
                    "area" => RowField::Area,
                    "unit" => RowField::ProcessUnit,
                    "equipment" => RowField::Equipment,
                    "signal" => RowField::Signal,
                    "uom" => RowField::UoM,
                    "class" => RowField::EquipmentClass,
                    "measure" => RowField::Measure,
                    "batch_role" => RowField::BatchRole,
                    _ => return Err("Unsupported mapping field".into()),
                };
                let value = value.as_str().ok_or("Mapping values must be text")?;
                if value.len() > self.policy.query_max_bytes.get() {
                    return Err("Mapping value exceeds input budget".into());
                }
                for key in &keys {
                    workspace
                        .edit_row(key, field, value)
                        .map_err(|e| e.to_string())?;
                }
            }
        }
        self.catalogue.replace(&candidate)?;
        self.draft = Some(candidate);
        self.saved = false;
        self.changed()?;
        Ok(self.metadata())
    }
    fn evidence(&mut self, args: &Value, business: bool) -> Result<Value, String> {
        let kind = match args["chain"].as_str().unwrap_or("raw") {
            "raw" => LogKind::Raw,
            "mapping" => LogKind::Mapping,
            "write" => LogKind::Write,
            _ => return Err("Unknown evidence chain".into()),
        };
        let after = args["after"]
            .as_u64()
            .map(SeqId::new)
            .transpose()
            .map_err(|e| e.to_string())?;
        let mut query = args["query"].as_str().unwrap_or("").to_owned();
        if business && kind == LogKind::Raw {
            query = format!("kind:BusinessObservation {query}");
        }
        for field in ["source", "scope", "entity", "status"] {
            if args[field].as_str().is_some_and(|v| {
                v.len() > self.policy.query_max_bytes.get() || v.chars().any(char::is_control)
            }) {
                return Err("Invalid bounded business filter".into());
            }
        }

        if query.len() > self.policy.query_max_bytes.get() {
            return Err("Evidence query exceeds configured budget".into());
        }
        let reader = if business {
            &mut self.ports.business
        } else {
            &mut self.ports.evidence
        };
        let mut page = reader
            .page(&PageRequest {
                kind,
                expected: None,
                after,
                query,
            })
            .map_err(|e| e.to_string())?;
        let scopes = page
            .records
            .iter()
            .filter_map(|e| e.business.as_ref().map(|b| b.group.scope.clone()))
            .collect::<BTreeSet<_>>();
        let sources = page
            .records
            .iter()
            .filter_map(|e| e.business.as_ref().map(|b| b.group.instance.clone()))
            .collect::<BTreeSet<_>>();
        let entities = page
            .records
            .iter()
            .filter_map(|e| e.business.as_ref().map(|b| b.group.entity.clone()))
            .collect::<BTreeSet<_>>();
        let statuses = page
            .records
            .iter()
            .filter_map(|e| e.business.as_ref().and_then(|b| b.status.clone()))
            .collect::<BTreeSet<_>>();
        if business {
            page.records.retain(|e| matches_business(e, kind, args));
        }
        Ok(
            json!({"scopes":scopes.into_iter().take(self.policy.page_records.get()).collect::<Vec<_>>(),"sources":sources.into_iter().take(self.policy.page_records.get()).collect::<Vec<_>>(),"entities":entities.into_iter().take(self.policy.page_records.get()).collect::<Vec<_>>(),"statuses":statuses.into_iter().take(self.policy.page_records.get()).collect::<Vec<_>>(),"log":page.log.to_string(),"head":page.head.map(SeqId::get),"through":page.through.map(SeqId::get),"more":page.more,"records":page.records.iter().map(|r|json!({"reference":r.reference.to_string(),"kind":format!("{:?}",r.kind),"at":r.at.map(|t|t.get()),"source":r.device,"channel":r.channel,"command":r.command,"summary":r.summary,"details":r.details,"links":r.links.iter().map(ToString::to_string).collect::<Vec<_>>(),"hash":r.hash.to_string(),"business":r.business.as_ref().map(|b|json!({"scope":b.group.scope,"instance":b.group.instance,"entity":b.group.entity,"id":b.external_id,"label":b.label,"resource":b.resource,"status":b.status,"deleted":b.deleted}))})).collect::<Vec<_>>(),"qualification":"Bounded original evidence. Full-chain verification was not requested.","index":"Session-local reader; persistent evidence indexing is not implemented."}),
        )
    }
}
impl Application for Services {
    fn handle(&mut self, request: Request) -> Result<Value, String> {
        if !self.ports.editable
            && (request.operation.starts_with("setup_")
                || matches!(
                    request.operation.as_str(),
                    "package_review" | "package_install" | "package_cancel"
                )
                || matches!(
                    request.operation.as_str(),
                    "discover" | "edit" | "save" | "review" | "apply"
                ))
        {
            return Err("Read-only catalogue: another editor owns the draft. Close that editor normally and restart web before editing.".into());
        }
        let args = request.arguments;
        match request.operation.as_str() {
            "package_list" => {
                return Ok(
                    json!({"packages":self.ports.packages.as_ref().map_err(Clone::clone)?.installed()?}),
                );
            }
            "package_review" => {
                let source = args["source"]
                    .as_str()
                    .ok_or("Choose a local package directory")?;
                if source.len() > self.policy.query_max_bytes.get() {
                    return Err("Package path exceeds the configured input budget".into());
                }
                return Ok(json!(
                    self.ports
                        .packages
                        .as_mut()
                        .map_err(|e| e.clone())?
                        .review(source)?
                ));
            }
            "package_install" => {
                let review = args["review"]
                    .as_str()
                    .ok_or("Review this exact package first")?;
                let trusted = args["trustCode"].as_bool() == Some(true);
                return Ok(json!(
                    self.ports
                        .packages
                        .as_mut()
                        .map_err(|e| e.clone())?
                        .install(review, trusted)?
                ));
            }
            "package_cancel" => {
                self.ports
                    .packages
                    .as_mut()
                    .map_err(|e| e.clone())?
                    .cancel();
                return Ok(json!({"cancelled":true}));
            }
            _ => {}
        }
        if args["new"].as_bool() == Some(true)
            && self.setup_context.is_some()
            && matches!(
                request.operation.as_str(),
                "setup_test" | "setup_review" | "setup_action_review"
            )
        {
            self.workspace()?.reset_setup()?;
            self.setup_context = None;
        }
        if matches!(
            request.operation.as_str(),
            "setup_test"
                | "setup_poll"
                | "setup_review"
                | "setup_confirm"
                | "setup_action_review"
                | "setup_action_confirm"
                | "setup_action_poll"
        ) && args["context"].as_str() != self.setup_context.as_deref()
        {
            return Err(
                "Setup target changed; reopen its settings before continuing. No action was taken."
                    .into(),
            );
        }
        match request.operation.as_str() {
            "web_settings" => self.ports.web_settings.view(),
            "web_settings_review" => self.ports.web_settings.review(
                &args["policy"],
                args["base"]
                    .as_str()
                    .ok_or("Load the current policy first")?,
            ),
            "web_settings_confirm" => self.ports.web_settings.confirm(
                &args["policy"],
                args["base"]
                    .as_str()
                    .ok_or("Missing expected policy base")?,
                args["digest"].as_str().ok_or("Review settings first")?,
            ),
            "workspace" => Ok(self.metadata()),
            "component_settings" => Ok(json!(self.workspace()?.component_settings()?)),
            "setup_begin" => {
                if args["context"].as_str() != self.setup_context.as_deref() {
                    return Ok(json!({"reset":false}));
                }
                self.workspace()?.reset_setup()?;
                self.setup_context = None;
                Ok(json!({"reset":true}))
            }
            "setup_runtime_load" => self.start_runtime(None),
            "setup_runtime_poll" => {
                let job = self.runtime_job.to_string();
                if args["job"].as_str() != Some(job.as_str()) || self.runtime_job == 0 {
                    return Err(
                        "Runtime settings job changed; reload desired settings before retrying"
                            .into(),
                    );
                }
                if let Some(result) = &self.runtime_result {
                    return result.clone();
                }
                if let Some(result) = self.workspace()?.poll_settings() {
                    self.runtime_pending = false;
                    let encoded = result.map(|view| json!({"pending":false,"job":job,"view":{"revision":view.revision.to_string(),
                        "fields":view.fields.into_iter().map(|f| json!({"name":f.name,"value":f.value.to_string(),"zeroAllowed":f.zero_allowed})).collect::<Vec<_>>()}}));
                    self.runtime_result = Some(encoded.clone());
                    encoded
                } else {
                    Ok(json!({"pending":true,"job":job}))
                }
            }
            "setup_runtime_save" => {
                if args["confirmed"].as_bool() != Some(true) {
                    return Err("Review and explicitly confirm this runtime setting first".into());
                }
                let edit = kyubi_core::configuration::SettingsEdit {
                    expected: args["expected"]
                        .as_str()
                        .ok_or("Load the desired revision first")?
                        .parse()
                        .map_err(|_| "Invalid expected revision")?,
                    name: args["name"]
                        .as_str()
                        .ok_or("Choose a declared field")?
                        .to_owned(),
                    value: args["value"]
                        .as_str()
                        .ok_or("Use an unsigned decimal string")?
                        .parse()
                        .map_err(
                            |_| "Enter a whole unsigned value within the supported integer range",
                        )?,
                };
                self.start_runtime(Some(edit))
            }
            "setup_edit_connection" => {
                let id = DeviceId::new(args["source"].as_str().ok_or("Choose a connection")?)
                    .map_err(|e| e.to_string())?;
                let (draft, immutable) = self.workspace()?.edit_connection_settings(&id)?;
                let adapter = self
                    .workspace()?
                    .setup_adapters()?
                    .into_iter()
                    .find(|a| a.id == draft.adapter)
                    .ok_or("Settings declaration unavailable")?;
                let session = self.bind_setup_context()?;
                Ok(
                    json!({"adapter":adapter,"draft":draft,"immutable":immutable,"session":session,
                    "context":{"summary":"Edit connection settings","details":[["Connection",id.as_str()],["Activation","Test, review and save. Check runtime activation separately."]]}}),
                )
            }
            "setup_edit_component" => {
                let editor = self.workspace()?.edit_component_settings(
                    args["owner"].as_str().ok_or("Choose a settings owner")?,
                )?;
                let session = self.bind_setup_context()?;
                Ok(
                    json!({"adapter":editor.adapter,"draft":editor.draft,"immutable":[],"session":session,"context":Self::report(editor.context)}),
                )
            }
            "setup_edit_source" => {
                let key = SignalKey {
                    device: DeviceId::new(args["source"].as_str().ok_or("Missing connection")?)
                        .map_err(|e| e.to_string())?,
                    address: ChannelAddress::new(
                        args["address"].as_str().ok_or("Missing source address")?,
                    )
                    .map_err(|e| e.to_string())?,
                };
                let editor = self.workspace()?.edit_source_settings(&key)?;
                let session = self.bind_setup_context()?;
                Ok(
                    json!({"adapter":editor.adapter,"draft":editor.draft,"immutable":[],"session":session,"context":Self::report(editor.context)}),
                )
            }
            "status" => (self.ports.status)(),
            "catalogue" => {
                if let Some(error) = &self.catalogue_error {
                    return Err(error.clone());
                }
                let query = args["query"].as_str().unwrap_or("");
                let source = match args.get("source") {
                    None | Some(Value::Null) => None,
                    Some(Value::String(value)) if value.is_empty() => None,
                    Some(Value::String(value)) => {
                        DeviceId::new(value.clone()).map_err(|e| e.to_string())?;
                        Some(value.as_str())
                    }
                    _ => return Err("Connection scope must be an exact source ID".into()),
                };
                if query.len() > self.policy.query_max_bytes.get() {
                    return Err("Query exceeds configured byte budget".into());
                }
                if args["revision"].as_u64() != Some(self.revision) {
                    return Err("Catalogue revision changed. Reload the first page.".into());
                }
                self.catalogue.query(
                    query,
                    args["offset"].as_u64().unwrap_or(0),
                    self.policy.page_records.get(),
                    self.revision,
                    source,
                )
            }
            "reference" => {
                let kind = match args["kind"].as_str() {
                    Some("model") => WorkspaceReferenceKind::Model,
                    Some("ontology") => WorkspaceReferenceKind::Ontology,
                    _ => return Err("Choose Model or Ontology".into()),
                };
                let reference = (self.ports.reference)(kind)?;
                let offset = usize::try_from(args["offset"].as_u64().unwrap_or(0))
                    .map_err(|_| "Reference offset exceeds this platform's address range")?;
                Ok(
                    json!({"summary":reference.summary,"total":reference.entries.len(),"entries":reference.entries.iter().skip(offset).take(self.policy.page_records.get()).map(|e|json!({"label":e.label,"class":e.class,"details":e.details})).collect::<Vec<_>>(),"editable":false}),
                )
            }
            "ontology_graph" => {
                let query = args["query"].as_str().unwrap_or("");
                if query.len() > self.policy.query_max_bytes.get() {
                    return Err("Ontology query exceeds configured budget".into());
                }
                (self.ports.ontology)()?.view(
                    query,
                    args["focus"].as_str(),
                    self.policy.page_records.get(),
                )
            }
            "evidence" => self.evidence(&args, false),
            "business" => self.evidence(&args, true),
            "discover" => {
                self.check_revision(&args)?;
                let id = DeviceId::new(args["source"].as_str().ok_or("Choose a connection")?)
                    .map_err(|e| e.to_string())?;
                let draft = self.draft.clone();
                self.workspace()?.browse(&id, draft)?;
                Ok(json!({"pending":true}))
            }
            "poll_discovery" => {
                if let Some(result) = self.workspace()?.poll() {
                    let load = result?;
                    self.catalogue.replace(&load.workspace)?;
                    self.draft = Some(load.workspace);
                    self.notice = load.notice;
                    self.saved = load.saved;
                    self.changed()?;
                    Ok(json!({"pending":false,"workspace":self.metadata()}))
                } else {
                    Ok(json!({"pending":true}))
                }
            }
            "cancel" => {
                self.workspace()?.cancel();
                Ok(json!({"cancelled":true}))
            }
            "edit" => self.edit(&args),
            "save" => {
                self.check_revision(&args)?;
                let draft = self.draft.clone().ok_or("No draft to save")?;
                self.workspace()?.save(&draft)?;
                self.saved = true;
                Ok(self.metadata())
            }
            "review" => {
                self.check_revision(&args)?;
                let draft = self.draft.clone().ok_or("No draft to review")?;
                let summary = self.workspace()?.preview(&draft)?;
                self.preview = Some(summary.clone());
                Ok(
                    json!({"summary":summary,"revision":self.revision,"activation":"Review changes desired configuration; actual runtime activation requires independent evidence."}),
                )
            }
            "apply" => {
                self.check_revision(&args)?;
                if self.preview.is_none() || args["confirmed"].as_bool() != Some(true) {
                    return Err("Review and explicitly confirm these exact changes first".into());
                }
                let draft = self.draft.clone().ok_or("No draft")?;
                let load = self.workspace()?.apply(&draft)?;
                self.catalogue_error = self.catalogue.replace(&load.workspace).err();
                self.draft = Some(load.workspace);
                self.notice = load.notice;
                self.saved = load.saved;
                self.changed()?;
                Ok(self.metadata())
            }
            "setup_test" => {
                self.workspace()?
                    .start_setup_test(&Self::draft_arg(&args)?)?;
                Ok(json!({"pending":true}))
            }
            "setup_poll" => match self.workspace()?.poll_setup_test() {
                Some(result) => Ok(json!({"pending":false,"report":Self::report(result?)})),
                None => Ok(json!({"pending":true})),
            },
            "setup_action_review" => {
                let review = self.workspace()?.review_setup_action(
                    &Self::draft_arg(&args)?,
                    args["action"].as_str().ok_or("Choose a declared action")?,
                )?;
                Ok(json!({"digest":review.digest,"report":Self::report(review.report)}))
            }
            "setup_action_confirm" => {
                self.workspace()?.start_setup_action(
                    &Self::draft_arg(&args)?,
                    args["action"].as_str().ok_or("Missing action")?,
                    args["digest"]
                        .as_str()
                        .ok_or("Review the exact action first")?,
                )?;
                Ok(json!({"pending":true}))
            }
            "setup_action_poll" => match self.workspace()?.poll_setup_action() {
                Some(result) => Ok(json!({"pending":false,"report":Self::report(result?)})),
                None => Ok(json!({"pending":true})),
            },
            "setup_review" => {
                let review = self.workspace()?.review_setup(&Self::draft_arg(&args)?)?;
                Ok(json!({"digest":review.digest,"report":Self::report(review.report)}))
            }
            "setup_confirm" => {
                let before: BTreeSet<_> = self
                    .workspace()?
                    .connections()
                    .into_iter()
                    .map(|c| c.id)
                    .collect();
                let message = self.workspace()?.confirm_setup(
                    &Self::draft_arg(&args)?,
                    args["digest"]
                        .as_str()
                        .ok_or("Review this exact connection first")?,
                )?;
                let mut added = self
                    .workspace()?
                    .connections()
                    .into_iter()
                    .filter(|c| !before.contains(&c.id));
                let source = added.next().map(|c| c.id);
                let source = if added.next().is_none() { source } else { None };
                self.setup_context = None;
                self.changed()?;
                Ok(
                    json!({"message":message,"source":source.map(|id| id.to_string()),"workspace":self.metadata()}),
                )
            }
            _ => Err("Unsupported management operation; no action was taken".into()),
        }
    }
}

fn matches_business(e: &kyubi_core::inspect::Evidence, kind: LogKind, args: &Value) -> bool {
    if kind == LogKind::Write
        && !matches!(
            e.kind,
            kyubi_core::RecordType::BusinessActionAudit | kyubi_core::RecordType::BusinessExecution
        )
    {
        return false;
    }
    ["source", "scope", "entity", "status"].iter().all(|field| {
        args[*field]
            .as_str()
            .filter(|v| !v.is_empty())
            .is_none_or(|value| match *field {
                "source" => {
                    e.business
                        .as_ref()
                        .is_some_and(|b| b.group.instance == value)
                        || e.details
                            .iter()
                            .any(|(name, v)| name == "Source" && v == value)
                }
                "entity" => e.business.as_ref().is_some_and(|b| b.group.entity == value),
                "status" => e
                    .business
                    .as_ref()
                    .and_then(|b| b.status.as_ref())
                    .is_some_and(|s| s == value),
                _ => false,
            })
    })
}

#[cfg(test)]
mod filter_tests {
    #![allow(clippy::expect_used)]
    use super::*;
    #[test]
    fn connection_filter_is_exact_and_never_a_prefix_match() {
        use kyubi_core::inspect::*;
        let evidence = Evidence {
            reference: kyubi_core::RecordRef {
                log: kyubi_core::LogId::raw(kyubi_core::EdgeId::new("test").expect("fixture")),
                seq: SeqId::new(1).expect("fixture"),
            },
            hash: kyubi_core::Hash32::from_bytes([0; 32]),
            previous: kyubi_core::Hash32::from_bytes([0; 32]),
            kind: kyubi_core::RecordType::BusinessObservation,
            at: None,
            device: None,
            channel: None,
            command: None,
            business: Some(BusinessPreview {
                group: BusinessGroup {
                    scope: "site".into(),
                    instance: "plant-ab".into(),
                    entity: "vendor.work-order".into(),
                },
                external_id: "same-id".into(),
                resource: "Work order".into(),
                label: "WO-1".into(),
                status: Some("Open".into()),
                deleted: false,
            }),
            summary: String::new(),
            details: Vec::new(),
            links: Vec::new(),
        };
        assert!(!matches_business(
            &evidence,
            LogKind::Raw,
            &json!({"source":"plant-a"})
        ));
        assert!(matches_business(
            &evidence,
            LogKind::Raw,
            &json!({"source":"plant-ab","entity":"vendor.work-order","status":"Open"})
        ));
    }
}
