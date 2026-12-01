use std::{io::Write, num::NonZeroUsize, path::Path};

use anyhow::{Context as _, bail};
use kyubi_collector::at_rest::SealingWriter;
use kyubi_core::SeqId;

/// The purpose label of an export at rest.
pub(crate) const EXPORT: &str = "export";
/// The row format an export writes when it names none: its shipped version is the one written.
pub(crate) const FORMAT: &str = "readable-row";
/// The file name of a table's rows in the export directory.
const EXTENSION: &str = "parquet";

pub(crate) fn export(
    log: &Path,
    from: SeqId,
    batch_rows: NonZeroUsize,
    format: Option<&str>,
    destination: &Path,
    owners: &kyubi_core::KindOwners,
) -> anyhow::Result<()> {
    let format = match format {
        Some(format) => format.to_owned(),
        None => kyubi_parquet::shipped_format(FORMAT)?,
    };
    let reader = kyubi_collector::log_view::open(log, owners)?;
    let Some(range) = reader
        .sealed_ranges()?
        .into_iter()
        .find(|range| range.start == from)
    else {
        bail!("record {from} is not the start of an acknowledged sealed segment");
    };
    // Claimed before anything is written: an existing destination is refused, never replaced.
    let claimed = kyubi_fs::NewDir::claim(destination).with_context(|| {
        format!(
            "cannot make the export directory {} (it must not exist)",
            destination.display()
        )
    })?;
    let encrypted = kyubi_collector::at_rest::encrypts();
    let mut files = Files { claimed, encrypted };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    // The range's readings resolve against the context in force where it starts: the kinds'
    // owners say which stay in force.
    let in_force = |kind: &kyubi_core::Kind| owners.iter().any(|o| o.owns(kind) && o.in_force());
    let exported = runtime.block_on(kyubi_parquet::write_range(
        &reader, range, batch_rows, &format, &in_force, &mut files,
    ))?;
    // Dropped on any failure above: what was staged and the directory are removed.
    files.claimed.publish()?;
    for (table, rows) in &exported.tables {
        println!(
            "Wrote {rows} rows of {table} as {format} to {}",
            destination.join(file_name(table)).display()
        );
    }
    if exported.tables.is_empty() {
        println!("The range holds no record {format} writes; the directory is empty.");
    }
    if exported.not_sent > 0 {
        println!(
            "{} records are not written: {format} does not send their kind.",
            exported.not_sent
        );
    }
    if let Some(lost) = &exported.lost {
        println!(
            "{} values were written as no value (first at record {}, {}: {}).",
            lost.values, lost.at, lost.field, lost.reason
        );
    }
    if encrypted {
        println!(
            "Each file is a Kyubi encrypted envelope. With the same site configuration and state directory, create a readable Parquet copy of each:"
        );
        for (table, _) in &exported.tables {
            println!(
                "  kyubi keys open-file {} {table}.readable.{EXTENSION} --purpose {EXPORT}",
                destination.join(file_name(table)).display()
            );
        }
    }
    Ok(())
}

fn file_name(table: &str) -> String {
    format!("{table}.{EXTENSION}")
}

/// The export directory as the Parquet writer's destination: one staged file per table, sealed
/// as it is written when the site encrypts (nothing plain touches disk).
struct Files {
    claimed: kyubi_fs::NewDir,
    encrypted: bool,
}

enum File {
    Plain(std::fs::File),
    Sealed(SealingWriter<std::fs::File>),
}

impl Write for File {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        match self {
            Self::Plain(file) => file.write(bytes),
            Self::Sealed(file) => file.write(bytes),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Self::Plain(file) => file.flush(),
            Self::Sealed(file) => file.flush(),
        }
    }
}

impl kyubi_parquet::Destination for Files {
    type File = File;
    fn create(&mut self, table: &str) -> std::io::Result<File> {
        let file = self.claimed.stage(&file_name(table))?;
        Ok(if self.encrypted {
            File::Sealed(SealingWriter::new(EXPORT, file)?)
        } else {
            File::Plain(file)
        })
    }
    fn finish(&mut self, _table: &str, file: File) -> std::io::Result<()> {
        let file = match file {
            File::Plain(file) => file,
            File::Sealed(file) => file.finish()?,
        };
        file.sync_all()
    }
}
