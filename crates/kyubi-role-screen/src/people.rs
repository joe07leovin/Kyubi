//! `kyubi people`: glue only. clap for the command, the access log as the people service's
//! `Seal` port, and printing. The logic is in kyubi-security (the store, the local channel) and
//! kyubi-people-service (the service, the offline path).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, anyhow};
use kyubi_core::LogId;
use kyubi_people_service::protocol::{ListRow, Refusal, Reply, Request};
use kyubi_people_service::seal::{Seal, SealError};
use kyubi_security::people::{PeopleChange, Policy};
use kyubi_wal::{LogMode, WalConfig};

// The commands it adds (a plain comment: clap would make a doc comment the parent's help).
#[derive(Debug, clap::Subcommand)]
pub(crate) enum Command {
    /// Who can sign in here, and a way back in when a password is lost (run as root or an
    /// elevated Administrator).
    #[command(name = "people", subcommand)]
    People(PeopleCommand),
}

#[derive(Debug, clap::Subcommand)]
pub(crate) enum PeopleCommand {
    /// Name, role, enabled, password set, passkeys and last sign-in of every person.
    List,
    /// A new one-time link for a person: earlier code and sessions end. Prints the link once.
    Reset {
        /// The person's name, as `kyubi people list` shows it.
        name: String,
        /// Also remove every sign-in passkey of the person (a lost or stolen device).
        #[arg(long)]
        drop_keys: bool,
    },
    /// Sign-in refused, sessions ended, code dropped.
    Disable {
        /// The person's name.
        name: String,
    },
    /// Sign-in taken again; the password is as it was.
    Enable {
        /// The person's name.
        name: String,
    },
}

/// The people policy beside the configuration (`people.toml`); the shipped defaults when there
/// is none. A file that is not valid is an error: a weaker limit must not be taken silently.
pub(crate) fn policy(config: &Path) -> anyhow::Result<Policy> {
    let path = crate::front_door::beside(config, "people.toml");
    match std::fs::read_to_string(&path) {
        Ok(text) => Policy::parse(&text).map_err(|e| anyhow!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Policy::default()),
        Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
    }
}

/// The access log's folder, in the state folder.
const ACCESS_LOG: &str = "access-log";

fn access_dir(config: &Path) -> PathBuf {
    kyubi_collector::state::dir(config).join(ACCESS_LOG)
}

fn log_config(
    config: &Path,
    owners: &kyubi_core::KindOwners,
    storage: Arc<dyn kyubi_wal::Storage>,
) -> anyhow::Result<WalConfig> {
    let edge = kyubi_collector::workspace::load(config)?.edge_id(None)?;
    let builder = kyubi_collector::at_rest::chosen(
        WalConfig::builder(
            access_dir(config),
            LogId::access(edge),
            LogMode::Sealing,
            Arc::new(kyubi_collector::log_view::NoAlarms),
        )
        .owners(owners.clone())
        .storage(storage),
    );
    builder.build().map_err(|e| anyhow!("{e}"))
}

/// The running service's seal: records go through the access log's own thread (the one writer
/// of that log while the service runs), and are read through that writer's reader.
pub(crate) struct PortsSeal {
    pub(crate) ports: Arc<crate::front_door::Ports>,
}

impl Seal for PortsSeal {
    fn seal(&self, change: &PeopleChange) -> Result<u64, SealError> {
        self.ports
            .seal_people(change)
            .ok_or_else(|| SealError("the access log refused the record".into()))
    }
    fn last(&self) -> Result<Option<PeopleChange>, SealError> {
        let reader = self
            .ports
            .access_reader()
            .ok_or_else(|| SealError("the access log is not open".into()))?;
        kyubi_people_service::seal::last_in(&reader)
    }
}

/// The offline seal: the command opens the access log itself (the service is stopped), only
/// through its folder `held` (held by its handle and checked before this is called): every
/// file is opened, made, renamed and removed through that handle, never following a link, and
/// every file the log makes is given to `account` through its own handle as it is made.
pub(crate) fn open_offline_log(
    config: &Path,
    owners: &kyubi_core::KindOwners,
    account: &kyubi_fs::Account,
    held: kyubi_fs::HeldDir,
) -> Result<Box<dyn kyubi_people_service::offline::OfflineLog>, SealError> {
    let fail = |e: &dyn std::fmt::Display| SealError(e.to_string());
    if held.path() != access_dir(config) {
        return Err(fail(&format!(
            "{} is not the access log folder",
            held.path().display()
        )));
    }
    let storage: Arc<dyn kyubi_wal::Storage> =
        Arc::new(kyubi_wal::HeldStorage::new(held, account.clone()));
    let wal = log_config(config, owners, storage).map_err(|e| fail(&e))?;
    Ok(Box::new(kyubi_people_service::wal_seal::WalSeal::open(
        wal,
    )?))
}

fn wall_ms() -> i64 {
    kyubi_collector::log_view::now().get()
}

/// The people service for a running Kyubi: the store in the state folder, sealed through the
/// access log's own thread, with the first admin carried over from the first run. Starts the
/// local channel when the service manager passed one.
pub(crate) fn start_service(
    config: &Path,
    ports: Arc<crate::front_door::Ports>,
    first_run: Arc<kyubi_security::first_run::FirstRun>,
    admin_role: &str,
    endpoint: &kyubi_security::local::PassedEndpoint,
    stop: Arc<std::sync::atomic::AtomicBool>,
) -> anyhow::Result<Arc<kyubi_people_service::PeopleService>> {
    let policy = policy(config)?;
    let service = kyubi_people_service::PeopleService::start(
        kyubi_people_service::Setup {
            dir: kyubi_collector::state::dir(config),
            policy,
            seal: Arc::new(PortsSeal { ports }),
            first_run: Some(first_run),
            admin_role: Some(admin_role.to_owned()),
            rounds: std::num::NonZeroU32::new(kyubi_security::first_run::PASSWORD_ROUNDS)
                .ok_or_else(|| anyhow!("no password rounds"))?,
        },
        wall_ms(),
    )
    .map_err(|e| anyhow!("the people store cannot start: {e}"))?;
    let service = Arc::new(service);
    if service.held() {
        tracing::warn!(
            "the people file changed outside Kyubi: password sign-in is held until `kyubi people` seals it again"
        );
    }
    serve_channel(config, &service, endpoint, stop);
    Ok(service)
}

#[cfg(unix)]
fn serve_channel(
    config: &Path,
    service: &Arc<kyubi_people_service::PeopleService>,
    endpoint: &kyubi_security::local::PassedEndpoint,
    stop: Arc<std::sync::atomic::AtomicBool>,
) {
    use kyubi_security::local::unix as channel;
    // Taken (close-on-exec) and the process hardened at program start: kyubi-bin's main.
    let container =
        service.policy().local_admin == kyubi_security::people::LocalAdmin::ServiceAccount;
    let passed = match endpoint.take() {
        Ok(None) if container => channel::bind_private(&container_socket(config)).map(Some),
        other => other,
    };
    match passed {
        Ok(Some(listener)) => {
            if service.policy().local_admin == kyubi_security::people::LocalAdmin::ServiceAccount {
                tracing::warn!(
                    "local_admin = service-account: the service's own account may use `kyubi people` (weaker; for containers)"
                );
            }
            let service = service.clone();
            let spawned = std::thread::Builder::new()
                .name("kyubi-people-channel".into())
                .spawn(move || {
                    if let Err(e) =
                        kyubi_people_service::serve::serve_unix(&service, listener, &stop)
                    {
                        tracing::warn!("the local channel stopped: {e}");
                    }
                });
            if let Err(e) = spawned {
                tracing::warn!("the local channel could not start: {e}");
            }
        }
        Ok(None) => tracing::info!(
            "no local channel was passed by the service manager: `kyubi people` works offline only"
        ),
        Err(e) => tracing::warn!("the local channel was refused: {e}"),
    }
}

#[cfg(not(unix))]
fn serve_channel(
    config: &Path,
    service: &Arc<kyubi_people_service::PeopleService>,
    endpoint: &kyubi_security::local::PassedEndpoint,
    stop: Arc<std::sync::atomic::AtomicBool>,
) {
    crate::people_windows::serve_channel(config, service, endpoint, stop);
}

/// Where the service manager makes the channel's socket on this platform; in container mode (no
/// service manager) the service makes its own, in its state folder.
#[cfg(unix)]
fn endpoint(config: &Path, policy: &Policy) -> PathBuf {
    if policy.local_admin == kyubi_security::people::LocalAdmin::ServiceAccount {
        container_socket(config)
    } else {
        PathBuf::from(kyubi_security::local::unix::ENDPOINT)
    }
}

#[cfg(unix)]
fn container_socket(config: &Path) -> PathBuf {
    kyubi_collector::state::dir(config)
        .join("local")
        .join("people.sock")
}

fn reply_over_channel(config: &Path, policy: &Policy, request: &Request) -> anyhow::Result<Reply> {
    let bytes = serde_json::to_vec(request)?;
    let deadline = std::time::Duration::from_millis(policy.deadline_ms);
    #[cfg(unix)]
    let answer = {
        kyubi_security::local::unix::call(
            &endpoint(config, policy),
            kyubi_security::local::unix::Expect {
                uid: kyubi_security::local::unix::server_uid(
                    policy.local_admin,
                    &kyubi_collector::state::dir(config),
                ),
                owner_checks: policy.local_admin == kyubi_security::people::LocalAdmin::Root,
            },
            &bytes,
            policy.frame_bytes,
            deadline,
        )
    };
    #[cfg(windows)]
    let answer = crate::people_windows::call(config, &bytes, policy.frame_bytes, deadline);
    let answer = answer.map_err(|e| anyhow!("{e}"))?;
    serde_json::from_slice(&answer).context("the service's reply is not one this command knows")
}

/// The account the service runs as: on Linux and macOS the owner of the state folder (the
/// installers make it the service's), on Windows the service's virtual account.
fn service_account(state: &Path) -> anyhow::Result<String> {
    #[cfg(unix)]
    {
        let owner = kyubi_security::local::unix::owner_of(state)
            .ok_or_else(|| anyhow!("cannot examine the state folder {}", state.display()))?;
        Ok(kyubi_security::local::unix::account_name(owner))
    }
    #[cfg(windows)]
    {
        let _ = state;
        Ok(kyubi_security::local::windows::SERVICE_ACCOUNT.to_owned())
    }
}

/// Run `kyubi people`.
pub(crate) fn run(context: &kyubi_base::role::Context, command: Command) -> anyhow::Result<()> {
    let Command::People(command) = command;
    let config = &context.config;
    let policy = policy(config)?;
    let request = match &command {
        PeopleCommand::List => Request::List {},
        PeopleCommand::Reset { name, drop_keys } => Request::Reset {
            name: name.clone(),
            drop_keys: *drop_keys,
        },
        PeopleCommand::Disable { name } => Request::Disable { name: name.clone() },
        PeopleCommand::Enable { name } => Request::Enable { name: name.clone() },
    };
    let state = kyubi_collector::state::dir(config);
    let reply = if kyubi_people_service::offline::service_holds_store(&state) {
        // The service runs: its channel, and if the channel refuses, say why. Never the files.
        reply_over_channel(config, &policy, &request)?
    } else {
        offline(context, &policy, &state, &request)?
    };
    print_reply(config, &reply)
}

fn offline(
    context: &kyubi_base::role::Context,
    policy: &Policy,
    state: &Path,
    request: &Request,
) -> anyhow::Result<Reply> {
    let account = service_account(state)?;
    let who = || kyubi_security::local::local_admin(policy.local_admin, state);
    let open_log = |account: &kyubi_fs::Account, held: kyubi_fs::HeldDir| {
        open_offline_log(&context.config, &context.owners, account, held)
    };
    let offline = kyubi_people_service::offline::Offline {
        dir: state,
        policy: *policy,
        account: &account,
        identity: &who,
        log: Path::new(ACCESS_LOG),
        open_log: &open_log,
    };
    offline.run(request, wall_ms()).map_err(|e| anyhow!("{e}"))
}

/// The address a person opens: the site's name when it has one, else this computer's own.
fn base(config: &Path) -> String {
    if let Some(site) = crate::front_door::approvals::site_name(config) {
        return site.origin;
    }
    match crate::front_door::door_settings(config) {
        Ok(Some(door)) => format!("http://{}", crate::first_run::local(door.bind)),
        _ => "http://127.0.0.1:9470".to_owned(),
    }
}

fn hhmm(ms: i64) -> String {
    let minutes = ms.div_euclid(60_000).rem_euclid(1440);
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

fn print_reply(config: &Path, reply: &Reply) -> anyhow::Result<()> {
    match reply {
        Reply::List { rows, held, weaker } => {
            println!(
                "{:<24} {:<12} {:<9} {:<9} {:<9} Last sign-in",
                "Name", "Role", "Enabled", "Password", "Passkeys"
            );
            for ListRow {
                row,
                last_sign_in_ms,
            } in rows
            {
                println!(
                    "{:<24} {:<12} {:<9} {:<9} {:<9} {}",
                    row.name,
                    row.role,
                    if row.enabled { "yes" } else { "disabled" },
                    if row.password_set {
                        "set"
                    } else if row.link_waiting {
                        "link sent"
                    } else {
                        "none"
                    },
                    row.passkeys,
                    last_sign_in_ms
                        .map_or_else(|| "-".to_owned(), |ms| format!("{} UTC", hhmm(ms))),
                );
            }
            if *held {
                println!(
                    "\nThe people file changed outside Kyubi: password sign-in is held until a `kyubi people reset|enable|disable` seals it again."
                );
            }
            if *weaker {
                println!(
                    "\nlocal_admin = service-account: the service's own account may use this command (weaker)."
                );
            }
            Ok(())
        }
        Reply::Reset {
            name,
            code,
            expires_at_ms,
            keys_dropped,
            record,
        } => {
            let base = base(config);
            println!(
                "Reset for {name}. Open this link on the person's own computer, once, before {} UTC:",
                hhmm(*expires_at_ms)
            );
            println!("  {base}/#/set-password/{code}");
            println!("Or open {base}/#/set-password and type: {code}");
            if *keys_dropped > 0 {
                println!("{keys_dropped} sign-in passkeys removed.");
            }
            println!("Sealed as access record {record}.");
            Ok(())
        }
        Reply::Done { name, record } => {
            println!("Done for {name}. Sealed as access record {record}.");
            Ok(())
        }
        Reply::Refused(Refusal { message, .. }) => Err(anyhow!("{message}")),
    }
}
