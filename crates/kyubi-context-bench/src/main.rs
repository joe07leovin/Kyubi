//! Standalone offline benchmark command; not a runtime subcommand.
use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use kyubi_context_bench::{baseline, gaps_text, generate, generate_role, score, table};
use std::{fs, path::PathBuf};

#[derive(Parser)]
#[command(about = "Offline context measurement; never changes runtime mappings")]
struct Cli {
    /// Input data folder; installed/offline runs must select their own data explicitly.
    #[arg(long, global = true)]
    root: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}
#[derive(Subcommand)]
enum Command {
    Generate {
        #[arg(long)]
        seed: u64,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        size: Option<usize>,
        /// Declared input role; omitted uses the configured default.
        #[arg(long)]
        role: Option<String>,
    },
    Score {
        /// Immediate set directories; omitted means all discovered public sets.
        #[arg(long, num_args = 1..)]
        set: Vec<PathBuf>,
        #[arg(long, conflicts_with = "empty")]
        packs: Option<PathBuf>,
        #[arg(long)]
        empty: bool,
        #[arg(long)]
        json: bool,
    },
    /// Compare bare addresses and extracted source-file metadata, counts only.
    FilesBaseline {
        #[arg(long)]
        generated: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    /// Reproduce every declared profile and role in a fresh output directory.
    Baseline {
        #[arg(long)]
        generated: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        gaps: PathBuf,
    },
}
fn selected_root(root: Option<PathBuf>) -> Result<PathBuf> {
    root.context(
        "select the measurement inputs with --root <folder>; no build-checkout fallback is used",
    )
}
fn main() -> Result<()> {
    let cli = Cli::parse();
    let root = selected_root(cli.root)?;
    match cli.command {
        Command::Generate {
            seed,
            out,
            size,
            role,
        } => {
            let paths = if let Some(role) = role {
                generate_role(&root, &role, seed, &out, size)?
            } else {
                generate(&root, seed, &out, size)?
            };
            for path in paths {
                println!("{}", path.display());
            }
        }
        Command::Score {
            set,
            packs,
            empty,
            json,
        } => {
            let report = score(&root, &set, packs.as_deref(), empty)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                print!("{}", table(&report));
            }
        }
        Command::FilesBaseline { generated, out } => {
            let counts = kyubi_context_bench::files_baseline(&root, &generated)?;
            fs::write(out, format!("{}\n", serde_json::to_string_pretty(&counts)?))?;
        }
        Command::Baseline {
            generated,
            out,
            gaps,
        } => {
            let reports = baseline(&root, &generated)?;
            fs::write(
                out,
                format!("{}\n", serde_json::to_string_pretty(&reports)?),
            )?;
            fs::write(gaps, gaps_text(&reports))?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    #[test]
    fn measurement_requires_explicit_inputs_instead_of_the_builders_checkout() {
        let missing =
            Cli::try_parse_from(["bench", "generate", "--seed", "1", "--out", "output"]).unwrap();
        assert!(
            selected_root(missing.root)
                .unwrap_err()
                .to_string()
                .contains("--root")
        );
        let root = tempfile::tempdir().unwrap();
        let parsed = Cli::try_parse_from([
            std::ffi::OsStr::new("bench"),
            std::ffi::OsStr::new("--root"),
            root.path().as_os_str(),
            std::ffi::OsStr::new("generate"),
            std::ffi::OsStr::new("--seed"),
            std::ffi::OsStr::new("1"),
            std::ffi::OsStr::new("--out"),
            std::ffi::OsStr::new("output"),
        ])
        .unwrap();
        assert_eq!(selected_root(parsed.root).unwrap(), root.path());
    }
}
