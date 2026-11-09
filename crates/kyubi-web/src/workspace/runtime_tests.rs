#![allow(clippy::unwrap_used)]
use super::*;
use kyubi_core::{
    Hash32,
    configuration::{SettingField, SettingsEdit, SettingsView},
    inspect::{InspectError, Page},
    mapping_workspace::{WorkspaceConnection, WorkspaceLoad},
};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

struct SettingsPort {
    starts: Arc<AtomicUsize>,
    result: Option<SettingsView>,
}
impl WorkspaceIo for SettingsPort {
    fn connections(&self) -> Vec<WorkspaceConnection> {
        vec![]
    }
    fn resume(&mut self) -> Result<Option<WorkspaceLoad>, String> {
        Ok(None)
    }
    fn browse(&mut self, _: &DeviceId, _: Option<MappingWorkspace>) -> Result<(), String> {
        Err("unused fixture port".into())
    }
    fn poll(&mut self) -> Option<Result<WorkspaceLoad, String>> {
        None
    }
    fn cancel(&mut self) {}
    fn save(&mut self, _: &MappingWorkspace) -> Result<(), String> {
        Err("unused fixture port".into())
    }
    fn preview(&self, _: &MappingWorkspace) -> Result<String, String> {
        Err("unused fixture port".into())
    }
    fn apply(&mut self, _: &MappingWorkspace) -> Result<WorkspaceLoad, String> {
        Err("unused fixture port".into())
    }
    fn edit_source_settings(
        &mut self,
        source: &SignalKey,
    ) -> Result<kyubi_core::connection_setup::SettingsEditor, String> {
        Ok(kyubi_core::connection_setup::SettingsEditor {
            adapter: kyubi_core::connection_setup::SetupAdapter {
                id: "fixture-settings".into(),
                label: "Fixture".into(),
                description: "Dispatch guard fixture only".into(),
                fields: vec![],
                actions: vec![],
            },
            draft: SetupDraft {
                adapter: "fixture-settings".into(),
                values: Default::default(),
            },
            context: SetupReport {
                summary: source.address.to_string(),
                details: vec![],
            },
        })
    }
    fn confirm_setup(&mut self, _: &SetupDraft, _: &str) -> Result<String, String> {
        self.starts.fetch_add(1, Ordering::SeqCst);
        Ok("fixture confirmation".into())
    }
    fn start_settings(&mut self, _: Option<SettingsEdit>) -> Result<(), String> {
        self.starts.fetch_add(1, Ordering::SeqCst);
        self.result = Some(SettingsView {
            revision: Hash32::from_bytes([3; 32]),
            fields: vec![SettingField {
                name: "fixture.count".into(),
                value: 9_007_199_254_740_993,
                zero_allowed: false,
            }],
        });
        Ok(())
    }
    fn poll_settings(&mut self) -> Option<Result<SettingsView, String>> {
        self.result.take().map(Ok)
    }
}
struct NoEvidence;
impl EvidenceRead for NoEvidence {
    fn page(&mut self, _: &PageRequest) -> Result<Page, InspectError> {
        Err(InspectError::Unavailable("unused fixture".into()))
    }
    fn head(&mut self, _: LogKind) -> Result<Option<SeqId>, InspectError> {
        Ok(None)
    }
}
fn runtime_fixture() -> (Services, Arc<AtomicUsize>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let starts = Arc::new(AtomicUsize::new(0));
    let policy = Policy::parse(crate::policy::DEFAULTS).unwrap();
    let services = Services::new(
        Ports {
            packages: Err("No package fixture".into()),
            editable: true,
            workspace: Ok(Box::new(SettingsPort {
                starts: starts.clone(),
                result: None,
            })),
            ontology: Box::new(|| Err("unused fixture".into())),
            web_settings: crate::policy::FilePolicy::new(
                &dir.path().join("web.toml"),
                policy.query_max_bytes,
            ),
            evidence: Box::new(NoEvidence),
            business: Box::new(NoEvidence),
            status: Box::new(|| Err("unused fixture".into())),
            reference: Box::new(|_| Err("unused fixture".into())),
        },
        policy,
    )
    .unwrap();
    (services, starts, dir)
}
#[test]
fn runtime_jobs_resume_replay_results_and_refuse_stale_or_overlapping_mutations() {
    let (mut services, starts, _dir) = runtime_fixture();
    let call = |s: &mut Services, op: &str, args: Value| {
        s.handle(Request {
            operation: op.into(),
            arguments: args,
        })
    };
    let first = call(&mut services, "setup_runtime_load", json!({})).unwrap();
    let resumed = call(&mut services, "setup_runtime_load", json!({})).unwrap();
    assert_eq!(first["job"], resumed["job"]);
    assert_eq!(starts.load(Ordering::SeqCst), 1);
    let save = json!({"expected":Hash32::from_bytes([3;32]).to_string(),"name":"fixture.count","value":"1","confirmed":true});
    assert!(
        call(&mut services, "setup_runtime_save", save)
            .unwrap_err()
            .contains("in progress")
    );
    assert!(
        call(
            &mut services,
            "setup_runtime_poll",
            json!({"job":"foreign"})
        )
        .is_err()
    );
    let result = call(
        &mut services,
        "setup_runtime_poll",
        json!({"job":first["job"]}),
    )
    .unwrap();
    assert_eq!(result["view"]["fields"][0]["value"], "9007199254740993");
    assert_eq!(
        call(
            &mut services,
            "setup_runtime_poll",
            json!({"job":first["job"]})
        )
        .unwrap(),
        result
    );
    assert_eq!(starts.load(Ordering::SeqCst), 1);
    let next = call(&mut services, "setup_runtime_load", json!({})).unwrap();
    assert_ne!(first["job"], next["job"]);
    assert!(
        call(
            &mut services,
            "setup_runtime_poll",
            json!({"job":first["job"]})
        )
        .is_err()
    );
    services.ports.editable = false;
    assert!(call(&mut services, "setup_runtime_load", json!({})).is_err());
    assert_eq!(starts.load(Ordering::SeqCst), 2);
}

#[test]
fn setup_context_refuses_a_superseded_source_editor_before_any_confirmation() {
    let (mut services, starts, _dir) = runtime_fixture();
    let call = |s: &mut Services, op: &str, args: Value| {
        s.handle(Request {
            operation: op.into(),
            arguments: args,
        })
    };
    let a = call(
        &mut services,
        "setup_edit_source",
        json!({"source":"same-source","address":"a"}),
    )
    .unwrap();
    let b = call(
        &mut services,
        "setup_edit_source",
        json!({"source":"same-source","address":"b"}),
    )
    .unwrap();
    assert_ne!(a["session"], b["session"]);
    assert_eq!(
        call(
            &mut services,
            "setup_begin",
            json!({"context":a["session"]})
        )
        .unwrap()["reset"],
        false
    );
    assert_eq!(services.setup_context.as_deref(), b["session"].as_str());
    let stale = json!({"context":a["session"],"draft":{"adapter":"fixture-settings","values":{}},"digest":"fixture"});
    assert!(
        call(&mut services, "setup_test", stale.clone())
            .unwrap_err()
            .contains("target changed")
    );
    assert!(
        call(&mut services, "setup_confirm", stale)
            .unwrap_err()
            .contains("target changed")
    );
    assert_eq!(starts.load(Ordering::SeqCst), 0);
    call(&mut services,"setup_confirm",json!({"context":b["session"],"draft":{"adapter":"fixture-settings","values":{}},"digest":"fixture"})).unwrap();
    assert_eq!(starts.load(Ordering::SeqCst), 1);
    assert!(services.setup_context.is_none());
}
