//! The first run of a box whose role carries the screen. The SERVICE makes the one-time code
//! when it starts and no admin exists yet: under its own account, in its own state folder, so
//! the state is always readable by the one that serves the wizard. It leaves the code in
//! `first-run-code.txt` beside the state (the folder's permissions: administrators, the system
//! and the service's account), where the installers read it for their last page or output.
//!
//! `kyubi first-run prepare` writes the front door settings for the wizard (front-door.toml
//! beside the configuration, only when there is none); `kyubi first-run start` prepares and
//! prints the waiting code, or makes one when no service has.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Context as _;
use kyubi_security::first_run::{FirstRun, FirstRunError, Step};
use kyubi_security::keys::StoreKeys;

/// The role the first admin gets in the shipped front door settings.
const ADMIN_ROLE: &str = "operator";

/// The file beside the first-run state where the code waits for the installers.
pub(crate) const CODE_FILE: &str = "first-run-code.txt";

/// The line before the code in what is printed and in [`CODE_FILE`].
const CODE_LINE: &str = "One-time code: ";

// The commands it adds (a plain comment: clap would make a doc comment the parent's help).
#[derive(Debug, clap::Subcommand)]
pub(crate) enum Command {
    /// The first run of this box: the browser set-up's one-time code.
    #[command(name = "first-run", subcommand)]
    FirstRun(FirstRunCommand),
}

#[derive(Debug, clap::Subcommand)]
pub(crate) enum FirstRunCommand {
    /// Open the front door for the browser set-up (when it has no settings yet); the service
    /// makes the one-time code when it starts.
    Prepare,
    /// Prepare, then print the one-time code the service left; with none waiting, make a new
    /// one (an earlier code stops working).
    Start,
    /// The schema packs the set-up Form offers (the configured folder, else the ones shipped
    /// beside the program); fails when there is none, as the Form cannot go on without one.
    Schemas,
    /// Wait until the service's front door answers, then print `open` while the browser set-up
    /// is still to be done or `finished` once it is; asked over HTTP on this computer, no state
    /// or secret is read. Fails when nothing answers in time.
    Wait {
        /// How long to wait for the service, in seconds.
        #[arg(long)]
        seconds: u64,
    },
    /// Give this site its name: the host name security keys sign for. Makes the site's own
    /// certificate authority (once, offline), the front door's certificate for the name and turns
    /// the front door to https on it. Run after the browser set-up, then restart Kyubi.
    #[command(name = "site-name")]
    SiteName {
        /// The host name (never an IP address), such as kyubi.plant.example.
        hostname: String,
    },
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
        "# The web front door, written by `kyubi first-run prepare`: this computer only, sign-in\n\
         # with the admin's password. Edit to add people or tokens; it is never replaced.\n{}",
        toml::to_string(&settings)?
    ))
}

/// What the person reads: where to go and the code.
fn code_text(bind: SocketAddr, code: &str) -> String {
    let newline = if cfg!(windows) { "\r\n" } else { "\n" };
    format!(
        "Finish set-up in a browser on this computer:{newline}  http://{bind}/#/first-run{newline}{CODE_LINE}{code}{newline}"
    )
}

fn state_unavailable(config: &Path, e: FirstRunError) -> anyhow::Error {
    let state = kyubi_collector::state::dir(config).join("first-run.json");
    match e {
        FirstRunError::Unavailable => anyhow::anyhow!(
            "the set-up state {} cannot be read or written by this account",
            state.display()
        ),
        e => anyhow::anyhow!("{e}"),
    }
}

/// Leave `text` in the code file: written whole or not at all, with the state folder's
/// permissions (and only its owner's on Unix).
fn write_code_file(config: &Path, text: &str) -> anyhow::Result<()> {
    let path = kyubi_collector::state::dir(config).join(CODE_FILE);
    kyubi_fs::save_private(&path, text.as_bytes())
        .and_then(|()| hand_to_folder(&path))
        .with_context(|| format!("cannot write {}", path.display()))?;
    Ok(())
}

/// A first-run file made by another account than the state folder's owner (an administrator
/// at a prompt, an installer as root) is given back to the folder's owner, or the service
/// could not read it. Unix: the folder's owner; Windows: the folder's permissions again
/// (administrators, the system, the service's account), never anyone else.
#[cfg(unix)]
fn hand_to_folder(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::MetadataExt as _;
    let folder = std::fs::metadata(path.parent().unwrap_or(Path::new(".")))?;
    let file = std::fs::metadata(path)?;
    if file.uid() == folder.uid() {
        return Ok(());
    }
    std::os::unix::fs::chown(path, Some(folder.uid()), Some(folder.gid()))
}

#[cfg(windows)]
fn hand_to_folder(path: &Path) -> std::io::Result<()> {
    let system = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let status = std::process::Command::new(Path::new(&system).join(r"System32\icacls.exe"))
        .arg(path)
        .arg("/reset")
        .arg("/Q")
        .stdout(std::process::Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "icacls /reset ended with {status}"
        )))
    }
}

#[cfg(not(any(unix, windows)))]
fn hand_to_folder(_: &Path) -> std::io::Result<()> {
    Ok(())
}

/// On service start, with the wizard on: a box still waiting for its first admin gets a code,
/// made by the service under its own account, unless one is waiting and already written down.
/// Returns whether a code is waiting for the person.
///
/// # Errors
/// The state cannot be read or written by the service's account, or the code file not written.
pub(crate) fn offer_code(config: &Path, run: &FirstRun, bind: SocketAddr) -> anyhow::Result<bool> {
    let now = kyubi_collector::log_view::now().get();
    let file = kyubi_collector::state::dir(config).join(CODE_FILE);
    match run.step().map_err(|e| state_unavailable(config, e))? {
        Step::Admin => {
            let written = std::fs::read_to_string(&file).is_ok_and(|t| t.contains(CODE_LINE));
            if !(written
                && run
                    .code_waiting(now)
                    .map_err(|e| state_unavailable(config, e))?)
            {
                let code = run
                    .new_code(now)
                    .map_err(|e| state_unavailable(config, e))?;
                write_code_file(config, &code_text(bind, &code))?;
            }
            Ok(true)
        }
        Step::Recovery | Step::Done => {
            write_code_file(
                config,
                &format!("Set-up is past its one-time code: sign in at http://{bind}/\n"),
            )?;
            Ok(false)
        }
    }
}

/// Print the schema packs the Form offers, one per line; none is an error that says where.
fn schemas(config: &Path) -> anyhow::Result<()> {
    let channels = kyubi_collector::workspace::load(config)?;
    let Some(directory) = channels.context_choice(config).directory else {
        anyhow::bail!(
            "no schema folder: none is configured ([context] directory) and no context/schema is shipped beside the program"
        );
    };
    let limit = kyubi_collector::settings::bootstrap()
        .runtime
        .runtime_input_max_bytes;
    let catalog = kyubi_context::schema_pack::Catalog::load(&directory, limit)
        .with_context(|| format!("cannot read the schema packs in {}", directory.display()))?;
    let ids = catalog.selectable();
    anyhow::ensure!(
        !ids.is_empty(),
        "no schema pack in {}: the set-up Form cannot go on without one",
        directory.display()
    );
    println!("Schema packs in {}:", directory.display());
    for id in ids {
        println!("  {id}");
    }
    Ok(())
}

/// Write the front door settings for the wizard when there are none; its address.
fn prepare(config: &Path) -> anyhow::Result<SocketAddr> {
    let door = door_file(config);
    if !door.exists() {
        kyubi_collector::files::save(&door, wizard_settings()?.as_bytes())?;
        hand_to_folder(&door).with_context(|| format!("cannot hand over {}", door.display()))?;
        println!("Front door settings written: {}", door.display());
    }
    match crate::front_door::door_settings(config)? {
        Some(s) if s.admin_role.is_some() => Ok(s.bind),
        _ => anyhow::bail!(
            "{} does not open the browser set-up: it needs enabled = true and admin_role",
            door.display()
        ),
    }
}

/// Wait for the front door named beside `config` to answer `GET /v1/first-run`; print what it
/// says (`open` or `finished`).
fn wait(config: &Path, seconds: u64) -> anyhow::Result<()> {
    let Some(door) = crate::front_door::door_settings(config)? else {
        anyhow::bail!("{} names no front door", door_file(config).display());
    };
    let bind = local(door.bind);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(seconds);
    loop {
        if let Some(answer) = ask(bind) {
            println!("{answer}");
            return Ok(());
        }
        anyhow::ensure!(
            std::time::Instant::now() < deadline,
            "Kyubi did not answer at http://{bind} within {seconds} s; see its log"
        );
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
}

/// A front door bound to every address is asked on this computer's loopback.
fn local(bind: SocketAddr) -> SocketAddr {
    if bind.ip().is_unspecified() {
        let ip: std::net::IpAddr = if bind.is_ipv4() {
            std::net::Ipv4Addr::LOCALHOST.into()
        } else {
            std::net::Ipv6Addr::LOCALHOST.into()
        };
        SocketAddr::new(ip, bind.port())
    } else {
        bind
    }
}

/// `open` or `finished` from the front door's `GET /v1/first-run`; none while nothing answers
/// or it answers anything else.
fn ask(bind: SocketAddr) -> Option<&'static str> {
    use std::io::{Read as _, Write as _};
    let wait = std::time::Duration::from_secs(2);
    let mut stream = std::net::TcpStream::connect_timeout(&bind, wait).ok()?;
    stream.set_read_timeout(Some(wait)).ok()?;
    stream.set_write_timeout(Some(wait)).ok()?;
    // One write: `write!` on a socket sends each piece as it formats, and a peer may read the
    // request before all of it arrived.
    let request =
        format!("GET /v1/first-run HTTP/1.1\r\nHost: {bind}\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).ok()?;
    // "HTTP/1.1 200": the status is the three bytes after the version and a space.
    let mut head = [0_u8; 12];
    stream.read_exact(&mut head).ok()?;
    match head.get(9..12)? {
        b"200" => Some("open"),
        b"410" => Some("finished"),
        _ => None,
    }
}

pub(crate) fn run(context: &kyubi_base::role::Context, command: Command) -> anyhow::Result<()> {
    let Command::FirstRun(command) = command;
    let config = &context.config;
    if matches!(command, FirstRunCommand::Schemas) {
        return schemas(config);
    }
    if let FirstRunCommand::Wait { seconds } = command {
        return wait(config, seconds);
    }
    if let FirstRunCommand::SiteName { hostname } = &command {
        let made = crate::site_name::name_site(config, hostname)?;
        print!("{}", crate::site_name::said(&made));
        return Ok(());
    }
    let bind = prepare(config)?;
    if matches!(command, FirstRunCommand::Prepare) {
        return Ok(());
    }
    let wizard = first_run(config);
    let now = kyubi_collector::log_view::now().get();
    let file = kyubi_collector::state::dir(config).join(CODE_FILE);
    // The code the service left, while it still opens the wizard.
    if let Ok(text) = std::fs::read_to_string(&file)
        && text.contains(CODE_LINE)
        && wizard.code_waiting(now).unwrap_or(false)
    {
        print!("{text}");
        return Ok(());
    }
    let code = wizard
        .new_code(now)
        .map_err(|e| state_unavailable(config, e))
        .context("cannot make a one-time code")?;
    // Made by this account: the service's account must still read it.
    let state = kyubi_collector::state::dir(config).join("first-run.json");
    hand_to_folder(&state).with_context(|| format!("cannot hand over {}", state.display()))?;
    let text = code_text(bind, &code);
    write_code_file(config, &text)?;
    print!("{text}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A front door that answers one request with `status`, on a free loopback port.
    fn door(status: &'static str) -> SocketAddr {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            // The whole request head, however it arrives.
            let mut request = Vec::new();
            let mut byte = [0_u8; 1];
            while !request.ends_with(b"\r\n\r\n") {
                assert_eq!(
                    stream.read(&mut byte).unwrap(),
                    1,
                    "the request ended early"
                );
                request.push(byte[0]);
            }
            assert!(request.starts_with(b"GET /v1/first-run HTTP/1.1\r\n"));
            let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Length: 0\r\n\r\n");
        });
        at
    }

    #[test]
    fn wait_reads_open_or_finished_from_the_front_door_and_nothing_else() {
        assert_eq!(ask(door("200 OK")), Some("open"));
        assert_eq!(ask(door("410 Gone")), Some("finished"));
        assert_eq!(ask(door("503 Service Unavailable")), None);
        // Nothing listening: no answer.
        let free = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        assert_eq!(ask(free), None);
        let any: SocketAddr = "0.0.0.0:9470".parse().unwrap();
        assert_eq!(local(any), "127.0.0.1:9470".parse().unwrap());
    }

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
