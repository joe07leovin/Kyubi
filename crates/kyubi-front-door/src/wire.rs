//! Borrowed HTTP views of the existing engine shapes. Encoding streams through
//! the shared bounded serializer, without building another status cache or JSON tree.
use kyubi_adapter_contract::operations::{
    FaceStatus, Phase as EnginePhase, Snapshot, SourceStatus,
};
use kyubi_engine_api::*;
use serde::{
    Serialize, Serializer,
    ser::{SerializeMap, SerializeSeq},
};
use std::fmt;
pub(crate) enum Reply {
    LinkAdmin(kyubi_engine_api::link::AdminReply),
    Look(Box<LookReply>),
    Review(ReviewResult),
    Job(JobHandle),
    Progress(Progress),
    Resources(Page<Artifact>),
    Draft(Box<kyubi_engine_api::AskDraftView>),
    SchemaDraft(Box<kyubi_engine_api::SchemaDraftView>),
    DataViews(Box<kyubi_engine_api::DataViewsView>),
    DataAnswer(Box<kyubi_engine_api::DataAnswerView>),
    Upload(kyubi_engine_api::UploadView),
    Uploaded(kyubi_engine_api::DocumentUploaded),
}
impl Serialize for Reply {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::LinkAdmin(value) => value.serialize(s),
            Self::Look(value) => Look(value).serialize(s),
            Self::Review(value) => value.serialize(s),
            Self::Job(value) => value.serialize(s),
            Self::Progress(value) => value.serialize(s),
            Self::Resources(value) => value.serialize(s),
            Self::Draft(value) => value.serialize(s),
            Self::SchemaDraft(value) => value.serialize(s),
            Self::DataViews(value) => value.serialize(s),
            Self::DataAnswer(value) => value.serialize(s),
            Self::Upload(value) => value.serialize(s),
            Self::Uploaded(value) => value.serialize(s),
        }
    }
}
/// A read as the screens receive it, as JSON (Ask the data fills its views from these).
pub fn look_json(reply: &LookReply) -> serde_json::Value {
    serde_json::to_value(Look(reply)).unwrap_or(serde_json::Value::Null)
}
struct Look<'a>(&'a LookReply);
impl Serialize for Look<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self.0 {
            LookReply::Sites(value) => value.serialize(s),
            LookReply::RegisterMap(value) => value.serialize(s),
            LookReply::Status(value) => Status(value).serialize(s),
            LookReply::Health(value) => value.serialize(s),
            LookReply::Lag(value) => value.serialize(s),
            LookReply::Log(value) => value.serialize(s),
            LookReply::Screens(value) => value.serialize(s),
            LookReply::LanguagePacks(value) => value.serialize(s),
            LookReply::Words(value) => value.serialize(s),
            LookReply::LanguageTerms(value) => value.serialize(s),
            LookReply::LanguageTerm(value) => value.serialize(s),
            LookReply::OutputContracts(value) => value.serialize(s),
            LookReply::SourceContracts(value) => value.serialize(s),
            LookReply::SourceCameIn(value) => value.serialize(s),
            LookReply::OutputArrived(value) => value.serialize(s),
            LookReply::OutputPreview(value) => value.serialize(s),
            LookReply::Sources(value) => value.serialize(s),
            LookReply::Readings(value) => value.serialize(s),
            LookReply::Plant(value) => value.serialize(s),
            LookReply::Machines(value) => value.serialize(s),
            LookReply::Measures(value) => value.serialize(s),
            LookReply::Unsure(value) => value.serialize(s),
            LookReply::NameGroups(value) => value.serialize(s),
            LookReply::UnknownWords(value) => value.serialize(s),
            LookReply::SetupDraft(value) => value.serialize(s),
            LookReply::Viewer(value) => value.serialize(s),
            LookReply::SetupChoices(value) => value.serialize(s),
            LookReply::SchemaPreview(value) => value.serialize(s),
            LookReply::SchemaCheck(value) => value.serialize(s),
            LookReply::Rules(value) => value.serialize(s),
            LookReply::Learning(value) => value.serialize(s),
            LookReply::Rule(value) => value.serialize(s),
            LookReply::RuleMoment(value) => value.serialize(s),
            LookReply::Relationships(value) => value.serialize(s),
            LookReply::KindProposals(value) => value.serialize(s),
            LookReply::LinkProposals(value) => value.serialize(s),
            LookReply::LinkDraft(value) => value.serialize(s),
            LookReply::Trend(value) => value.serialize(s),
            LookReply::Schemas(value) => value.serialize(s),
            LookReply::AskSetup(value) => value.serialize(s),
            LookReply::Packages(value) => value.serialize(s),
            LookReply::Schema(value) => value.serialize(s),
            LookReply::SignalNames(value) => value.serialize(s),
            LookReply::Flows(value) => value.serialize(s),
            LookReply::Kept(value) => value.serialize(s),
            LookReply::Guard(value) => value.serialize(s),
            LookReply::Syntax(value) => value.serialize(s),
            LookReply::Why(value) => value.serialize(s),
            LookReply::EvidenceConflicts(value) => value.serialize(s),
            LookReply::TagPattern(value) => value.serialize(s),
            LookReply::Writes(value) => value.serialize(s),
            LookReply::Documents(value) => value.serialize(s),
            LookReply::DocumentFile(value) => value.serialize(s),
            LookReply::DocumentDrawing(value) => value.serialize(s),
            LookReply::MachineKindProposals(value) => value.serialize(s),
            LookReply::Alarms(value) => {
                let mut m = s.serialize_map(Some(2))?;
                m.serialize_entry("items", &Alarms(&value.items))?;
                m.serialize_entry("next", &value.next)?;
                m.end()
            }
        }
    }
}
struct DebugValue<'a, T>(&'a T);
impl<T: fmt::Debug> fmt::Display for DebugValue<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self.0)
    }
}
impl<T: fmt::Debug> Serialize for DebugValue<'_, T> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}
struct Alarms<'a>(&'a [kyubi_core::Alarm]);
impl Serialize for Alarms<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut seq = s.serialize_seq(Some(self.0.len()))?;
        for a in self.0 {
            seq.serialize_element(&Alarm(a))?;
        }
        seq.end()
    }
}
struct Alarm<'a>(&'a kyubi_core::Alarm);
impl Serialize for Alarm<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let a = self.0;
        let mut m = s.serialize_map(Some(4))?;
        m.serialize_entry("at_ms", &a.raised_at.get())?;
        m.serialize_entry("severity", &DebugValue(&a.severity()))?;
        m.serialize_entry("kind", &DebugValue(&a.kind))?;
        m.serialize_entry("location", &DebugValue(&a.location))?;
        m.end()
    }
}
struct Rate<'a>(&'a kyubi_adapter_contract::operations::Rate);
impl Serialize for Rate<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(Some(2))?;
        m.serialize_entry("per_second", &self.0.per_second)?;
        m.serialize_entry("window_us", &self.0.window.as_micros())?;
        m.end()
    }
}
struct Status<'a>(&'a Snapshot);
impl Serialize for Status<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let v = self.0;
        // A future engine field must be handled here rather than silently omitted.
        let Snapshot {
            storage: _,
            version: _,
            instance: _,
            at: _,
            phase: _,
            sealed_values: _,
            sealed_payload_bytes: _,
            sealed_gaps: _,
            values_rate: _,
            payload_rate: _,
            append: _,
            worst_append: _,
            append_failures: _,
            raw_head: _,
            sources: _,
            faces: _,
            decision: _,
        } = v;

        let mut m = s.serialize_map(None)?;
        m.serialize_entry("version", &v.version)?;
        m.serialize_entry("instance", &v.instance.get())?;
        m.serialize_entry("at_ms", &v.at.get())?;
        m.serialize_entry(
            "phase",
            &match v.phase {
                EnginePhase::Running => "running",
                EnginePhase::Stopped => "stopped",
                EnginePhase::Failed => "failed",
            },
        )?;
        m.serialize_entry("sealed_values", &v.sealed_values)?;
        m.serialize_entry("sealed_payload_bytes", &v.sealed_payload_bytes)?;
        m.serialize_entry("sealed_gaps", &v.sealed_gaps)?;
        m.serialize_entry("values_rate", &v.values_rate.as_ref().map(Rate))?;
        m.serialize_entry("payload_rate", &v.payload_rate.as_ref().map(Rate))?;
        m.serialize_entry("append_us", &v.append.map(|d| d.as_micros()))?;
        m.serialize_entry("worst_append_us", &v.worst_append.map(|d| d.as_micros()))?;
        m.serialize_entry("append_failures", &v.append_failures)?;
        m.serialize_entry("raw_head", &v.raw_head.map(|id| id.get()))?;
        m.serialize_entry("sources", &Sources(&v.sources))?;
        m.serialize_entry("faces", &Faces(&v.faces))?;
        m.serialize_entry("storage", &v.storage)?;
        m.serialize_entry("decision", &v.decision.as_ref().map(Decision))?;
        m.end()
    }
}
struct Decision<'a>(&'a kyubi_adapter_contract::operations::DecisionStatus);
impl Serialize for Decision<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let v = self.0;
        let mut m = s.serialize_map(None)?;
        m.serialize_entry("record", &v.record.to_string())?;
        m.serialize_entry("active", &v.active.map(|v| v.to_string()))?;
        m.serialize_entry("candidate", &v.candidate.to_string())?;
        m.serialize_entry("outcome", &DebugValue(&v.outcome))?;
        m.serialize_entry("reason", &v.reason)?;
        m.serialize_entry("imported", &v.imported.as_ref().map(ToString::to_string))?;
        m.end()
    }
}
struct Link<'a>(&'a kyubi_adapter_contract::operations::LinkSample);
impl Serialize for Link<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(Some(2))?;
        m.serialize_entry("state", &self.0.state)?;
        m.serialize_entry("at_ms", &self.0.at.get())?;
        m.end()
    }
}
struct Sources<'a>(&'a [SourceStatus]);
impl Serialize for Sources<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut seq = s.serialize_seq(Some(self.0.len()))?;
        for v in self.0 {
            seq.serialize_element(&Source(v))?;
        }
        seq.end()
    }
}
struct Source<'a>(&'a SourceStatus);
impl Serialize for Source<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let v = self.0;
        let SourceStatus {
            sealed_through: _,
            peer_versions: _,
            down_since: _,
            diagnostic: _,
            next_try: _,
            device: _,
            epoch: _,
            link: _,
            received_values: _,
            payload_bytes: _,
            last_received: _,
        } = v;

        let mut m = s.serialize_map(None)?;
        m.serialize_entry("device", v.device.as_str())?;
        m.serialize_entry("epoch", &v.epoch.map(|v| v.get()))?;
        m.serialize_entry("peer_versions", &v.peer_versions)?;
        m.serialize_entry("link", &v.link.as_ref().map(Link))?;
        m.serialize_entry("down_since_ms", &v.down_since.map(|v| v.get()))?;
        m.serialize_entry("diagnostic", &v.diagnostic)?;
        m.serialize_entry("next_try_ms", &v.next_try.map(|v| v.get()))?;
        m.serialize_entry("sealed_through_ms", &v.sealed_through.map(|v| v.get()))?;
        m.serialize_entry("received_values", &v.received_values)?;
        m.serialize_entry("payload_bytes", &v.payload_bytes)?;
        m.serialize_entry("last_received_ms", &v.last_received.map(|v| v.get()))?;
        m.end()
    }
}
struct Faces<'a>(&'a [FaceStatus]);
impl Serialize for Faces<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut seq = s.serialize_seq(Some(self.0.len()))?;
        for v in self.0 {
            seq.serialize_element(&Face(v))?;
        }
        seq.end()
    }
}
struct Face<'a>(&'a FaceStatus);
impl Serialize for Face<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let v = self.0;
        let FaceStatus {
            peer_versions: _,
            name: _,
            broker: _,
            link: _,
            acknowledged: _,
            backlog_records: _,
            puback: _,
            puback_at: _,
            down_since: _,
            diagnostic: _,
            state: _,
            next_try: _,
            sizes: _,
            // Shown on the output's contract, not in the status wire.
            unchecked: _,
        } = v;

        let mut m = s.serialize_map(None)?;
        m.serialize_entry("name", &v.name)?;
        m.serialize_entry("peer_versions", &v.peer_versions)?;
        m.serialize_entry("broker", &v.broker)?;
        m.serialize_entry("link", &v.link.as_ref().map(Link))?;
        m.serialize_entry("acknowledged", &v.acknowledged.map(|v| v.get()))?;
        m.serialize_entry("backlog_records", &v.backlog_records)?;
        m.serialize_entry("puback_us", &v.puback.map(|v| v.as_micros()))?;
        m.serialize_entry("puback_at_ms", &v.puback_at.map(|v| v.get()))?;
        m.serialize_entry("down_since_ms", &v.down_since.map(|v| v.get()))?;
        m.serialize_entry("diagnostic", &v.diagnostic)?;
        m.serialize_entry("state", &v.state)?;
        m.serialize_entry("next_try_ms", &v.next_try.map(|v| v.get()))?;
        m.serialize_entry("sizes", &v.sizes.as_ref().map(Sizes))?;
        m.end()
    }
}
struct Sizes<'a>(&'a kyubi_adapter_contract::operations::DeliverySizes);
impl Serialize for Sizes<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let v = self.0;
        let mut m = s.serialize_map(None)?;
        m.serialize_entry("batch_records", &v.batch_records)?;
        m.serialize_entry("in_flight", &v.in_flight)?;
        m.serialize_entry("latency_us", &v.latency.as_micros())?;
        m.serialize_entry("records_per_second", &v.records_per_second)?;
        m.end()
    }
}

pub(crate) fn error_value(error: Error) -> serde_json::Value {
    match error {
        // A stated reason: its stable code and its one plain sentence.
        Error::Refused(reason) => {
            serde_json::json!({"error":"refused","code":reason,"message":reason.to_string()})
        }
        other => serde_json::json!({"error":other,"message":other.to_string()}),
    }
}
pub(crate) fn minimum_error_bytes() -> Result<usize, crate::settings::StartError> {
    Error::ALL
        .iter()
        .copied()
        .chain(
            kyubi_engine_api::Reason::ALL
                .iter()
                .map(|r| Error::Refused(*r)),
        )
        .map(|e| {
            serde_json::to_vec(&error_value(e))
                .map(|b| b.len())
                .map_err(|_| crate::settings::StartError::Settings)
        })
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .max()
        .ok_or(crate::settings::StartError::Settings)
}

#[cfg(test)]
mod refusal_tests {
    use super::*;

    /// A stated reason reaches the screen as its stable code and its one plain sentence; the
    /// fixed words keep their shape.
    #[test]
    fn a_stated_reason_is_sent_as_its_code_and_sentence() {
        let reason = kyubi_engine_api::Reason::RequiredLevelEmpty;
        let body = error_value(Error::Refused(reason));
        assert_eq!(body["error"], "refused");
        assert_eq!(body["code"], "required_level_empty");
        assert_eq!(body["message"], reason.to_string());
        assert!(!reason.to_string().is_empty());
        let plain = error_value(Error::Conflict);
        assert_eq!(plain["error"], "conflict");
        assert!(plain.get("code").is_none());
        for reason in kyubi_engine_api::Reason::ALL {
            let sentence = reason.to_string();
            assert!(sentence.ends_with('.'), "{reason:?}: one plain sentence");
        }
    }
}
