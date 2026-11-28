//! The exports role: one sealed log segment to a Parquet file, for analysis tools. Built on the
//! base's role port and log views, and the shared Parquet writer.

mod parquet_export;

use std::path::PathBuf;

use kyubi_base::role::{Behaviour, Commands, Context, Group, Role};

/// The exports role.
#[derive(Debug, Default)]
pub struct Exports;

impl Role for Exports {
    fn name(&self) -> &str {
        "exports"
    }
    fn commands(&self) -> Vec<Box<dyn Commands>> {
        vec![Box::new(Group::new(run).behaviour(|_| Behaviour {
            workspace: false,
            ..Behaviour::default()
        }))]
    }
}

// The commands it adds (a plain comment: clap would make a doc comment the parent's help).
#[derive(Debug, clap::Subcommand)]
enum Command {
    /// Export one sealed WAL segment. Encrypted sites write a Kyubi envelope readable with keys open-file.
    ExportParquet {
        /// WAL directory containing the segment.
        #[arg(long)]
        log: PathBuf,
        /// First record of the sealed segment.
        #[arg(long)]
        from: std::num::NonZeroU64,
        /// Maximum rows to buffer per batch and row group.
        #[arg(long)]
        batch_rows: std::num::NonZeroUsize,
        /// Destination file, which must not exist.
        file: PathBuf,
    },
}

fn run(context: &Context, command: Command) -> anyhow::Result<()> {
    match command {
        Command::ExportParquet {
            log,
            from,
            batch_rows,
            file,
        } => parquet_export::export(
            &context.config,
            &log,
            kyubi_core::SeqId::new(from.get())?,
            batch_rows,
            &file,
            &context.owners,
        ),
    }
}
