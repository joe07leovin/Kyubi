//! Typed-slot defaults are emitted from the shared schema asset, never copied.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::path::Path::new("../../context/schema/mapping-format.toml");
    println!("cargo:rerun-if-changed={}", path.display());
    let pack: toml::Value = toml::from_str(&std::fs::read_to_string(path)?)?;
    let slots = pack["slots"].as_table().ok_or("missing mapping slots")?;
    let mut code = String::new();
    let mut matching =
        String::from("pub(crate) fn default_slot(role:&str)->Option<&'static str>{match role{");
    for (role, name) in slots {
        let name = name.as_str().ok_or("invalid mapping slot")?;
        code.push_str(&format!("/// Shipped spelling from schema data; runtime packs may alias it.\npub const {role}:&str={name:?};\n"));
        matching.push_str(&format!("{role:?}=>Some({name:?}),"));
    }
    matching.push_str("_=>None}}\n");
    code.push_str(&matching);
    std::fs::write(
        std::path::PathBuf::from(std::env::var("OUT_DIR")?).join("mapping_slots.rs"),
        code,
    )?;
    let policy_path = "../../config/evidence-policy.toml";
    println!("cargo:rerun-if-changed={policy_path}");
    let policy: toml::Value = toml::from_str(&std::fs::read_to_string(policy_path)?)?;
    let mut defaults = String::new();
    for (field, constant) in [
        ("site_cap", "DEFAULT_SITE_CAP"),
        ("shrinkage_gamma", "DEFAULT_SHRINKAGE_GAMMA"),
        ("tversky_min_score", "DEFAULT_TVERSKY_MIN_SCORE"),
        ("minimum_gamma", "MIN_GAMMA"),
        ("missing_weight", "MISSING_WEIGHT"),
        ("unexpected_weight", "UNEXPECTED_WEIGHT"),
        ("expected_share", "EXPECTED_SHARE"),
        ("common_share", "COMMON_SHARE"),
        ("rare_share", "RARE_SHARE"),
    ] {
        let value = policy[field].as_float().ok_or("Invalid evidence default")?;
        defaults.push_str(&format!(
            "/// Shipped evidence policy value.\npub const {constant}:f64={value:?};\n"
        ));
    }
    std::fs::write(
        std::path::PathBuf::from(std::env::var("OUT_DIR")?).join("evidence_policy.rs"),
        defaults,
    )?;
    Ok(())
}
