//! Command-line arguments.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};

/// Kyubi: reads plant machine data into a tamper-evident log.
#[derive(Debug, Parser)]
#[command(
    name = env!("CARGO_BIN_NAME"),
    version,
    after_help = "Examples:
  kyubi workspace use ~/kyubi-batch-demo            select a workspace once
  kyubi open                                         browse and review
  kyubi export review.xlsx                           edit the workspace in Excel
  kyubi import review.xlsx --save                    retain Excel edits
  kyubi check                                        validate the stored mapping
  kyubi mapping export --demo-plant --out tags.xlsx   make a workbook to fill in
  kyubi mapping check tags.xlsx                       see what an import would do
  kyubi mapping import tags.xlsx                      store the filled-in workbook
  kyubi run                                           read the devices into the log
  kyubi read --last 20                                the newest readings in the log
  kyubi verify                                        check the log's hash chain

Run `kyubi <command> --help` for the examples of each command."
)]
pub struct Cli {
    /// The channel configuration.
    #[arg(long, global = true, default_value = "config/channels.toml")]
    pub config: PathBuf,
    /// The state folder (mapping, bundles, history, proposals), instead of `[edge] state_dir`. Use a
    /// folder of its own for a demo; `kyubi demo reset --state <dir>` clears it.
    #[arg(long, global = true, value_name = "DIR")]
    pub state: Option<PathBuf>,
    /// Colours and marks in the output: `auto` (a terminal, unless NO_COLOR is set), `always` or
    /// `never`. `--json` output is never styled.
    #[arg(long, global = true, value_enum, default_value_t)]
    pub color: crate::style::ColorChoice,
    /// What to do; without one, the help is printed and the exit status is 2.
    #[command(subcommand)]
    pub command: Option<Command>,
}

/// A one-off task.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Source-authored names from installed read-only document readers.
    #[command(subcommand)]
    Names(NamesCommand),
    /// Find devices on the plant network as proposals: from files, by listening, or by
    /// asking an approved range at an approved pace. Nothing is connected.
    #[command(subcommand)]
    Finding(FindingCommand),
    /// Import acknowledged sealed evidence into a local replica.
    #[command(subcommand)]
    Replica(ReplicaCommand),
    /// Publish sealed evidence without starting collection or command execution.
    #[command(subcommand)]
    Kokonoe(KokonoeCommand),
    /// Review installed-source connections and runtime profiles in the existing workspace revision.
    #[command(subcommand)]
    Connections(ConnectionsCommand),
    /// Review and install local adapter packages without executing their code.
    #[command(subcommand)]
    Adapters(AdaptersCommand),
    /// Show or revise validated local runtime settings with stale-edit protection.
    #[command(subcommand)]
    Settings(SettingsCommand),
    /// Prepare and validate adapter settings against a versioned declaration.
    #[command(subcommand)]
    AdapterSettings(AdapterSettingsCommand),
    /// Show bounded runtime measurements and cache freshness (read only).
    Status {
        #[arg(long)]
        json: bool,
    },
    /// Open the connection workspace (shortcut for workspace open).
    Open {
        #[arg(long)]
        by: Option<String>,
        /// Preload an inactive adapter settings file; explicit test/review/confirmation still apply.
        #[arg(long)]
        setup_draft: Option<PathBuf>,
    },
    /// Export the retained workspace to an Excel workbook.
    Export { file: PathBuf },
    /// Export one sealed WAL segment to a new Parquet file.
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
    /// Preview a workspace workbook; --save retains it and --yes applies it.
    Import(WorkspaceBookImportArgs),
    /// Check a mapping file, or the active stored mapping when omitted.
    Check { file: Option<PathBuf> },
    /// Prepare or apply collection and mapping as one durable revision.
    #[command(subcommand)]
    Workspace(WorkspaceCommand),
    /// Browse an installed source and print its
    /// Variables, to review and paste. Reads only; never subscribes.
    #[command(after_help = "Example:
  kyubi browse --device plc-salts-01")]
    Browse(BrowseArgs),
    /// Reviewed client identities through installed adapters.
    #[command(
        subcommand,
        after_help = "Example:
  kyubi cert create --device plc-salts-01"
    )]
    Cert(CertCommand),
    /// Read the configured devices and seal every reading in the log, until Ctrl+C or SIGTERM.
    /// Writes only to its own log; never to a PLC.
    #[command(
        after_help = "Examples:\n  kyubi run\n  kyubi run --config /etc/kyubi/channels.toml\n\nThe log folder is `[edge] log_dir` in the configuration, or data/raw. Watch it from another terminal with `kyubi read --follow`."
    )]
    Run(RunArgs),
    /// Show what is in the log, read only: values with their mapped names, units and quality, and
    /// the gaps. Needs no running Kyubi.
    #[command(
        after_help = "Examples:\n  kyubi read --last 20\n  kyubi read --since 10m --tag level\n  kyubi read --gaps --since 1d\n  kyubi read --follow --json\n\nThe log folder is --log, or KYUBI_LOG_DIR, or data/raw."
    )]
    Read(ReadArgs),
    /// Check the log's hash chain and print its records, segments and head. Read only; exit
    /// status 1 if the log is damaged.
    #[command(
        after_help = "Examples:\n  kyubi verify\n  kyubi verify --log /var/lib/kyubi/edge-1/raw"
    )]
    Verify(VerifyArgs),
    /// The tag mapping: export a workbook, check it, import it.
    #[command(
        subcommand,
        after_help = "Example:
  kyubi mapping export --demo-plant --out tags.xlsx"
    )]
    Mapping(MappingCommand),
    /// The ontology (ONT-001): words the engineers used that it does not have yet.
    #[command(subcommand, after_help = "Example:\n  kyubi ontology proposals")]
    Ontology(OntologyCommand),
    /// The state folder: move the files an earlier version kept beside channels.toml into it.
    #[command(subcommand, after_help = "Example:\n  kyubi state migrate")]
    State(StateCommand),
    /// The demo: clear its own state folder to start again.
    #[command(
        subcommand,
        after_help = "Example:\n  kyubi demo reset --state demo-state"
    )]
    Demo(DemoCommand),
    /// The plant model: what the current mapping says the plant is made of.
    #[command(subcommand, after_help = "Example:\n  kyubi model show")]
    Model(ModelCommand),
}
/// Engineering-file evidence uses the same pre-fill and mapping review.
#[derive(Debug, Subcommand)]
pub enum NamesCommand {
    /// Keep a source file by hash and propose its labels; never activates them.
    Import {
        /// Installed reader connection ID (from connections list).
        #[arg(long)]
        reader: String,
        /// PLC connection these exact addresses belong to.
        #[arg(long)]
        device: String,
        /// Stable source label; defaults to the absolute file path.
        #[arg(long)]
        source: Option<String>,
        file: PathBuf,
    },
    /// Show all source choices side by side, including changed/vanished names.
    Show,
    /// Open the ordinary mapping review with these source proposals.
    Review {
        #[arg(long)]
        by: Option<String>,
    },
    /// List literal source name/comment pairs as candidate pack words only.
    Candidates,
    /// Record confirmation/correction counts from the active reviewed mapping.
    Feedback,
}

/// Finding devices. Each way is off until a person turns it on.
#[derive(Debug, Subcommand)]
pub enum FindingCommand {
    /// Show what was found and how, the approval, and the never-ask list.
    Show,
    /// Turn on a way that sends nothing: `files` or `listen`.
    On {
        way: String,
        #[arg(long)]
        by: Option<String>,
    },
    /// Turn a no-traffic way off again.
    Off {
        way: String,
        #[arg(long)]
        by: Option<String>,
    },
    /// Take addresses from files already read as names (asset lists, exports, project files).
    FromNames,
    /// Listen for announcements through a reader connection; nothing is sent.
    Listen {
        /// Reader connection ID (from connections list).
        #[arg(long)]
        reader: String,
        /// How long to listen.
        #[arg(long, default_value_t = 5)]
        seconds: u64,
    },
    /// Review, then sign, the range and pace asking may use.
    Approve {
        /// One address, first-last, or base/bits.
        #[arg(long)]
        range: String,
        /// At least this many milliseconds between two questions.
        #[arg(long)]
        every_ms: u64,
        /// Longest wait for one answer, milliseconds.
        #[arg(long)]
        wait_ms: u64,
        /// The review digest printed by the first run; signs the approval.
        #[arg(long)]
        confirm: Option<String>,
        #[arg(long)]
        by: Option<String>,
    },
    /// Ask the approved range through a reader connection, one question per address.
    Ask {
        /// Reader connection ID (from connections list).
        #[arg(long)]
        reader: String,
    },
    /// Stop asking now; the approval is withdrawn.
    Stop {
        #[arg(long)]
        by: Option<String>,
    },
    /// Edit the list of addresses that are never asked.
    #[command(subcommand)]
    NeverAsk(NeverAskCommand),
}

/// The never-ask list always wins over any approval.
#[derive(Debug, Subcommand)]
pub enum NeverAskCommand {
    /// Add an address or range.
    Add {
        range: String,
        /// Why, in your words.
        #[arg(long, default_value = "")]
        note: String,
        #[arg(long)]
        by: Option<String>,
    },
    /// Remove an exact entry; any approval is withdrawn and must be signed again.
    Remove {
        range: String,
        #[arg(long)]
        by: Option<String>,
    },
}

/// Local desired settings; runtime activation is a separate event.
#[derive(Debug, Subcommand)]
pub enum SettingsCommand {
    /// Export a complete editable candidate; refuses to overwrite an existing file.
    Export { file: PathBuf },
    /// Validate a candidate and display its before/after review without storing it.
    Review { file: PathBuf },
    /// Store only the exact reviewed file against its exported revision.
    Import {
        file: PathBuf,
        #[arg(long)]
        review: String,
        #[arg(long)]
        by: Option<String>,
    },
    /// Display all effective values and the desired revision.
    Show,
    /// Save one setting against the exact revision shown by `show`.
    Set {
        name: String,
        value: u64,
        #[arg(long)]
        expect: String,
        #[arg(long)]
        by: Option<String>,
    },
    /// Display a bounded page of immutable local revision history.
    History {
        #[arg(long)]
        limit: std::num::NonZeroUsize,
    },
}

/// What to do with the demo.
#[derive(Debug, Subcommand)]
pub enum DemoCommand {
    /// Remove the mapping, bundles, history and proposals from the folder `--state` names, so the
    /// next export gives fresh guesses. Needs `--state`; refuses the configured state folder and a
    /// folder that holds anything but state files.
    Reset,
}

/// What to do with the state folder.
#[derive(Debug, Subcommand)]
pub enum StateCommand {
    /// Move the state files (mapping, bundles, history, proposals) an earlier version kept next to
    /// channels.toml into the state folder. The only command that moves them; every other command
    /// reads them where they are. Takes the import lock.
    Migrate,
}

/// What to do with the plant model.
#[derive(Debug, Subcommand)]
pub enum ModelCommand {
    /// Show the plant tree of the current mapping (pattern, scope, unit, equipment, signals) and
    /// summarise the tags that are not mapped. Read only.
    #[command(
        after_help = "Examples:\n  kyubi model show\n  kyubi model show --json\n  kyubi model show --class vessel"
    )]
    Show(ModelShowArgs),
}

/// Arguments of `model show`.
#[derive(Debug, Args)]
pub struct ModelShowArgs {
    /// Print JSON instead of a tree.
    #[arg(long)]
    pub json: bool,
    /// Only equipment whose machine type is this class or a kind of it (`vessel` includes
    /// `reactor`), by ONT-001's "is a" tree.
    #[arg(long)]
    pub class: Option<String>,
}

/// Arguments of `ontology show`.
#[derive(Debug, Args)]
pub struct OntologyShowArgs {
    /// Print JSON instead of tables.
    #[arg(long)]
    pub json: bool,
}

/// Arguments of `ontology rule-proposals`.
#[derive(Debug, Args)]
pub struct OntologyRuleProposalsArgs {
    /// Print JSON instead of a table.
    #[arg(long)]
    pub json: bool,
}

/// What to do with the ontology.
#[derive(Debug, Subcommand)]
pub enum OntologyCommand {
    /// List the machine types and measures that `mapping import` met and ONT-001 does not have,
    /// with how many tags use each and some example PLC tags. Read only; nothing in ONT-001
    /// changes by itself.
    #[command(after_help = "Example:\n  kyubi ontology proposals")]
    Proposals(OntologyProposalsArgs),
    /// List ONT-001 rule-refinement proposals when 2 or more confirmed machines of a class have
    /// been marked `correct_as_is` on the same `must_have` or `cannot_have` rule. Read only;
    /// nothing in ONT-001 changes by itself.
    #[command(
        after_help = "Examples:\n  kyubi ontology rule-proposals\n  kyubi ontology rule-proposals --json"
    )]
    RuleProposals(OntologyRuleProposalsArgs),
    /// Show ONT-001: the machine types and measures with their meaning, what each is a kind of
    /// and its synonyms, and which of them the current mapping uses and how often. Read only.
    #[command(after_help = "Examples:\n  kyubi ontology show\n  kyubi ontology show --json")]
    Show(OntologyShowArgs),
}

/// Arguments of `ontology proposals`.
#[derive(Debug, Args)]
pub struct OntologyProposalsArgs {
    /// The proposals file; `ontology-proposals.jsonl` next to the configuration if not given.
    #[arg(long)]
    pub file: Option<PathBuf>,
}

/// What to do with the mapping file.
#[derive(Debug, Subcommand)]
pub enum MappingCommand {
    /// Browse an installed source (reads only; never collects) and write a
    /// mapping CSV with the parts suggested from the browse tree. Rows
    /// already mapped are kept as they are.
    #[command(after_help = "Examples:
  kyubi mapping export --device plc-salts-01 --out tags.xlsx
  kyubi mapping export --demo-plant --out tags.xlsx   try it without a PLC")]
    Export(MappingExportArgs),
    /// Run every import check on a filled-in mapping file and show what it would change. Writes
    /// nothing; exit status 0 if the file can be imported, 1 if not.
    #[command(
        after_help = "Examples:\n  kyubi mapping check tags.xlsx\n  kyubi mapping check tags.xlsx && kyubi mapping import tags.xlsx --yes"
    )]
    Check(MappingCheckArgs),
    /// Check a filled-in mapping file (`.xlsx` or `.csv`), show what it changes and, once you
    /// confirm, store it. Only tags with "Use it?" = Yes are mapped; nothing is stored unless every
    /// one of them passes.
    #[command(after_help = "Examples:
  kyubi mapping import tags.xlsx
  kyubi mapping import tags.xlsx --yes   store without asking")]
    Import(MappingImportArgs),
    /// Open an exported draft CSV in a terminal UI: answer rows, then press `a` to apply.
    /// CSV only â€” for xlsx, first run `mapping export --out x.csv`.
    #[command(after_help = "Examples:
  kyubi mapping review draft.csv
  kyubi mapping review draft.csv --by alice")]
    Review(MappingReviewArgs),
}

/// The file formats of the mapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum MappingFormat {
    /// Comma-separated text; the format kept in git.
    Csv,
    /// An Excel workbook: Equipment and Signals sheets (ADR 0009, step 5c).
    Xlsx,
}

/// Arguments of `mapping export`.
#[derive(Debug, Args)]
pub struct MappingExportArgs {
    /// The device's id in the configuration.
    #[arg(
        long,
        required_unless_present = "demo_plant",
        conflicts_with = "demo_plant"
    )]
    pub device: Option<String>,
    /// Write the mapping for the built-in demo plant instead of browsing a device: realistic tags
    /// in mixed naming styles, to try the workbook without a PLC. Needs no device and no network.
    #[arg(long)]
    pub demo_plant: bool,
    /// This edge's id, overriding `[edge] id` in the configuration.
    #[arg(long, env = "KYUBI_EDGE_ID")]
    pub edge: Option<String>,
    /// The file format: `csv`, or `xlsx` (a workbook with drop-downs; needs `--out`). Without it,
    /// the extension of `--out` decides, and `csv` if there is none.
    #[arg(long, value_enum)]
    pub format: Option<MappingFormat>,
    /// Where to write the CSV (replaced atomically); standard output if not
    /// given.
    #[arg(long)]
    pub out: Option<PathBuf>,
    /// The mapping whose rows are kept. Defaults to `--out` if that file
    /// exists, otherwise `mapping.csv` next to the configuration if that
    /// exists.
    #[arg(long)]
    pub keep: Option<PathBuf>,
}

/// Arguments of `mapping check`.
#[derive(Debug, Args)]
pub struct MappingCheckArgs {
    /// The workbook (`.xlsx`) or CSV to check.
    pub file: PathBuf,
    /// The stored mapping to compare with; `mapping.csv` next to the configuration if not given.
    #[arg(long)]
    pub into: Option<PathBuf>,
    /// Treat the tags of the built-in demo plant as the configured channels.
    #[arg(long)]
    pub demo_plant: bool,
}

/// Arguments of `mapping import`.
#[derive(Debug, Args)]
pub struct MappingImportArgs {
    /// Accept a legacy file without export provenance; Removed tags are not protected.
    #[arg(long)]
    pub allow_unprotected: bool,
    /// The workbook (`.xlsx`) or CSV the engineers filled in.
    pub file: PathBuf,
    /// Apply without asking to confirm.
    #[arg(long)]
    pub yes: bool,
    /// Where the mapping is stored; `mapping.csv` next to the configuration if not given.
    #[arg(long)]
    pub into: Option<PathBuf>,
    /// Treat the tags of the built-in demo plant as the configured channels, so a file made with
    /// `mapping export --demo-plant` can be imported without a PLC.
    #[arg(long)]
    pub demo_plant: bool,
    /// Who is importing, for the mapping history; the operating system user if not given.
    #[arg(long, value_name = "NAME")]
    pub by: Option<String>,
    /// The edge whose mapping history this goes into; `[edge] id` of the configuration if not
    /// given.
    #[arg(long, env = "KYUBI_EDGE_ID")]
    pub edge: Option<String>,
}

/// Arguments of `mapping review`.
#[derive(Debug, Args)]
pub struct MappingReviewArgs {
    /// Accept a legacy draft without export provenance; Removed tags are not protected.
    #[arg(long)]
    pub allow_unprotected: bool,
    /// The CSV draft to review (use `mapping export --out x.csv` to create one).
    pub file: PathBuf,
    /// Where the mapping is stored; `mapping.csv` next to the configuration if not given.
    #[arg(long)]
    pub into: Option<PathBuf>,
    /// Who is reviewing, for the history record; the OS user if not given.
    #[arg(long, value_name = "NAME")]
    pub by: Option<String>,
    /// Treat the tags of the built-in demo plant as the configured channels.
    #[arg(long)]
    pub demo_plant: bool,
    /// The edge whose mapping history this goes into; `[edge] id` of the configuration if not
    /// given.
    #[arg(long, env = "KYUBI_EDGE_ID")]
    pub edge: Option<String>,
}

/// Where `read` and `verify` find the log.
const LOG_HELP: &str = "The log's folder (the one with the MANIFEST file). Without it: `[edge] log_dir` in the configuration, or data/raw.";

/// Arguments of `run`.
#[derive(Debug, Args)]
pub struct RunArgs {
    /// Enable local business ingress using an explicit source/secret policy JSON file.
    #[arg(long, value_name = "FILE")]
    pub business_ingress: Option<PathBuf>,
    /// Maximum wait for readings from a replacement source before restoring its previous configuration.
    #[arg(long,value_parser=clap::value_parser!(u32).range(100..=60_000))]
    pub handover_timeout_ms: Option<u32>,
    /// This edge's id, overriding `[edge] id` in the configuration.
    #[arg(long, env = "KYUBI_EDGE_ID")]
    pub edge: Option<String>,
}

/// Arguments of `read`.
#[derive(Debug, Args)]
pub struct ReadArgs {
    #[doc = "The log's folder (the one with the MANIFEST file)."]
    #[arg(long, env = "KYUBI_LOG_DIR", help = LOG_HELP)]
    pub log: Option<PathBuf>,
    /// Show only the newest N records (of those that match). Without it, 20; with `--since`,
    /// everything since then.
    #[arg(long, value_name = "N")]
    pub last: Option<usize>,
    /// Show records from a point in time or a record: a length of time ago (`30s`, `10m`, `2h`,
    /// `1d`) or a record number (`1200`, that record and after).
    #[arg(long, value_name = "DURATION|RECORD")]
    pub since: Option<Since>,
    /// Show only tags whose name contains this (any case): the mapped name, or the PLC's.
    #[arg(long, value_name = "NAME")]
    pub tag: Option<String>,
    /// Show only gap records (the times no data was received), with their cause.
    #[arg(long)]
    pub gaps: bool,
    /// Keep running and show new records as they are stored (stop with Ctrl+C).
    #[arg(long)]
    pub follow: bool,
    /// Show the mapping history instead of readings: who imported which mapping file, when, what
    /// it changed and how its rows were approved. The history is the `mapping-history` folder next to
    /// the configuration.
    #[arg(long, conflicts_with_all = ["tag", "gaps"])]
    pub mapping_history: bool,
    /// One JSON object per line instead of text.
    #[arg(long)]
    pub json: bool,
}

/// Arguments of `verify`.
#[derive(Debug, Args)]
pub struct VerifyArgs {
    #[doc = "The log's folder (the one with the MANIFEST file)."]
    #[arg(long, env = "KYUBI_LOG_DIR", help = LOG_HELP)]
    pub log: Option<PathBuf>,
}

/// Where `read --since` starts: a length of time ago, or a record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Since {
    /// Records stored this long ago or later.
    Age(std::time::Duration),
    /// This record and the ones after it.
    Record(kyubi_core::SeqId),
}

impl std::str::FromStr for Since {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let text = text.trim();
        let wrong = || {
            format!(
                "`{text}` is not a length of time like 30s, 10m, 2h or 1d, nor a record number like 1200"
            )
        };
        if let Ok(number) = text.parse::<u64>() {
            return kyubi_core::SeqId::new(number)
                .map(Self::Record)
                .map_err(|_| "record numbers start at 1".to_owned());
        }
        let split = text.char_indices().next_back().map_or(0, |(at, _)| at);
        let (digits, unit) = text.split_at(split);
        let seconds = match unit {
            "s" => 1,
            "m" => 60,
            "h" => 3_600,
            "d" => 86_400,
            _ => return Err(wrong()),
        };
        let count: u64 = digits.parse().map_err(|_| wrong())?;
        count
            .checked_mul(seconds)
            .map(|s| Self::Age(std::time::Duration::from_secs(s)))
            .ok_or_else(wrong)
    }
}

/// What to do with a client certificate.
#[derive(Debug, Subcommand)]
pub enum CertCommand {
    /// Review a package-declared client identity action; confirmation is separate.
    Create(CertCreateArgs),
}

/// Arguments of `cert create`.
#[derive(Debug, Args)]
pub struct CertCreateArgs {
    /// The device's id in the configuration.
    #[arg(long)]
    pub device: String,
    /// Collector identity override supplied to the package's identity profile.
    #[arg(long, env = "KYUBI_EDGE_ID")]
    pub edge: Option<String>,
    /// One-operation lifetime override in days; omission uses security.validity_days.
    #[arg(long)]
    pub days: Option<u32>,
    /// Replace an existing certificate (rotation). The server's owner must
    /// trust the new one.
    #[arg(long)]
    pub replace: bool,
    /// Exact local-action review digest; omission reviews without mutation.
    #[arg(long)]
    pub confirm: Option<String>,
}

/// Arguments of `browse`.
#[derive(Debug, Args)]
pub struct BrowseArgs {
    /// The device's id in the configuration.
    #[arg(long)]
    pub device: String,
    /// This edge's id, overriding `[edge] id` in the configuration; part of
    /// the client's application URI (`urn:kyubi:<edge>:<device>`).
    #[arg(long, env = "KYUBI_EDGE_ID")]
    pub edge: Option<String>,
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn the_definition_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn browse_takes_a_device_and_an_edge() {
        let cli =
            Cli::try_parse_from(["kyubi", "browse", "--device", "opc-plc", "--edge", "edge-1"])
                .unwrap();
        assert_eq!(cli.config, PathBuf::from("config/channels.toml"));
        match cli.command {
            Some(Command::Browse(args)) => {
                assert_eq!(args.device, "opc-plc");
                assert_eq!(args.edge.as_deref(), Some("edge-1"));
            }
            other => panic!("expected browse, got {other:?}"),
        }
    }

    #[test]
    fn cert_create_takes_a_device_days_and_replace() {
        let cli = Cli::try_parse_from([
            "kyubi",
            "cert",
            "create",
            "--device",
            "plc-1",
            "--days",
            "90",
            "--replace",
        ])
        .unwrap();
        match cli.command {
            Some(Command::Cert(CertCommand::Create(args))) => {
                assert_eq!(args.device, "plc-1");
                assert_eq!(args.days, Some(90));
                assert!(args.replace);
            }
            other => panic!("expected cert create, got {other:?}"),
        }
        let defaults =
            Cli::try_parse_from(["kyubi", "cert", "create", "--device", "plc-1"]).unwrap();
        match defaults.command {
            Some(Command::Cert(CertCommand::Create(args))) => {
                assert_eq!(args.days, None);
                assert!(!args.replace);
            }
            other => panic!("expected cert create, got {other:?}"),
        }
    }

    #[test]
    fn mapping_export_takes_a_device_and_optional_files() {
        let cli = Cli::try_parse_from([
            "kyubi", "mapping", "export", "--device", "opc-plc", "--out", "m.csv",
        ])
        .unwrap();
        match cli.command {
            Some(Command::Mapping(MappingCommand::Export(args))) => {
                assert_eq!(args.device.as_deref(), Some("opc-plc"));
                assert_eq!(args.out, Some(PathBuf::from("m.csv")));
                assert_eq!(args.keep, None);
            }
            other => panic!("expected mapping export, got {other:?}"),
        }
        assert!(Cli::try_parse_from(["kyubi", "mapping", "export"]).is_err());
        let demo = Cli::try_parse_from(["kyubi", "mapping", "export", "--demo-plant"]).unwrap();
        assert!(matches!(
            demo.command,
            Some(Command::Mapping(MappingCommand::Export(
                MappingExportArgs {
                    demo_plant: true,
                    device: None,
                    ..
                }
            )))
        ));
        assert!(
            Cli::try_parse_from([
                "kyubi",
                "mapping",
                "export",
                "--demo-plant",
                "--device",
                "d"
            ])
            .is_err()
        );
        // Native discovery options belong to the package's settings declaration.
        assert!(
            Cli::try_parse_from([
                "kyubi",
                "mapping",
                "export",
                "--device",
                "d",
                "--root",
                "opaque-root"
            ])
            .is_err()
        );
        assert!(
            Cli::try_parse_from([
                "kyubi",
                "mapping",
                "export",
                "--device",
                "d",
                "--include-server"
            ])
            .is_err()
        );
    }

    #[test]
    fn mapping_export_takes_a_format() {
        let parse = |extra: &[&str]| {
            let mut args = vec!["kyubi", "mapping", "export", "--device", "d"];
            args.extend(extra);
            Cli::try_parse_from(args)
        };
        match parse(&["--format", "xlsx", "--out", "m.xlsx"])
            .unwrap()
            .command
        {
            Some(Command::Mapping(MappingCommand::Export(args))) => {
                assert_eq!(args.format, Some(MappingFormat::Xlsx));
            }
            other => panic!("expected mapping export, got {other:?}"),
        }
        assert!(parse(&["--format", "ods"]).is_err());
    }

    #[test]
    fn read_takes_a_duration_or_a_record_and_the_other_options() {
        let parse = |extra: &[&str]| {
            let mut args = vec!["kyubi", "read"];
            args.extend(extra);
            Cli::try_parse_from(args)
        };
        match parse(&["--since", "10m", "--tag", "level", "--gaps", "--json"])
            .unwrap()
            .command
        {
            Some(Command::Read(args)) => {
                assert_eq!(
                    args.since,
                    Some(Since::Age(std::time::Duration::from_secs(600)))
                );
                assert_eq!(args.tag.as_deref(), Some("level"));
                assert!(args.gaps && args.json && !args.follow);
                assert_eq!(args.last, None);
            }
            other => panic!("expected read, got {other:?}"),
        }
        let record = parse(&["--since", "1200", "--last", "5", "--follow"]).unwrap();
        match record.command {
            Some(Command::Read(args)) => {
                assert_eq!(
                    args.since,
                    Some(Since::Record(kyubi_core::SeqId::new(1200).unwrap()))
                );
                assert_eq!(args.last, Some(5));
                assert!(args.follow);
            }
            other => panic!("expected read, got {other:?}"),
        }
        for bad in ["5x", "m", "0", "-3s", ""] {
            assert!(parse(&["--since", bad]).is_err(), "{bad:?}");
        }
    }

    proptest::proptest! {
        #[test]
        fn since_parsing_never_panics_for_any_text(text in "\\PC*") {
            let _ = text.parse::<Since>();
        }

        #[test]
        fn since_parsing_never_panics_on_a_multibyte_unit(digits in "[0-9]{0,3}", unit in "\\PC") {
            let _ = format!("{digits}{unit}").parse::<Since>();
        }
    }

    #[test]
    fn since_with_a_multibyte_last_character_is_an_error() {
        for bad in ["5Ã©", "Ã©", "10Ð¼Ð¸Ð½", "1ðŸ˜€"] {
            assert!(bad.parse::<Since>().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn verify_takes_the_log_folder() {
        let cli = Cli::try_parse_from(["kyubi", "verify", "--log", "/tmp/raw"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Verify(VerifyArgs { log: Some(log) })) if log.as_os_str() == "/tmp/raw"
        ));
        // Without it the folder comes from the configuration (`[edge] log_dir`), else data/raw.
        let cli = Cli::try_parse_from(["kyubi", "verify"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Verify(VerifyArgs { log: None }))
        ));
    }

    #[test]
    fn run_takes_the_global_config_and_an_optional_edge() {
        let cli = Cli::try_parse_from(["kyubi", "run", "--config", "c.toml"]).unwrap();
        assert_eq!(cli.config.as_os_str(), "c.toml");
        assert!(matches!(
            cli.command,
            Some(Command::Run(RunArgs {
                edge: None,
                handover_timeout_ms: None,
                business_ingress: None
            }))
        ));
    }

    #[test]
    fn browse_needs_a_device_but_not_an_edge() {
        let error = Cli::try_parse_from(["kyubi", "browse", "--edge", "e"]).unwrap_err();
        assert!(error.to_string().contains("--device"), "{error}");
        assert!(Cli::try_parse_from(["kyubi", "browse", "--device", "d"]).is_ok());
    }
}

/// Workspace revision storage commands; connection-first TUI follows separately.
#[derive(Debug, Subcommand)]
pub enum WorkspaceCommand {
    /// Remember a workspace directory (channels.toml) for subsequent commands.
    Use { dir: PathBuf },
    /// Show the selected workspace and its absolute paths.
    Current,
    /// Stop using the selected workspace; no project files are removed.
    Forget,
    /// Export retained mapping and independent collection choices to Excel.
    ExportBook {
        #[arg(long)]
        out: PathBuf,
    },
    /// Preview/retain/apply an exported workspace workbook.
    ImportBook(WorkspaceBookImportArgs),
    /// Open configured connections and review collection/mapping without export.
    Open {
        #[arg(long)]
        by: Option<String>,
    },
    /// Export credential-free collection intent and print both opening bases.
    Export {
        #[arg(long)]
        out: PathBuf,
    },
    /// Preview a combined revision; --yes stores it for runtime validation.
    Apply(WorkspaceApplyArgs),
    /// Review component policy files through the same revision action as F1.
    #[command(subcommand)]
    Settings(ComponentSettingsCommand),
}

/// Owner-declared component policy file commands. No package installation.
#[derive(Debug, Subcommand)]
pub enum ComponentSettingsCommand {
    /// List available configuration owners, without installing or enabling anything.
    List,
    /// Export current requested values and their workspace/schema bindings.
    Export {
        /// Implementation identity printed by list.
        #[arg(long)]
        owner: String,
        /// New destination TOML file.
        #[arg(long)]
        out: PathBuf,
    },
    /// Preview; --confirm applies the exact reviewed bytes through the shared action.
    Apply {
        /// Exported, edited component policy TOML file.
        file: PathBuf,
        /// Exact settings-review digest printed by preview.
        #[arg(long)]
        confirm: Option<String>,
        /// Actor identity; defaults to the current OS user.
        #[arg(long)]
        by: Option<String>,
    },
}

/// Inputs to the combined revision transaction.
#[derive(Debug, Args)]
pub struct WorkspaceApplyArgs {
    /// Exported mapping CSV, including its opening base digest.
    pub mapping: PathBuf,
    /// Credential-free collection JSON from workspace export.
    #[arg(long)]
    pub collection: PathBuf,
    /// Collection base printed by workspace export; compared again under lock.
    #[arg(long)]
    pub collection_base: String,
    /// Exact settings review digest printed by preview; required for settings changes.
    #[arg(long)]
    pub settings_review: Option<String>,
    /// Apply after validation; otherwise print a preview only.
    #[arg(long)]
    pub yes: bool,
    /// Reviewer identity; otherwise the OS user.
    #[arg(long)]
    pub by: Option<String>,
}

/// Excel edits retain original workspace bases; neither flag means preview only.
#[derive(Debug, Args)]
pub struct WorkspaceBookImportArgs {
    /// Exported workspace workbook.
    pub file: PathBuf,
    /// Retain edits without applying; continue them in the TUI.
    #[arg(long, conflicts_with = "yes")]
    pub save: bool,
    /// Apply the combined mapping/collection revision and retain the new bases.
    #[arg(long)]
    pub yes: bool,
    /// Reviewer identity for an apply.
    #[arg(long)]
    pub by: Option<String>,
}

/// A registered identity or an explicit descriptor for inactive file preflight.
#[derive(Debug, Args)]
pub struct AdapterMetadataArgs {
    /// Already registered adapter implementation identity.
    #[arg(
        long,
        conflicts_with = "declaration",
        required_unless_present = "declaration"
    )]
    pub adapter: Option<String>,
    /// Exact installed version; required when multiple versions provide this identity.
    #[arg(long, requires = "adapter", conflicts_with = "declaration")]
    pub version: Option<String>,
    /// TOML or JSON metadata for preflight; this does not install an adapter.
    #[arg(long, conflicts_with = "adapter", required_unless_present = "adapter")]
    pub declaration: Option<PathBuf>,
}
/// File preflight does not register, test or activate an implementation.
#[derive(Debug, Subcommand)]
pub enum AdapterSettingsCommand {
    /// Show setup metadata from verified installed packages, without executing them.
    List,
    /// Write an inactive settings template; existing destinations are refused.
    Template {
        #[command(flatten)]
        source: AdapterMetadataArgs,
        file: PathBuf,
    },
    /// Validate exact declared types/defaults and show structured fields without activation.
    Review {
        #[command(flatten)]
        source: AdapterMetadataArgs,
        file: PathBuf,
    },
}

/// Package trust and installation are separate from connection activation.
#[derive(Debug, Subcommand)]
pub enum AdaptersCommand {
    /// List integrity-checked installed packages; setup metadata uses adapter-settings list.
    List {
        #[arg(long)]
        json: bool,
    },
    /// Review exact local package bytes and capture the registry revision.
    Review {
        directory: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Install only the reviewed bytes with explicit local-code trust; never starts a driver.
    Install {
        directory: PathBuf,
        /// Exact review digest printed by adapters review.
        #[arg(long)]
        confirm: String,
        /// Trust this package as local executable code, not as sandboxed data.
        #[arg(long)]
        trust_code: bool,
        #[arg(long)]
        json: bool,
    },
}

/// Installed source candidates use TOML files and the existing revision/CAS authority.
#[derive(Debug, Subcommand)]
pub enum ConnectionsCommand {
    /// List installed-source collection intent; configuration is not evidence of a live connection.
    List,
    /// Export the current installed-source snapshot with its exact opening revision.
    Export { file: PathBuf },
    /// Add an inactive template to the current snapshot; edit settings, runtime argv and addresses.
    Template {
        file: PathBuf,
        #[arg(long)]
        adapter: String,
        #[arg(long)]
        version: String,
        #[arg(long)]
        id: String,
        /// Absolute runtime executable for a new runtime profile; no PATH search or execution.
        #[arg(long)]
        program: Option<PathBuf>,
    },
    /// Validate and show revision-bound changes without launching code or storing anything.
    Review { file: PathBuf },
    /// Explicitly test enabled sources without storing or activating their candidate.
    Test {
        file: PathBuf,
        /// Trust the exact fingerprinted runtime and its reviewed invocation.
        #[arg(long)]
        trust_runtime: bool,
    },
    /// Discover data through bounded pages in one owned session; otherwise declare addresses.
    Discover {
        file: PathBuf,
        #[arg(long)]
        id: String,
        /// Initial cursor only for adapters supporting resumption in a new session; normal discovery follows pages automatically.
        #[arg(long)]
        cursor: Option<String>,
        #[arg(long)]
        trust_runtime: bool,
    },
    /// List or review a package-declared local preparation action; confirmation is separate.
    Prepare {
        file: PathBuf,
        #[arg(long)]
        id: String,
        #[arg(long)]
        action: Option<String>,
        /// Exact review digest printed for this candidate, actor, action and policy.
        #[arg(long, requires = "action")]
        confirm: Option<String>,
        #[arg(long)]
        trust_runtime: bool,
        #[arg(long)]
        by: Option<String>,
    },
    /// Recheck exact bytes/runtime/package, test readiness, and store desired configuration.
    Apply {
        file: PathBuf,
        #[arg(long)]
        confirm: String,
        #[arg(long)]
        trust_runtime: bool,
        #[arg(long)]
        by: Option<String>,
    },
}

#[cfg(test)]
mod interface_removal_tests {
    use super::Cli;
    use clap::Parser;

    #[test]
    fn removed_web_command_is_rejected_and_administration_remains_available() {
        assert!(Cli::try_parse_from(["kyubi", "web"]).is_err());
        for command in [
            vec!["kyubi", "status"],
            vec!["kyubi", "read", "--last", "1"],
            vec!["kyubi", "verify"],
            vec!["kyubi", "adapter-settings", "list"],
        ] {
            assert!(Cli::try_parse_from(command).is_ok());
        }
    }
}

#[derive(Debug, Subcommand)]
pub enum ReplicaCommand {
    /// Verify and import through the source ACKED head. Re-sends are idempotent.
    Import {
        #[arg(long)]
        from: PathBuf,
        #[arg(long)]
        to: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
pub enum KokonoeCommand {
    /// Run configured publishing faces from a verified, acknowledged local replica.
    Run {
        #[arg(long)]
        replica: PathBuf,
    },
}
