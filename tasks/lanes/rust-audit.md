# Rust audit: structure (reviewer 2026-11-22)
Status: BUILDING (builder; branch main-work/rust-audit from main-work/refactor-r1)

Branch: main-work/rust-audit. Never push to main.

## Asked
(1) the documents log's 100 x 100 ms open retry and detached role services: join instead;
(2) run_recovery copies opcua/backfill and both poll with sleep: one worker through the history
contract, woken by a Notify; (4) globals (role PORTS, kyubi-wal DEFAULT_CIPHER, state OVERRIDE,
deploy LIMITS): build in kyubi-bin and inject; (5) the WRITING mutexes of the definitions and
learning logs: a log handle with seal_if(check) that owns the lock; (11) the copied package
manifest builder; core cap without the test support kit; architecture rules for statics, counted
sleeps, copied files and detached spawns.

## Result
| Step | Commit | What |
|---|---|---|
| 1 rules | 6bdfc98e | process-wide statics (26, plus 3 in infrastructure that go first), counted-sleep retries (1), mostly-copied files (4 pairs: at least 30 shared lines and over half the smaller file), detached spawns in roles, engine and base (13 in 10 files); each list may only shrink |
| 2 joins | 657a06c4 | the document engine's side holds its thread and joins it on drop (queue closed, log closed first); its writer opens once, no retry. `role::start` returns the service's task; the run joins every service once stopped, whichever way it ends. Counted sleeps: 0 (locked); detached spawns 13 -> 11 |
| 3 manifests | 280fc0d1, 9d134fce | `kyubi_source_process::package::{manifest, reviewed}`: fins, iec104 and OPC UA build on `AdapterManifest::native`; fins and iec104 start through one pinned-manifest check (the package passes its bounded reader, so the source host gains no file-system dependency). Manifests byte for byte the same as before (checked against the old binaries). kafka and mqtt already used the sink host's builder |
| 4 core cap | 456c9876 | the core's cap counts the contract only: 6,093 lines without the test support kit (1,907), cap 6,100 |
| tests | | kyubi-role-screen 63, kyubi-base + screen 185, connectors + fins + iec104 + source host 350: all passed; architecture 47 |

## Next (planned, not started)
- (4) globals. DEFAULT_CIPHER first (infrastructure): 19 production sites build a log config and
  take the process cipher silently, and the site cipher itself sits in another global
  (`at_rest` LIVE). Plan: the log opener of R1 carries the cipher; every engine and role log is
  built through it; a rule that a production `WalConfig::builder` names its cipher (or says it
  is sealed on purpose), so no log can be left unencrypted by a missed site. Then role PORTS,
  state OVERRIDE and deploy LIMITS built in kyubi-bin and passed in.
- (4)+(5) are one step: the rule book reaches the screen through the global role PORTS
  (`role::rule_book()`, `role::format`, `role::terminal`), so the log handles and the ports go
  in together. Proposed: `role::Context` carries the registry's ports and the definitions and
  learning log handles; roles take them at prepare (the screen's `Ports`, the rules book, the
  learning port), and the global accessors go. It changes the role port traits: reviewer to
  confirm before code.
- (5) WRITING: a definitions-log and learning-log handle owning the lock (`seal_if(check)`),
  built once and passed to the rules book, the schema screen and the learning port (the
  `RuleBook` role port takes it).
- (2) one gap-recovery worker: the two `BackfillWorker`s are the same generic code (OPC UA's has
  one more type parameter), but no crate both may reach can hold it: kyubi-connectors (an
  adapter) may depend only on kyubi-history-contract, kyubi-source-process (infrastructure) on no
  feature crate. Options: (a) the worker in kyubi-history-contract (it becomes async, no longer
  pure rules); (b) a new adapter-tier crate for the history worker both use. Reviewer to choose;
  the Notify wake (instead of polling `pause_poll`) comes with it.
- the remaining detached spawns (11), statics (26 + 3), copied files (4 pairs) shrink with
  these.
