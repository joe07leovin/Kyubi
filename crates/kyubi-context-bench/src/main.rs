//! Standalone offline benchmark command; not a runtime subcommand.
use anyhow::Result;
use clap::{Parser, Subcommand};
use kyubi_context_bench::{
    baseline, default_root, gaps_text, generate, generate_role, score, table,
};
use std::{fs, path::PathBuf};

#[derive(Parser)]
#[command(about = "Offline context measurement; never changes runtime mappings")]
struct Cli {
    #[arg(long, global = true, default_value_os_t = default_root())]
    root: PathBuf,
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
fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Generate {
            seed,
            out,
            size,
            role,
        } => {
            let paths = if let Some(role) = role {
                generate_role(&cli.root, &role, seed, &out, size)?
            } else {
                generate(&cli.root, seed, &out, size)?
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
            let report = score(&cli.root, &set, packs.as_deref(), empty)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                print!("{}", table(&report));
            }
        }
        Command::FilesBaseline { generated, out } => {
            let counts = kyubi_context_bench::files_baseline(&cli.root, &generated)?;
            fs::write(out, format!("{}\n", serde_json::to_string_pretty(&counts)?))?;
        }
        Command::Baseline {
            generated,
            out,
            gaps,
        } => {
            let reports = baseline(&cli.root, &generated)?;
            fs::write(
                out,
                format!("{}\n", serde_json::to_string_pretty(&reports)?),
            )?;
            fs::write(gaps, gaps_text(&reports))?;
        }
    }
    Ok(())
}
