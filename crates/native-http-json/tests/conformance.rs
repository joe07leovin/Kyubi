//! The unchanged shared business suite against every profile folder of this
//! package. Each profile's mutations are data (`suite` in its profile.json);
//! the assertions are the shared suite's own.
mod common;
use kyubi_ingest_json::conformance::{Case, Fixture, Observation};
use serde_json::{Value, json};

struct Suite {
    rig: common::Rig,
    mapping: Vec<u8>,
}
impl Suite {
    fn new(name: &str) -> Result<Self, String> {
        let rig = common::Rig::new(name, None, None, true)?;
        let mapping = rig.mapping(&rig.profile.mapping)?;
        Ok(Self { rig, mapping })
    }
}

fn key(case: Case) -> &'static str {
    match case {
        Case::Unmapped => "unmapped",
        Case::Renamed => "renamed",
        Case::Removed => "removed",
        Case::Type => "type",
        Case::DateFormat => "date_format",
        Case::NumberFormat => "number_format",
        Case::UnitFormat => "unit_format",
        Case::Required => "required",
        Case::Empty => "empty",
        Case::ReformattedId => "reformatted_id",
        Case::DuplicateId => "duplicate_id",
        Case::Disagreement => "disagreement",
        Case::Layout => "layout",
        Case::Restart => "restart",
    }
}

/// Apply one mutation (`set`, `remove`, `rename`) from the profile's data.
fn mutate(value: &mut Value, mutation: &Value) -> Result<(), String> {
    let record = value.as_object_mut().ok_or("Record is not an object")?;
    for name in mutation["remove"].as_array().into_iter().flatten() {
        record.remove(name.as_str().ok_or("remove")?);
    }
    for (old, new) in mutation["rename"].as_object().into_iter().flatten() {
        let moved = record.remove(old).ok_or("rename of an absent field")?;
        record.insert(new.as_str().ok_or("rename")?.into(), moved);
    }
    for (name, field) in mutation["set"].as_object().into_iter().flatten() {
        record.insert(name.clone(), field.clone());
    }
    Ok(())
}

impl Fixture for Suite {
    fn mapping(&self) -> &[u8] {
        &self.mapping
    }
    fn limits(&self) -> Result<kyubi_ingest_json::business_reader::Limits, String> {
        native_http_json::policy()
    }
    fn observe(&mut self, case: Option<Case>, other: bool) -> Result<Observation, String> {
        let rig = &self.rig;
        let suite = &rig.profile.suite;
        let mut value = common::read_json(&rig.dir.join(&rig.profile.record))?;
        if let Some(case) = case {
            let mutation = &suite["cases"][key(case)];
            // A disagreement changes only the other system's copy.
            if !matches!(case, Case::Disagreement) || other {
                mutate(&mut value, mutation)?;
            }
        }
        let raw = serde_json::to_vec(&value).map_err(|e| e.to_string())?;
        std::fs::write(&rig.file, &raw).map_err(|e| e.to_string())?;
        // With credentials where the profile has real settings: the
        // simulator then requires them.
        let file = rig
            .profile
            .real_settings
            .as_ref()
            .unwrap_or(&rig.profile.settings);
        let mut settings = rig.settings(file, &self.mapping)?;
        if other {
            settings["instance"] = json!(suite["other_instance"].as_str().ok_or("other_instance")?);
        }
        let (_, page) = rig.page(&settings, None)?;
        Ok(Observation { raw, page })
    }
}

macro_rules! profiles {
    ($($module:ident => $name:literal),* $(,)?) => {
        $(mod $module {
            use super::*;
            kyubi_ingest_json::business_contract_tests!(Suite::new($name));
        })*
        const PROFILES: &[&str] = &[$($name),*];
    };
}
profiles!(
    emaint => "native-emaint",
    maximo => "native-maximo",
    openmaint => "native-openmaint",
    rest_business => "native-rest-business",
    tulip => "native-tulip",
);

#[test]
fn every_profile_folder_runs_the_suite() -> Result<(), String> {
    let found = common::profiles()?;
    if found != PROFILES {
        return Err(format!(
            "Profile folders {found:?} differ from the suite's {PROFILES:?}"
        ));
    }
    Ok(())
}
