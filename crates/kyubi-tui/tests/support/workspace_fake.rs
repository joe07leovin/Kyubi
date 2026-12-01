#![allow(dead_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "fixture fakes name their failures"
)]
use kyubi_context::mapping_review::ReviewSession;
use kyubi_context::mapping_revision::ExportMetadata;
use kyubi_context::mapping_rules::RawMappingRow;
use kyubi_context::mapping_workspace::*;
use kyubi_context::ports::WorkspaceIo;
use kyubi_core::{ChannelAddress, DeviceId, PayloadEncoding, SourceChannel};
use std::sync::{Arc, Mutex};

pub fn draft() -> MappingWorkspace {
    let sources = (0..4)
        .map(|i| SourceChannel {
            device: DeviceId::new("batch-plc").unwrap(),
            adapter: "fixture-adapter".into(),
            address: ChannelAddress::new(format!(
                "nsu=urn:line;s=U{}.TK201.{}",
                if i < 2 { 200 } else { 300 },
                if i % 2 == 0 { "LT" } else { "TT" }
            ))
            .unwrap(),
            encoding: PayloadEncoding::F64Be,
        })
        .collect::<Vec<_>>();
    let rows = sources
        .iter()
        .enumerate()
        .map(|(i, c)| {
            RawMappingRow {
                row: i + 2,
                device: c.device.to_string(),
                address: c.address.to_string(),
                equipment: if i == 0 { "TK-201温度" } else { "TK-201" }.into(),
                signal: if i % 2 == 0 { "level" } else { "temperature" }.into(),
                equipment_class: "tank".into(),
                signal_property: if i % 2 == 0 { "level" } else { "temperature" }.into(),
                confidence: if i % 2 == 0 { "High" } else { "Medium" }.into(),
                confidence_reason: "Name and engineering metadata match".into(),
                status: "suggested".into(),
                ..Default::default()
            }
            .with_cells([
                ("site", "pbg".into()),
                ("area", "mixing".into()),
                ("unit", if i < 2 { "u200" } else { "u300" }.into()),
            ])
        })
        .collect();
    MappingWorkspace::new(
        ReviewSession::new(rows, vec![], schema_fixture::schema()),
        sources,
        vec![],
        WorkspaceBase {
            mapping: ExportMetadata {
                base_digest: "none".into(),
                captured_at: "2026-11-03 00:00 UTC".into(),
            },
            collection_digest: "a".repeat(64),
        },
    )
    .unwrap()
}
#[derive(Default)]
pub struct State {
    pub configured_connections: Option<Vec<WorkspaceConnection>>,
    pub browsed_connection: Option<DeviceId>,
    pub setup_test_details: Option<Vec<(String, String)>>,
    pub source_edit: Option<kyubi_adapter_contract::connection_setup::SettingsEditor>,
    pub source_requested: Option<SignalKey>,
    pub setup_review_details: Option<Vec<(String, String)>>,
    pub settings_result:
        Option<Result<kyubi_adapter_contract::configuration::SettingsView, String>>,
    pub settings_edit: Option<kyubi_adapter_contract::configuration::SettingsEdit>,
    pub settings_started: bool,
    pub patterns: Vec<kyubi_context::mapping_template::EquipmentTemplate>,
    pub begins: usize,
    pub cancels: usize,
    pub saves: usize,
    pub applies: usize,
    pub saved: Option<MappingWorkspace>,
    pub queued: Option<Result<WorkspaceLoad, String>>,
    pub fail_apply: bool,
    pub fail_save: bool,
    pub not_saved_after_apply: bool,
    pub confirmed_connection: Option<String>,
    pub business_delivery_started: bool,
    pub setup_adapters: Vec<kyubi_adapter_contract::connection_setup::SetupAdapter>,
    pub setup_initial: Option<kyubi_adapter_contract::connection_setup::SetupDraft>,
    pub setup_edit: Option<(
        kyubi_adapter_contract::connection_setup::SetupDraft,
        Vec<String>,
    )>,
    pub setup_tested: Option<kyubi_adapter_contract::connection_setup::SetupDraft>,
    pub setup_confirmed: bool,
    pub setup_action_started: bool,
    pub setup_action_completed: bool,
}
pub struct Fake {
    pub state: Arc<Mutex<State>>,
    pub initial: Option<MappingWorkspace>,
}
impl WorkspaceIo for Fake {
    fn start_settings(
        &mut self,
        edit: Option<kyubi_adapter_contract::configuration::SettingsEdit>,
    ) -> Result<(), String> {
        let mut state = self.state.lock().unwrap();
        state.settings_started = true;
        state.settings_edit = edit;
        Ok(())
    }
    fn poll_settings(
        &mut self,
    ) -> Option<Result<kyubi_adapter_contract::configuration::SettingsView, String>> {
        self.state.lock().unwrap().settings_result.take()
    }

    fn review_setup_action(
        &self,
        _draft: &kyubi_adapter_contract::connection_setup::SetupDraft,
        _action: &str,
    ) -> Result<kyubi_adapter_contract::connection_setup::SetupReview, String> {
        Ok(kyubi_adapter_contract::connection_setup::SetupReview {
            digest: "action-binding".into(),
            report: kyubi_adapter_contract::connection_setup::SetupReport {
                summary: "Review local preparation".into(),
                details: vec![
                    ("SHA-256".into(), "ab".repeat(32)),
                    (
                        "Verification".into(),
                        "Compare independently before confirming".into(),
                    ),
                ],
            },
        })
    }
    fn start_setup_action(
        &mut self,
        _draft: &kyubi_adapter_contract::connection_setup::SetupDraft,
        _action: &str,
        digest: &str,
    ) -> Result<(), String> {
        assert_eq!(digest, "action-binding");
        let mut state = self.state.lock().unwrap();
        state.setup_action_started = true;
        state.setup_action_completed = false;
        Ok(())
    }
    fn poll_setup_action(
        &mut self,
    ) -> Option<Result<kyubi_adapter_contract::connection_setup::SetupReport, String>> {
        let mut state = self.state.lock().unwrap();
        if state.setup_action_started && !state.setup_action_completed {
            state.setup_action_completed = true;
            Some(Ok(kyubi_adapter_contract::connection_setup::SetupReport {
                summary: "Local preparation completed".into(),
                details: vec![("Public certificate".into(), "fixture/own/cert.der".into())],
            }))
        } else {
            None
        }
    }
    fn setup_action_busy(&self) -> bool {
        let state = self.state.lock().unwrap();
        state.setup_action_started && !state.setup_action_completed
    }
    fn take_setup_draft(&mut self) -> Option<kyubi_adapter_contract::connection_setup::SetupDraft> {
        self.state.lock().unwrap().setup_initial.take()
    }
    fn setup_adapters(
        &self,
    ) -> Result<Vec<kyubi_adapter_contract::connection_setup::SetupAdapter>, String> {
        Ok(self.state.lock().unwrap().setup_adapters.clone())
    }
    fn edit_source_settings(
        &mut self,
        source: &SignalKey,
    ) -> Result<kyubi_adapter_contract::connection_setup::SettingsEditor, String> {
        let mut state = self.state.lock().unwrap();
        state.source_requested = Some(source.clone());
        state
            .source_edit
            .clone()
            .ok_or_else(|| "Source settings unavailable".into())
    }
    fn edit_connection_settings(
        &mut self,
        _connection: &DeviceId,
    ) -> Result<
        (
            kyubi_adapter_contract::connection_setup::SetupDraft,
            Vec<String>,
        ),
        String,
    > {
        self.state
            .lock()
            .unwrap()
            .setup_edit
            .clone()
            .ok_or_else(|| "Settings unavailable".into())
    }
    fn start_setup_test(
        &mut self,
        draft: &kyubi_adapter_contract::connection_setup::SetupDraft,
    ) -> Result<(), String> {
        self.state.lock().unwrap().setup_tested = Some(draft.clone());
        Ok(())
    }
    fn poll_setup_test(
        &mut self,
    ) -> Option<Result<kyubi_adapter_contract::connection_setup::SetupReport, String>> {
        Some(Ok(kyubi_adapter_contract::connection_setup::SetupReport {
            summary: "Business fixture reachable".into(),
            details: self
                .state
                .lock()
                .unwrap()
                .setup_test_details
                .clone()
                .unwrap_or_else(|| vec![("Resources".into(), "Assets, orders".into())]),
        }))
    }
    fn review_setup(
        &mut self,
        draft: &kyubi_adapter_contract::connection_setup::SetupDraft,
    ) -> Result<kyubi_adapter_contract::connection_setup::SetupReview, String> {
        assert_eq!(
            self.state.lock().unwrap().setup_tested.as_ref(),
            Some(draft)
        );
        Ok(kyubi_adapter_contract::connection_setup::SetupReview {
            digest: "review-binding".into(),
            report: kyubi_adapter_contract::connection_setup::SetupReport {
                summary: "Review business fixture".into(),
                details: self
                    .state
                    .lock()
                    .unwrap()
                    .setup_review_details
                    .clone()
                    .unwrap_or_else(|| vec![("Source".into(), draft.adapter.clone())]),
            },
        })
    }
    fn confirm_setup(
        &mut self,
        draft: &kyubi_adapter_contract::connection_setup::SetupDraft,
        digest: &str,
    ) -> Result<String, String> {
        let mut state = self.state.lock().unwrap();
        assert_eq!(state.setup_tested.as_ref(), Some(draft));
        assert_eq!(digest, "review-binding");
        state.setup_confirmed = true;
        Ok("Fixture configured".into())
    }
    fn start_business_preview(&mut self) -> Result<(), String> {
        Ok(())
    }

    fn poll_business_preview(&mut self) -> Option<Result<String, String>> {
        Some(Ok("plant/maintenance · WorkOrder".into()))
    }
    fn review_business_delivery(&self) -> Result<String, String> {
        Ok("plant/maintenance to local ingress".into())
    }
    fn start_business_delivery(&mut self) -> Result<(), String> {
        self.state.lock().unwrap().business_delivery_started = true;
        Ok(())
    }
    fn poll_business_delivery(&mut self) -> Option<Result<String, String>> {
        Some(Ok("Delivered fixture".into()))
    }
    fn storage_paths(&self) -> Option<kyubi_core::WorkspaceStoragePaths> {
        Some(kyubi_core::WorkspaceStoragePaths {
            config: "fixture/channels.toml".into(),
            state: "fixture/state".into(),
            wal: "fixture/raw".into(),
        })
    }

    fn start_storage_check(&mut self) -> Result<(), String> {
        Ok(())
    }

    fn poll_storage_check(&mut self) -> Option<Result<String, String>> {
        Some(Ok("fixture-fs".into()))
    }

    fn start_connection_preview(
        &mut self,
        draft: &kyubi_core::ConnectionPreviewDraft,
    ) -> Result<(), String> {
        if draft.id == "p" {
            Ok(())
        } else {
            Err("Enter connection ID".into())
        }
    }

    fn poll_connection_preview(&mut self) -> Option<Result<String, String>> {
        Some(Ok("Connected. Discovered fixture signals.".into()))
    }

    fn save_connection_proposal(
        &mut self,
        _draft: &kyubi_core::ConnectionPreviewDraft,
    ) -> Result<String, String> {
        Ok("Saved inactive proposal".into())
    }
    fn review_first_connection(
        &self,
        draft: &kyubi_core::ConnectionPreviewDraft,
    ) -> Result<kyubi_core::ConnectionReview, String> {
        Ok(kyubi_core::ConnectionReview {
            digest: draft.id.clone(),
            summary: format!("Review {}", draft.id),
        })
    }

    fn confirm_first_connection(
        &mut self,
        draft: &kyubi_core::ConnectionPreviewDraft,
        digest: &str,
    ) -> Result<String, String> {
        if draft.id != digest {
            return Err("Review changed".into());
        }
        self.state.lock().unwrap().confirmed_connection = Some(draft.id.clone());
        Ok("Configured fixture".into())
    }
    fn reference(
        &self,
        kind: kyubi_core::WorkspaceReferenceKind,
    ) -> Result<kyubi_core::WorkspaceReference, String> {
        use kyubi_core::{WorkspaceReference, WorkspaceReferenceEntry, WorkspaceReferenceKind};
        let entries = match kind {
            WorkspaceReferenceKind::Model => vec![
                WorkspaceReferenceEntry {
                    label: "pbg / mixing / u200 / tank-201".into(),
                    class: Some("tank".into()),
                    details: vec!["level | batch-plc | m".into()],
                },
                WorkspaceReferenceEntry {
                    label: "pbg / mixing / u200 / vessel-202".into(),
                    class: Some("vessel".into()),
                    details: vec!["pressure | batch-plc | bar".into()],
                },
            ],
            WorkspaceReferenceKind::Ontology => ["vessel", "tank"]
                .into_iter()
                .map(|label| WorkspaceReferenceEntry {
                    label: label.into(),
                    class: None,
                    details: vec![format!("Rules for {label}")],
                })
                .collect(),
        };
        Ok(WorkspaceReference {
            summary: "Test reference".into(),
            entries,
        })
    }

    fn connections(&self) -> Vec<WorkspaceConnection> {
        self.state
            .lock()
            .unwrap()
            .configured_connections
            .clone()
            .unwrap_or_else(|| {
                vec![WorkspaceConnection {
                    id: DeviceId::new("batch-plc").unwrap(),
                    description: "Fixture adapter configured".into(),
                }]
            })
    }
    fn resume(&mut self) -> Result<Option<WorkspaceLoad>, String> {
        Ok(self.initial.take().map(|workspace| WorkspaceLoad {
            workspace,
            saved: true,
            notice: "Retained metadata; no live readings".into(),
        }))
    }
    fn browse(&mut self, device: &DeviceId, _: Option<MappingWorkspace>) -> Result<(), String> {
        let mut state = self.state.lock().unwrap();
        state.begins += 1;
        state.browsed_connection = Some(device.clone());
        Ok(())
    }
    fn poll(&mut self) -> Option<Result<WorkspaceLoad, String>> {
        self.state.lock().unwrap().queued.take()
    }
    fn cancel(&mut self) {
        let mut s = self.state.lock().unwrap();
        s.cancels += 1;
        s.queued = None;
    }
    fn templates(&self) -> Result<Vec<String>, String> {
        Ok(self
            .state
            .lock()
            .unwrap()
            .patterns
            .iter()
            .map(|p| p.name.clone())
            .collect())
    }
    fn capture_template(
        &mut self,
        w: &MappingWorkspace,
        key: &SignalKey,
        name: &str,
    ) -> Result<(), String> {
        let pattern =
            kyubi_context::mapping_template::capture(w, key, name).map_err(|e| e.to_string())?;
        self.state.lock().unwrap().patterns.push(pattern);
        Ok(())
    }
    fn propose_template(
        &self,
        w: &MappingWorkspace,
        key: &SignalKey,
        name: &str,
    ) -> Result<kyubi_context::mapping_template::TemplateProposal, String> {
        let patterns = &self.state.lock().unwrap().patterns;
        let pattern = patterns
            .iter()
            .find(|p| p.name == name)
            .ok_or_else(|| "no pattern".to_owned())?;
        kyubi_context::mapping_template::propose(w, pattern, key).map_err(|e| e.to_string())
    }
    fn save(&mut self, w: &MappingWorkspace) -> Result<(), String> {
        let mut s = self.state.lock().unwrap();
        if s.fail_save {
            return Err("external draft edit; save refused".into());
        }
        s.saves += 1;
        s.saved = Some(w.clone());
        Ok(())
    }
    fn preview(&self, w: &MappingWorkspace) -> Result<String, String> {
        Ok(format!(
            "Whole workspace: {} rows (includes hidden rows)\nCollection {} | mapping {}\nRestart required.",
            w.review().entries().len(),
            w.collection().len(),
            w.review().counts().yes
        ))
    }
    fn apply(&mut self, w: &MappingWorkspace) -> Result<WorkspaceLoad, String> {
        let mut s = self.state.lock().unwrap();
        if s.fail_apply {
            return Err("stale base; re-export".into());
        }
        s.applies += 1;
        Ok(WorkspaceLoad {
            workspace: w.clone(),
            saved: !s.not_saved_after_apply,
            notice: "Stored; restart required".into(),
        })
    }
}
pub fn app() -> (kyubi_tui::workspace::WorkspaceApp, Arc<Mutex<State>>) {
    let state = Arc::new(Mutex::new(State::default()));
    let mut app = kyubi_tui::workspace::WorkspaceApp::new(Box::new(Fake {
        state: state.clone(),
        initial: Some(draft()),
    }));
    app.utf8 = true;
    app.no_color = false;
    app.nerd_icons = false;
    (app, state)
}
pub fn key(c: char) -> crossterm::event::KeyEvent {
    crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::Char(c),
        crossterm::event::KeyModifiers::NONE,
    )
}

#[path = "../../../kyubi-context/tests/support/schema.rs"]
pub mod schema_fixture;
