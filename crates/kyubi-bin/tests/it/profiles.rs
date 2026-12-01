//! Each install profile carries its roles and answers clearly for the others. Run under every
//! profile: `python tools/profile.py test <profile> -- --test profiles`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;
use std::process::{Command, Output};

const PROFILE: &str = env!("KYUBI_PROFILE");

fn profiles() -> toml::Table {
    toml::from_str(include_str!("../../profiles.toml")).unwrap()
}

fn list(value: &toml::Value, key: &str) -> Vec<String> {
    value
        .get(key)
        .and_then(toml::Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|v| v.as_str().unwrap().to_owned())
                .collect()
        })
        .unwrap_or_default()
}

fn installed() -> BTreeSet<String> {
    list(&profiles()["profiles"][PROFILE], "roles")
        .into_iter()
        .collect()
}

fn kyubi(args: &[&str], dir: &std::path::Path) -> Output {
    // An empty user configuration folder, so a workspace the machine has selected is never read.
    let config = tempfile::tempdir().unwrap();
    Command::new(env!("CARGO_BIN_EXE_kyubi"))
        .args(args)
        .current_dir(dir)
        .env("XDG_CONFIG_HOME", config.path())
        .env("NO_COLOR", "1")
        .output()
        .unwrap()
}

fn text(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned() + &String::from_utf8_lossy(&output.stdout)
}

#[test]
fn this_build_is_a_named_profile_and_every_role_is_a_feature() {
    let file = profiles();
    assert!(file["profiles"].get(PROFILE).is_some(), "{PROFILE}");
    let manifest: toml::Table = toml::from_str(include_str!("../../Cargo.toml")).unwrap();
    let features = manifest["features"].as_table().unwrap();
    for role in file["roles"].as_table().unwrap().keys() {
        assert!(features.contains_key(role), "role {role} has no feature");
    }
    for (name, profile) in file["profiles"].as_table().unwrap() {
        for role in list(profile, "roles") {
            assert!(
                file["roles"].get(&role).is_some(),
                "{name} names unknown role {role}"
            );
        }
    }
}

#[test]
fn a_command_of_a_missing_role_answers_which_role_and_profile_and_exits_2() {
    let dir = tempfile::tempdir().unwrap();
    let installed = installed();
    for (role, entry) in profiles()["roles"].as_table().unwrap() {
        for command in list(entry, "commands") {
            let words: Vec<&str> = command.split_whitespace().collect();
            if installed.contains(role) {
                let mut help = words.clone();
                help.push("--help");
                let output = kyubi(&help, dir.path());
                assert_eq!(
                    output.status.code(),
                    Some(0),
                    "{command}: {}",
                    text(&output)
                );
                continue;
            }
            // Arguments a hostile caller might add are never read: the answer is the same.
            let mut hostile = words.clone();
            hostile.extend(["--settings", "'; DROP TABLE x; --", "../../etc/passwd"]);
            for args in [words.clone(), hostile] {
                let output = kyubi(&args, dir.path());
                let answer = text(&output);
                assert_eq!(output.status.code(), Some(2), "{command}: {answer}");
                assert!(
                    answer.contains(&format!("`{command}` is not installed in this profile"))
                        && answer.contains(&format!("install the {role} role")),
                    "{command}: {answer}"
                );
            }
        }
    }
}

#[test]
fn base_commands_that_need_a_missing_role_say_which() {
    let dir = tempfile::tempdir().unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let installed = installed();
    for (role, entry) in profiles()["roles"].as_table().unwrap() {
        if installed.contains(role) {
            continue;
        }
        for provided in list(entry, "provides") {
            let out = dir.path().join(format!("tags.{provided}"));
            let out = out.to_str().unwrap();
            let state = dir.path().join("state");
            let state = state.to_str().unwrap();
            let (args, answer): (Vec<&str>, String) = if provided == "terminal" {
                (
                    vec!["mapping", "review", "draft.csv"],
                    "the terminal screen needs".to_owned(),
                )
            } else {
                (
                    vec![
                        "mapping",
                        "export",
                        "--demo-plant",
                        "--format",
                        &provided,
                        "--out",
                        out,
                        "--state",
                        state,
                    ],
                    format!("a .{provided} file needs"),
                )
            };
            // The shipped configuration, read only; the output and state go to the temporary folder.
            let output = kyubi(&args, &root);
            let said = text(&output);
            assert!(!output.status.success(), "{provided}: {said}");
            assert!(
                said.contains(&answer) && said.contains(&format!("the {role} role")),
                "{provided}: {said}"
            );
        }
    }
}
