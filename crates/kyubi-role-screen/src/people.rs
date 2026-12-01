//! `kyubi people`: glue only. clap for the command, the access log as the people service's
//! `Seal` port, and printing. The logic is in kyubi-security (the store, the local channel) and
//! kyubi-people-service (the service, the offline path).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{Context as _, anyhow};
use kyubi_core::{LogId, LogStore as _, Record};
use kyubi_people_service::protocol::{ListRow, Refusal, Reply, Request};
use kyubi_people_service::seal::{Seal, SealError};
use kyubi_security::people::{PeopleChange, Policy};
use kyubi_wal::{LogMode, Sealing, WalConfig, WalReader, WalWriter};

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

fn access_dir(config: &Path) -> PathBuf {
    kyubi_collector::state::dir(config).join("access-log")
}

fn log_config(
    config: &Path,
    owners: &kyubi_core::KindOwners,
    storage: Option<Arc<dyn kyubi_wal::Storage>>,
) -> anyhow::Result<WalConfig> {
    let edge = kyubi_collector::workspace::load(config)?.edge_id(None)?;
    let mut builder = kyubi_collector::at_rest::chosen(
        WalConfig::builder(
            access_dir(config),
            LogId::access(edge),
            LogMode::Sealing,
            Arc::new(kyubi_collector::log_view::NoAlarms),
        )
        .owners(owners.clone()),
    );
    if let Some(storage) = storage {
        builder = builder.storage(storage);
    }
    builder.build().map_err(|e| anyhow!("{e}"))
}

/// The newest people record in the access log, if any.
pub(crate) fn last_people_change(
    config: &Path,
    owners: &kyubi_core::KindOwners,
) -> Result<Option<PeopleChange>, SealError> {
    let dir = access_dir(config);
    if !dir.exists() {
        return Ok(None);
    }
    let fail = |e: &dyn std::fmt::Display| SealError(e.to_string());
    let reader = WalReader::open_detached(log_config(config, owners, None).map_err(|e| fail(&e))?)
        .map_err(|e| fail(&e))?;
    let mut last = None;
    reader
        .visit_since_blocking(None, |row| {
            if let Some(Ok(change)) = row.open::<PeopleChange>() {
                last = Some(change);
            }
            true
        })
        .map_err(|e| fail(&e))?;
    Ok(last)
}

/// The running service's seal: records go through the access log's own thread (the one writer
/// of that log while the service runs).
pub(crate) struct PortsSeal {
    pub(crate) ports: Arc<crate::front_door::Ports>,
    pub(crate) config: PathBuf,
    pub(crate) owners: kyubi_core::KindOwners,
}

impl Seal for PortsSeal {
    fn seal(&self, change: &PeopleChange) -> Result<u64, SealError> {
        self.ports
            .seal_people(change)
            .ok_or_else(|| SealError("the access log refused the record".into()))
    }
    fn last(&self) -> Result<Option<PeopleChange>, SealError> {
        last_people_change(&self.config, &self.owners)
    }
}

/// The offline seal: the command opens the access log itself (the service is stopped). Every
/// file the log makes is given to the service account as it is made.
pub(crate) struct OfflineSeal {
    config: PathBuf,
    owners: kyubi_core::KindOwners,
    runtime: tokio::runtime::Runtime,
    writer: Mutex<Option<WalWriter<Sealing>>>,
}

impl OfflineSeal {
    pub(crate) fn open(
        config: &Path,
        owners: &kyubi_core::KindOwners,
        owner: Arc<dyn kyubi_wal::FileOwner>,
    ) -> anyhow::Result<Self> {
        std::fs::create_dir_all(access_dir(config))
            .and_then(|()| owner_of_new(&access_dir(config), &owner))
            .context("cannot make the access log folder")?;
        let storage: Arc<dyn kyubi_wal::Storage> = Arc::new(kyubi_wal::OwnedStorage::new(owner));
        let writer =
            WalWriter::<Sealing>::open_blocking(log_config(config, owners, Some(storage))?)
                .map_err(|e| anyhow!("cannot open the access log: {e}"))?;
        Ok(Self {
            config: config.to_owned(),
            owners: owners.clone(),
            runtime: tokio::runtime::Builder::new_current_thread()
                .build()
                .context("cannot start the access log's runtime")?,
            writer: Mutex::new(Some(writer)),
        })
    }

    pub(crate) fn files(&self) -> Vec<PathBuf> {
        let mut found = Vec::new();
        let mut pending = vec![access_dir(&self.config)];
        while let Some(dir) = pending.pop() {
            found.push(dir.clone());
            for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    pending.push(path);
                } else {
                    found.push(path);
                }
            }
        }
        found
    }

    pub(crate) fn close(&self) {
        if let Some(writer) = self.writer.lock().ok().and_then(|mut w| w.take()) {
            let _ = self.runtime.block_on(writer.close());
        }
    }
}

/// A folder made before the log opened is given to the account too.
fn owner_of_new(dir: &Path, owner: &Arc<dyn kyubi_wal::FileOwner>) -> std::io::Result<()> {
    owner.own(dir)
}

impl Seal for OfflineSeal {
    fn seal(&self, change: &PeopleChange) -> Result<u64, SealError> {
        let record = Record::of(change).map_err(|e| SealError(e.to_string()))?;
        let mut writer = self
            .writer
            .lock()
            .map_err(|_| SealError("poisoned".into()))?;
        let writer = writer
            .as_mut()
            .ok_or_else(|| SealError("the access log is closed".into()))?;
        let rows = self
            .runtime
            .block_on(writer.append(vec![record]))
            .map_err(|e| SealError(e.to_string()))?;
        rows.last()
            .map(|r| r.id().get())
            .ok_or_else(|| SealError("nothing was sealed".into()))
    }
    fn last(&self) -> Result<Option<PeopleChange>, SealError> {
        last_people_change(&self.config, &self.owners)
    }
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
    owners: kyubi_core::KindOwners,
    first_run: Arc<kyubi_security::first_run::FirstRun>,
    admin_role: &str,
    stop: Arc<std::sync::atomic::AtomicBool>,
) -> anyhow::Result<Arc<kyubi_people_service::PeopleService>> {
    let policy = policy(config)?;
    let service = kyubi_people_service::PeopleService::start(
        kyubi_people_service::Setup {
            dir: kyubi_collector::state::dir(config),
            policy,
            seal: Arc::new(PortsSeal {
                ports,
                config: config.to_owned(),
                owners,
            }),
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
    serve_channel(config, &service, stop);
    Ok(service)
}

#[cfg(unix)]
fn serve_channel(
    config: &Path,
    service: &Arc<kyubi_people_service::PeopleService>,
    stop: Arc<std::sync::atomic::AtomicBool>,
) {
    use kyubi_security::local::unix as channel;
    // Same-account processes (a package) must not read or write this process's memory.
    if let Err(e) = channel::harden_process() {
        tracing::warn!("the service could not close its memory to its own account: {e}");
    }
    let container =
        service.policy().local_admin == kyubi_security::people::LocalAdmin::ServiceAccount;
    let passed = match channel::listener_from_service_manager() {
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
    stop: Arc<std::sync::atomic::AtomicBool>,
) {
    crate::people_windows::serve_channel(config, service, stop);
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

/// The uid the client requires of the server: root, or in container mode the account that owns
/// the state folder (the service's).
#[cfg(unix)]
fn server_uid(config: &Path, policy: &Policy) -> u32 {
    use std::os::unix::fs::MetadataExt as _;
    if policy.local_admin == kyubi_security::people::LocalAdmin::ServiceAccount {
        std::fs::metadata(kyubi_collector::state::dir(config)).map_or(u32::MAX, |m| m.uid())
    } else {
        0
    }
}

fn reply_over_channel(config: &Path, policy: &Policy, request: &Request) -> anyhow::Result<Reply> {
    let bytes = serde_json::to_vec(request)?;
    let deadline = std::time::Duration::from_millis(policy.deadline_ms);
    #[cfg(unix)]
    let answer = {
        kyubi_security::local::unix::call(
            &endpoint(config, policy),
            kyubi_security::local::unix::Expect {
                uid: server_uid(config, policy),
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

#[cfg(unix)]
fn identity(
    policy: Policy,
    state: &Path,
) -> impl Fn() -> Result<kyubi_security::local::Peer, kyubi_security::local::ChannelError> {
    use std::os::unix::fs::MetadataExt as _;
    let service_uid = std::fs::metadata(state).map_or(u32::MAX, |m| m.uid());
    move || {
        use kyubi_security::local::unix as channel;
        let uid = channel::own_uid();
        let allowed = uid == 0
            || (policy.local_admin == kyubi_security::people::LocalAdmin::ServiceAccount
                && uid == service_uid);
        if !allowed {
            return Err(kyubi_security::local::ChannelError::NotAllowed);
        }
        Ok(kyubi_security::local::Peer {
            os_id: uid.to_string(),
            os_account: channel::account_name(uid),
        })
    }
}

#[cfg(windows)]
fn identity(
    _: Policy,
    _: &Path,
) -> impl Fn() -> Result<kyubi_security::local::Peer, kyubi_security::local::ChannelError> {
    crate::people_windows::identity
}

/// The account the service runs as: on Linux and macOS the owner of the state folder (the
/// installers make it the service's), on Windows the service's virtual account.
fn service_account(state: &Path) -> anyhow::Result<String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let owner = std::fs::metadata(state)
            .with_context(|| format!("cannot examine the state folder {}", state.display()))?
            .uid();
        Ok(kyubi_security::local::unix::account_name(owner))
    }
    #[cfg(windows)]
    {
        let _ = state;
        // crates/kyubi-host/service.toml [service] account.
        Ok(r"NT SERVICE\kyubi".to_owned())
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
    let owner: Arc<dyn kyubi_wal::FileOwner> = Arc::new(
        kyubi_people_service::owner::ServiceAccountOwner::named(&account)
            .with_context(|| format!("the service account {account:?} cannot be resolved"))?,
    );
    let seal = OfflineSeal::open(&context.config, &context.owners, owner)?;
    let who = identity(*policy, state);
    let files = || seal.files();
    let offline = kyubi_people_service::offline::Offline {
        dir: state,
        policy: *policy,
        seal: &seal,
        account: &account,
        identity: &who,
        log_files: &files,
    };
    let reply = offline.run(request, wall_ms());
    seal.close();
    reply.map_err(|e| anyhow!("{e}"))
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
