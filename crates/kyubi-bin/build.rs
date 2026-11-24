//! Names the install profile this build makes: the profile in profiles.toml whose roles are
//! exactly the enabled role features, or `custom`. On Windows (MSVC), a release build given
//! `KYUBI_ICON` (the .ico tools/brand_images.py makes) carries Kyubi's mark as kyubi.exe's icon,
//! compiled with the Windows SDK's `rc` (`KYUBI_RC`, else `rc` on PATH); a failure then stops the
//! build rather than shipping without it. Without `KYUBI_ICON` nothing is embedded.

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
    icon();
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

/// kyubi.exe's icon on Windows: a one-line resource script compiled by `rc` and linked in.
fn icon() {
    println!("cargo:rerun-if-env-changed=KYUBI_ICON");
    println!("cargo:rerun-if-env-changed=KYUBI_RC");
    let Some(ico) = std::env::var_os("KYUBI_ICON") else {
        return;
    };
    let windows = std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows");
    let msvc = std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|env| env == "msvc");
    if !windows {
        return;
    }
    assert!(
        msvc,
        "KYUBI_ICON is set, but only the MSVC toolchain embeds the icon"
    );
    let ico = std::path::PathBuf::from(ico);
    println!("cargo:rerun-if-changed={}", ico.display());
    assert!(ico.is_file(), "KYUBI_ICON names no file: {}", ico.display());
    let out = std::path::PathBuf::from(
        std::env::var_os("OUT_DIR").unwrap_or_else(|| panic!("cargo sets OUT_DIR")),
    );
    let script = out.join("kyubi.rc");
    let res = out.join("kyubi.res");
    let path = ico.display().to_string().replace('\\', "\\\\");
    std::fs::write(&script, format!("1 ICON \"{path}\"\n"))
        .unwrap_or_else(|e| panic!("the resource script is not written: {e}"));
    let rc = std::env::var_os("KYUBI_RC").unwrap_or_else(|| "rc".into());
    let status = std::process::Command::new(&rc)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res)
        .arg(&script)
        .status();
    assert!(
        status.is_ok_and(|s| s.success()),
        "rc could not compile kyubi.exe's icon ({}); set KYUBI_RC to the Windows SDK's rc.exe",
        std::path::Path::new(&rc).display()
    );
    println!("cargo:rustc-link-arg-bin=kyubi={}", res.display());
}
