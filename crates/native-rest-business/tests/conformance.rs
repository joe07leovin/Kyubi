//! The unchanged shared business suite against this package's simulator.
mod common;
use kyubi_ingest_json::conformance::{Case, Fixture, Observation};
use native_rest_business::SimPaging;
use serde_json::{Value, json};

struct Records(common::Rig);
impl Records {
    fn new() -> Result<Self, String> {
        common::Rig::new(SimPaging::Page, None, None, None).map(Self)
    }
}
impl Fixture for Records {
    fn mapping(&self) -> &[u8] {
        native_rest_business::MAPPING
    }
    fn limits(&self) -> Result<kyubi_ingest_json::business_reader::Limits, String> {
        native_rest_business::policy()
    }
    fn observe(&mut self, case: Option<Case>, other: bool) -> Result<Observation, String> {
        let rig = &self.0;
        let mut value: Value = serde_json::from_slice(include_bytes!(
            "../../../connectors/native-rest-business/record.json"
        ))
        .map_err(|e| e.to_string())?;
        match case {
            Some(Case::Unmapped) => value["new_note"] = json!("retained"),
            Some(Case::Renamed | Case::Layout) => {
                let old = value.as_object_mut().ok_or("Object")?.remove("name");
                value["display_name"] = json!(old);
            }
            Some(Case::Removed | Case::Required) => {
                value.as_object_mut().ok_or("Object")?.remove("name");
            }
            Some(Case::Type) => value["name"] = json!(7),
            Some(Case::DateFormat) => value["modified"] = json!("13/11/2026"),
            Some(Case::NumberFormat) => value["pressure"] = json!("12,5"),
            Some(Case::UnitFormat) => value["unit"] = json!("kilopascal"),
            Some(Case::Empty) => value["name"] = json!(""),
            Some(Case::ReformattedId) => value["id"] = json!("EQ/001"),
            Some(Case::Disagreement) if other => value["name"] = json!("Other source label"),
            _ => {}
        }
        let raw = serde_json::to_vec(&value).map_err(|e| e.to_string())?;
        std::fs::write(&rig.file, &raw).map_err(|e| e.to_string())?;
        let mut settings: Value =
            serde_json::from_str(native_rest_business::SETTINGS).map_err(|e| e.to_string())?;
        if other {
            settings["instance"] = json!("rest-b");
        }
        let binding = native_rest_business::binding(&settings)?;
        let limits = self.limits()?;
        let page = rig.runtime.block_on(async {
            let plan = rig
                .host
                .plan_read(
                    "plan",
                    &json!({"settings":settings,"cursor":null}),
                    limits.plan,
                )
                .await
                .map_err(|e| e.to_string())?;
            let response = rig.transport.get(&plan).await.map_err(|e| e.to_string())?;
            response.ensure_success().map_err(|e| e.to_string())?;
            let body = std::str::from_utf8(&response.body).map_err(|e| e.to_string())?;
            rig.host
                .decode_page(
                    "decode",
                    &json!({"settings":settings,"body":body}),
                    &binding,
                    limits.page,
                )
                .await
                .map_err(|e| e.to_string())
        })?;
        Ok(Observation { raw, page })
    }
}
kyubi_ingest_json::business_contract_tests!(Records::new());
