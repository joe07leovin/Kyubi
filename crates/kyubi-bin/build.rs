//! Names the install profile this build makes: the profile in profiles.toml whose roles are
//! exactly the enabled role features, or `custom`.

use std::collections::{BTreeMap, BTreeSet};

#[derive(serde::Deserialize)]
struct Profiles {
    profiles: BTreeMap<String, Profile>,
    roles: BTreeMap<String, toml::Value>,
}

#[derive(serde::Deserialize)]
struct Profile {
    roles: BTreeSet<String>,
}

fn main() {
    println!("cargo:rerun-if-changed=profiles.toml");
    let text = std::fs::read_to_string("profiles.toml").unwrap_or_default();
    let Ok(file) = toml::from_str::<Profiles>(&text) else {
        println!("cargo:warning=profiles.toml is not valid; this build is named custom");
        println!("cargo:rustc-env=KYUBI_PROFILE=custom");
        return;
    };
    let enabled: BTreeSet<String> = file
        .roles
        .keys()
        .filter(|role| {
            std::env::var_os(format!(
                "CARGO_FEATURE_{}",
                role.to_uppercase().replace('-', "_")
            ))
            .is_some()
        })
        .cloned()
        .collect();
    let name = file
        .profiles
        .iter()
        .find(|(_, p)| p.roles == enabled)
        .map_or("custom", |(name, _)| name.as_str());
    println!("cargo:rustc-env=KYUBI_PROFILE={name}");
}
