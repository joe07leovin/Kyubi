//! The `kyubi keys` command handler (refactor R1: commands apart from the engine library).
use kyubi_collector::at_rest::*;
use kyubi_security::keyring::KeyRing;

/// `kyubi keys`.
///
/// # Errors
/// The keys cannot be read, opened or written, or a copy fails; each with its reason.
pub fn command(
    config: &std::path::Path,
    command: &crate::cli::KeysCommand,
    owners: &kyubi_core::KindOwners,
    out: &mut dyn std::io::Write,
) -> anyhow::Result<()> {
    use crate::cli::KeysCommand;
    let limit = kyubi_collector::settings::bootstrap()
        .runtime
        .runtime_input_max_bytes;
    let keys = keys(config);
    let path = ring_file(config);
    let now = kyubi_collector::log_view::now().get();
    match command {
        KeysCommand::Status => {
            let encrypt = settings(config)?.is_some_and(|s| s.encrypt);
            writeln!(
                out,
                "New records encrypted: {}",
                if encrypt { "yes" } else { "no" }
            )?;
            if !path.exists() {
                writeln!(out, "No key ring yet.")?;
                return Ok(());
            }
            let ring = KeyRing::existing(&path, &keys, limit).map_err(|e| {
                anyhow::anyhow!(
                    "{e}: restore the keys with `kyubi keys restore` and the recovery key"
                )
            })?;
            writeln!(
                out,
                "Current data key: {} ({:?}), in use since {} ms",
                ring.current(),
                ring.algorithm(),
                ring.current_since_ms()
            )?;
        }
        KeysCommand::Rotate => {
            let id = KeyRing::rotate(&path, &keys, limit, now)?;
            writeln!(
                out,
                "New records now use data key {id}; older keys stay for older records."
            )?;
        }
        KeysCommand::Restore { recovery_key } => {
            KeyRing::restore(&path, &keys, recovery_key, limit).map_err(|e| match e {
                kyubi_security::keys::KeyError::WrongKey => anyhow::anyhow!(
                    "this recovery key does not open the site's keys (or this computer holds another site's keys)"
                ),
                other => anyhow::anyhow!("{other}"),
            })?;
            KeyRing::existing(&path, &keys, limit)?;
            writeln!(out, "The site's keys open on this computer.")?;
        }
        KeysCommand::OpenFile { from, to, purpose } => {
            anyhow::ensure!(!to.exists(), "{} already exists", to.display());
            let ring = KeyRing::existing(&path, &keys, limit).map_err(|e| {
                anyhow::anyhow!(
                    "{e}: restore the keys with `kyubi keys restore` and the recovery key"
                )
            })?;
            let opened = open_any(&ring, purpose, from, to, limit);
            if let Err(e) = opened {
                let _ = std::fs::remove_file(to);
                return Err(e.into());
            }
            writeln!(out, "A readable copy is in {}.", to.display())?;
        }
        KeysCommand::EncryptCopy { from, to } => {
            let copied = encrypt_copy(config, from, to, owners, now)?;
            writeln!(
                out,
                "Copied {copied} records, encrypted and sealed in {}.",
                to.display()
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "keys_tests.rs"]
mod tests;
