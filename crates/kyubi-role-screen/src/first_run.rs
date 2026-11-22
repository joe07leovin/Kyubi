//! `kyubi first-run start`: what the installers run once the program is in place, on a box
//! whose role carries the screen. It opens the web front door on this computer's own address
//! with the first-run wizard (front-door.toml beside the configuration, written only when there
//! is none) and prints a new one-time code, which the person types into the wizard.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Context as _;
use kyubi_security::first_run::FirstRun;
use kyubi_security::keys::StoreKeys;

/// The role the first admin gets in the shipped front door settings.
const ADMIN_ROLE: &str = "operator";

// The commands it adds (a plain comment: clap would make a doc comment the parent's help).
#[derive(Debug, clap::Subcommand)]
pub(crate) enum Command {
    /// The first run of this box: the browser set-up's one-time code.
    #[command(name = "first-run", subcommand)]
    FirstRun(FirstRunCommand),
}

#[derive(Debug, clap::Subcommand)]
pub(crate) enum FirstRunCommand {
    /// Open the front door for the browser set-up (when it has no settings yet) and print a
    /// new one-time code; an earlier code stops working.
    Start,
}

/// The first run of the box this configuration belongs to.
pub(crate) fn first_run(config: &Path) -> FirstRun {
    let state = kyubi_collector::state::dir(config);
    // The wizard turns encryption at rest on: the key ring at the recovery step, new records
    // encrypted when it finishes (the keys are the same store `kyubi keys` uses).
    FirstRun::new(&state, Arc::new(StoreKeys::new(state.join("secrets"))))
        .with_at_rest(Arc::new(kyubi_collector::at_rest::Wizard::new(config)))
        .with_policy(policy(config))
}

/// The site's first-run policy (`first-run.toml` beside the configuration); the shipped
/// defaults when there is none. A file that cannot be read is said and the defaults hold:
/// they are the safe values.
fn policy(config: &Path) -> kyubi_security::first_run::Policy {
    let path = config
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .join("first-run.toml");
    match std::fs::read_to_string(&path) {
        Ok(text) => toml::from_str(&text).unwrap_or_else(|e| {
            tracing::warn!(
                "{} is not valid, the shipped first-run policy holds: {e}",
                path.display()
            );
            kyubi_security::first_run::Policy::default()
        }),
        Err(_) => kyubi_security::first_run::Policy::default(),
    }
}

fn door_file(config: &Path) -> PathBuf {
    config
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .join("front-door.toml")
}

/// The shipped front door settings, turned on for the wizard: this computer's own address,
/// login required, no configured tokens (sign-in is the admin's password).
fn wizard_settings() -> anyhow::Result<String> {
    let mut settings = kyubi_front_door::settings::Settings::bundled()
        .map_err(|e| anyhow::anyhow!("the shipped front door settings: {e}"))?;
    settings.enabled = true;
    settings.login_required = true;
    settings.identities = Vec::new();
    settings.admin_role = Some(
        kyubi_engine_api::Name::new(ADMIN_ROLE).map_err(|_| anyhow::anyhow!("a literal role"))?,
    );
    settings
        .validate()
        .map_err(|e| anyhow::anyhow!("the wizard's front door settings: {e}"))?;
    Ok(format!(
        "# The web front door, written by `kyubi first-run start`: this computer only, sign-in\n\
         # with the admin's password. Edit to add people or tokens; it is never replaced.\n{}",
        toml::to_string(&settings)?
    ))
}

pub(crate) fn run(context: &kyubi_base::role::Context, command: Command) -> anyhow::Result<()> {
    let Command::FirstRun(FirstRunCommand::Start) = command;
    let door = door_file(&context.config);
    if !door.exists() {
        kyubi_collector::files::write_atomically(&door, wizard_settings()?.as_bytes())?;
        println!("Front door settings written: {}", door.display());
    }
    let settings = crate::front_door::door_settings(&context.config)?;
    let address = match &settings {
        Some(s) if s.admin_role.is_some() => format!("http://{}/first-run", s.bind),
        _ => anyhow::bail!(
            "{} does not open the browser set-up: it needs enabled = true and admin_role",
            door.display()
        ),
    };
    let code = first_run(&context.config)
        .new_code(kyubi_collector::log_view::now().get())
        .map_err(|e| anyhow::anyhow!("{e}"))
        .context("cannot make a one-time code")?;
    println!("Finish set-up in a browser on this computer:\n  {address}\nOne-time code: {code}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wizard_settings_are_valid_and_local_only() {
        let text = wizard_settings().unwrap();
        let settings: kyubi_front_door::settings::Settings = toml::from_str(&text).unwrap();
        assert!(settings.enabled && settings.login_required);
        assert!(settings.bind.ip().is_loopback());
        assert!(settings.identities.is_empty());
        assert_eq!(settings.admin_role.unwrap().as_str(), ADMIN_ROLE);
    }
}
