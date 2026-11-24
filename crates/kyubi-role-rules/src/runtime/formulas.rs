//! The formula engine on the rules host's bus (generic: every pack in the site's `formulas/`
//! folder). Which instances it computes, and what each one's state values mean, is the site's
//! `formula-bindings.toml`, written from the site's model; which outputs receive the results is
//! `formula-outputs.toml`. Without bindings nothing is registered. No pack, formula or output
//! is named here.
use kyubi_core::{ChannelId, LogId, SourceChannel};
use kyubi_formula::{BusSettings, Catalogue, FormulaEngine, Formulas, Instance, Settings, Source};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

/// The engine's limits when the site has no `formula.toml` of its own.
const SHIPPED_SETTINGS: &str = include_str!("../../../../config/formula.toml");
/// The bindings the site's model writes.
pub(crate) const BINDINGS: &str = "formula-bindings.toml";
/// The outputs that receive formula results.
pub(crate) const OUTPUTS: &str = "formula-outputs.toml";

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Bindings {
    #[serde(default, rename = "instance")]
    instances: Vec<InstanceFile>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct InstanceFile {
    name: String,
    #[serde(default)]
    members: Vec<String>,
    #[serde(default)]
    inputs: BTreeMap<String, InputFile>,
}

/// One input: a configured channel (with the model's meanings of its values for a state
/// input), or a fixed value.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct InputFile {
    #[serde(default)]
    device: Option<String>,
    #[serde(default)]
    address: Option<String>,
    #[serde(default)]
    meanings: BTreeMap<String, String>,
    #[serde(default)]
    fixed: Option<f64>,
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Outputs {
    #[serde(default)]
    outputs: Vec<String>,
}

/// The folder of the site's formula packs and its results' log, beside the configuration.
pub(crate) fn packs(config: &Path) -> PathBuf {
    config.with_file_name("formulas")
}

/// The output connections listed to receive formula results (none without the file).
///
/// # Errors
/// The file exists and cannot be read or is not the expected shape.
pub(crate) fn outputs(config: &Path) -> anyhow::Result<BTreeSet<String>> {
    let path = config.with_file_name(OUTPUTS);
    if !path.exists() {
        return Ok(BTreeSet::new());
    }
    let file: Outputs = toml::from_str(&std::fs::read_to_string(&path)?)
        .map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?;
    Ok(file.outputs.into_iter().collect())
}

fn settings(config: &Path) -> anyhow::Result<Settings> {
    let own = config.with_file_name("formula.toml");
    let text = if own.exists() {
        std::fs::read_to_string(&own)?
    } else {
        SHIPPED_SETTINGS.to_owned()
    };
    let settings: Settings =
        toml::from_str(&text).map_err(|e| anyhow::anyhow!("formula.toml: {e}"))?;
    settings
        .check()
        .map_err(|e| anyhow::anyhow!("formula.toml: {e}"))?;
    Ok(settings)
}

fn channel(
    configured: &[SourceChannel],
    instance: &str,
    input: &str,
    file: &InputFile,
) -> anyhow::Result<ChannelId> {
    let (Some(device), Some(address)) = (&file.device, &file.address) else {
        anyhow::bail!("{instance}: {input} names a device and an address, or a fixed value");
    };
    configured
        .iter()
        .find(|c| c.device.as_str() == device && c.address.as_str() == address)
        .map(SourceChannel::id)
        .ok_or_else(|| {
            anyhow::anyhow!("{instance}: {input} reads {device} {address}, which no source has")
        })
}

/// The formula engine for this site, or `None` when the site binds no instance.
///
/// # Errors
/// The settings, a pack or a binding is refused (with the reason); nothing runs then.
pub(crate) fn engine(
    config: &Path,
    configured: &[SourceChannel],
    raw: LogId,
) -> anyhow::Result<Option<FormulaEngine>> {
    let path = config.with_file_name(BINDINGS);
    if !path.exists() {
        return Ok(None);
    }
    let bindings: Bindings = toml::from_str(&std::fs::read_to_string(&path)?)
        .map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?;
    if bindings.instances.is_empty() {
        return Ok(None);
    }
    let settings = settings(config)?;
    let bus: BusSettings = settings
        .bus
        .clone()
        .ok_or_else(|| anyhow::anyhow!("formula.toml has no [bus] budget"))?;
    let catalogue = Catalogue::load_dir(&packs(config), &crate::book::shipped_pack()?, &settings)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    let mut formulas = Formulas::new(std::sync::Arc::new(catalogue), settings, raw.clone());
    for file in bindings.instances {
        let mut inputs = BTreeMap::new();
        for (name, input) in &file.inputs {
            let source = match input.fixed {
                Some(value) => Source::Fixed(value),
                None if input.meanings.is_empty() => {
                    Source::Channel(channel(configured, &file.name, name, input)?)
                }
                None => Source::Meanings {
                    channel: channel(configured, &file.name, name, input)?,
                    meanings: input.meanings.clone(),
                },
            };
            inputs.insert(name.clone(), source);
        }
        formulas
            .bind(Instance {
                name: file.name,
                inputs,
                members: file.members,
            })
            .map_err(|e| anyhow::anyhow!("{e}"))?;
    }
    Ok(Some(
        FormulaEngine::new(formulas, raw, &bus)
            .map_err(|e| anyhow::anyhow!("formula.toml: {e}"))?,
    ))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use kyubi_core::{ChannelAddress, DeviceId, EdgeId, LogKind, PayloadEncoding};
    use kyubi_engine::Engine as _;

    fn configured() -> Vec<SourceChannel> {
        vec![SourceChannel {
            device: DeviceId::new("plc-1").unwrap(),
            adapter: "simulator".into(),
            address: ChannelAddress::new("P101.status").unwrap(),
            encoding: PayloadEncoding::I64Be,
        }]
    }

    fn raw() -> LogId {
        LogId {
            edge: EdgeId::new("edge-a").unwrap(),
            kind: LogKind::Raw,
        }
    }

    fn site(dir: &Path, bindings: Option<&str>) -> PathBuf {
        let config = dir.join("channels.toml");
        std::fs::create_dir_all(dir.join("formulas")).unwrap();
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/formulas");
        for entry in std::fs::read_dir(repo).unwrap() {
            let path = entry.unwrap().path();
            std::fs::copy(&path, dir.join("formulas").join(path.file_name().unwrap())).unwrap();
        }
        if let Some(text) = bindings {
            std::fs::write(dir.join(BINDINGS), text).unwrap();
        }
        config
    }

    const BOUND: &str = "[[instance]]\nname = \"P-101\"\n[instance.inputs.status]\ndevice = \"plc-1\"\naddress = \"P101.status\"\nmeanings = { \"0\" = \"stopped\", \"1\" = \"running\", \"2\" = \"fault\" }\n[instance.inputs.confirm_tolerance]\nfixed = 60.0\n";

    #[test]
    fn a_site_without_bindings_runs_no_formula_engine() {
        let dir = tempfile::tempdir().unwrap();
        let config = site(dir.path(), None);
        assert!(engine(&config, &configured(), raw()).unwrap().is_none());
        assert!(outputs(&config).unwrap().is_empty());
    }

    #[test]
    fn bindings_with_the_models_meanings_start_the_engine_and_bad_ones_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let config = site(dir.path(), Some(BOUND));
        let running = engine(&config, &configured(), raw()).unwrap().unwrap();
        assert_eq!(running.name(), "formulas");
        std::fs::write(dir.path().join(OUTPUTS), "outputs = [\"historian\"]\n").unwrap();
        assert_eq!(
            outputs(&config).unwrap(),
            BTreeSet::from(["historian".to_owned()])
        );
        for (bad, why) in [
            (BOUND.replace("plc-1", "plc-9"), "which no source has"),
            (
                BOUND.replace("\"fault\"", "\"tripped\""),
                "not one of its meanings",
            ),
            (BOUND.replace("meanings = {", "colour = {"), "unknown field"),
        ] {
            std::fs::write(dir.path().join(BINDINGS), bad).unwrap();
            let Err(error) = engine(&config, &configured(), raw()) else {
                panic!("accepted");
            };
            let error = error.to_string();
            assert!(error.contains(why), "{error}");
        }
    }
}
