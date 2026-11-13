//! The unchanged shared business suite against every profile part this
//! generic package is given. One child run of this binary per part (every
//! `connectors/*/profile.json`, its main part and each entity with a suite):
//! the child gets the part through `KYUBI_HTTP_JSON_SUITE`. The mutations are
//! data (`suite` in the profile); a shared case a part's field table cannot
//! express is skipped by name with the reason the profile states
//! (`not_expressible`), never silently. Adding a profile needs no code here.
mod common;
use kyubi_ingest_json::conformance::{Case, Fixture, Observation};
use native_http_json::{Profile, Run};
use serde_json::{Value, json};

const SUITE: &str = "KYUBI_HTTP_JSON_SUITE";
const DRIVER: &str = "every_profile_passes_the_shared_suite";
/// The part the parent run's own cases use: the generic demo, which
/// expresses every shared case.
const DEFAULT: &str = "native-rest-business:0";

struct Suite {
    rig: common::Rig,
    run: Run,
    mapping: Vec<u8>,
}
fn part(selected: &str) -> Result<(String, Profile, Run), String> {
    let (name, index) = selected
        .split_once(':')
        .ok_or("Suite part is folder:index")?;
    let profile = Profile::load(&common::connectors().join(name))?;
    let run = profile
        .runs()
        .get(index.parse::<usize>().map_err(|e| e.to_string())?)
        .cloned()
        .ok_or("No such profile part")?;
    Ok((name.to_owned(), profile, run))
}
impl Suite {
    fn new() -> Result<Self, String> {
        let selected = std::env::var(SUITE).unwrap_or_else(|_| DEFAULT.into());
        let (name, profile, run) = part(&selected)?;
        // Only the main part has real settings; the simulator requires their
        // credentials there and nowhere else.
        let secured = run.settings == profile.settings;
        let rig = common::Rig::new(&name, Some(&run.settings), None, secured)?;
        let mapping = rig.mapping(&run.mapping)?;
        Ok(Self { rig, run, mapping })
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

/// Apply one mutation (`remove`, `rename`, `set`) from the profile's data.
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
        let suite = &self.run.suite;
        let mut value = common::read_json(&rig.dir.join(&self.run.record))?;
        if let Some(index) = suite["index"].as_u64() {
            value = value
                .get_mut(index as usize)
                .map(Value::take)
                .ok_or("Suite index")?;
        }
        if let Some(case) = case {
            let mutation = &suite["cases"][key(case)];
            // A disagreement changes only the other system's copy.
            if !matches!(case, Case::Disagreement) || other {
                mutate(&mut value, mutation)?;
            }
        }
        let raw = serde_json::to_vec(&value).map_err(|e| e.to_string())?;
        std::fs::write(&rig.file, &raw).map_err(|e| e.to_string())?;
        // With credentials where the main part has real settings: the
        // simulator then requires them.
        let file = match &rig.profile.real_settings {
            Some(real) if self.run.settings == rig.profile.settings => real,
            _ => &self.run.settings,
        };
        let mut settings = rig.settings(file, &self.mapping)?;
        settings["endpoint"] = json!(rig.endpoint);
        if other {
            settings["instance"] = json!(suite["other_instance"].as_str().ok_or("other_instance")?);
        }
        let (_, page) = rig.page(&settings, None)?;
        Ok(Observation { raw, page })
    }
}
kyubi_ingest_json::business_contract_tests!(Suite::new());

/// Runs this same test binary once per profile part, all at once, so every
/// part meets the unchanged shared suite. Fails if a part with a record has
/// no suite data, a skip has no reason, or a skip names no shared case.
#[test]
fn every_profile_passes_the_shared_suite() -> Result<(), String> {
    if std::env::var_os(SUITE).is_some() {
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    // One reviewed install serves every child run; it lives until they end.
    let installed_root = tempfile::tempdir().map_err(|e| e.to_string())?;
    let artifact = common::install(installed_root.path())?;
    let mut runs = Vec::new();
    let mut failures = Vec::new();
    for name in common::profiles()? {
        let profile = Profile::load(&common::connectors().join(&name))?;
        for (index, run) in profile.runs().into_iter().enumerate() {
            let label = format!("{name}/{}", run.settings);
            if !run.suite.is_object() {
                failures.push(format!("{label} has a record but no shared-suite data"));
                continue;
            }
            let skips: Vec<String> = run.suite["not_expressible"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(case, reason)| match reason.as_str() {
                    Some(text) if !text.trim().is_empty() => Ok(case.clone()),
                    _ => Err(format!("{label}: skipped {case} without a reason")),
                })
                .collect::<Result<_, _>>()?;
            let mut command = std::process::Command::new(&exe);
            command
                .env(SUITE, format!("{name}:{index}"))
                .env(common::INSTALLED, &artifact)
                .args(["--exact", "--skip", DRIVER])
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped());
            for case in &skips {
                command.args(["--skip", case]);
            }
            let child = command.spawn().map_err(|e| e.to_string())?;
            runs.push((label, skips, child));
        }
    }
    let mut total = 0;
    for (label, skips, child) in runs {
        let output = child.wait_with_output().map_err(|e| e.to_string())?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        let summary = stdout
            .lines()
            .find(|line| line.starts_with("test result: ok."));
        let count = |what: &str| -> Option<usize> {
            let before = summary?.split(what).next()?;
            before
                .rsplit([' ', '.'])
                .find(|s| !s.is_empty())?
                .parse()
                .ok()
        };
        let (passed, filtered) = (count(" passed"), count(" filtered out"));
        if !output.status.success() {
            failures.push(format!(
                "{label} failed the shared suite:\n{stdout}{}",
                String::from_utf8_lossy(&output.stderr)
            ));
        } else if filtered != Some(skips.len() + 1) || passed.is_none_or(|n| n == 0) {
            failures.push(format!("{label}: a skip names no shared case: {summary:?}"));
        } else {
            let passed = passed.unwrap_or(0);
            total += passed;
            println!("{label}: {passed} shared cases passed; not expressible: {skips:?}");
        }
    }
    println!("All profile parts: {total} shared cases passed");
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n"))
    }
}
