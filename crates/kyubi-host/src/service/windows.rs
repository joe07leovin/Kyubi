//! The Windows service manager side of `kyubi service`.
//!
//! `run` is what the service manager starts. It starts `kyubi run` as a child with a console
//! of its own and no window, copies the child's output into the size-limited log, and on a
//! stop request sends Ctrl+C to that console: the run stops exactly as it does when a person
//! presses Ctrl+C. A run that does not stop within `stop_seconds` is ended hard; a run that
//! ends by itself with a failure is reported to the service manager, which starts it again
//! after the waits in service.toml.

use std::ffi::OsString;
use std::io::{Read, Write};
use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};

use windows_service::service::{
    ServiceAccess, ServiceAction, ServiceActionType, ServiceControl, ServiceControlAccept,
    ServiceErrorControl, ServiceExitCode, ServiceFailureActions, ServiceFailureResetPeriod,
    ServiceInfo, ServiceStartType, ServiceState, ServiceStatus, ServiceType,
};
use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
use windows_service::{define_windows_service, service_dispatcher};

use super::{RotatingLog, Settings};

/// What the service manager's call into `service_main` needs, set before the dispatcher runs.
static PLAN: OnceLock<(Settings, PathBuf, PathBuf)> = OnceLock::new();

/// A console of its own for the child, without a window.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

define_windows_service!(ffi_service_main, service_main);

pub fn install(settings: &Settings, config: &Path, logs: &Path) -> anyhow::Result<()> {
    let manager = ServiceManager::local_computer(
        None::<&str>,
        ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
    )?;
    let words = |items: &[&std::ffi::OsStr]| items.iter().map(OsString::from).collect::<Vec<_>>();
    let info = ServiceInfo {
        name: settings.service.name.clone().into(),
        display_name: settings.service.display_name.clone().into(),
        service_type: ServiceType::OWN_PROCESS,
        start_type: ServiceStartType::AutoStart,
        error_control: ServiceErrorControl::Normal,
        executable_path: std::env::current_exe()?,
        launch_arguments: words(&[
            "service".as_ref(),
            "run".as_ref(),
            "--config".as_ref(),
            config.as_os_str(),
            "--logs".as_ref(),
            logs.as_os_str(),
        ]),
        dependencies: vec![],
        account_name: Some(settings.service.account.clone().into()),
        account_password: None,
    };
    let service = manager.create_service(
        &info,
        // START is required too: Windows refuses failure actions that restart the service
        // (SC_ACTION_RESTART) on a handle without SERVICE_START (Access is denied, os error 5).
        ServiceAccess::CHANGE_CONFIG | ServiceAccess::QUERY_STATUS | ServiceAccess::START,
    )?;
    service.set_description(&settings.service.description)?;
    service.update_failure_actions(ServiceFailureActions {
        reset_period: ServiceFailureResetPeriod::After(Duration::from_secs(
            settings.service.reset_failures_after_seconds,
        )),
        reboot_msg: None,
        command: None,
        actions: Some(
            settings
                .service
                .restart_after_seconds
                .iter()
                .map(|seconds| ServiceAction {
                    action_type: ServiceActionType::Restart,
                    delay: Duration::from_secs(*seconds),
                })
                .collect(),
        ),
    })?;
    // A run that ends with a failure status, not only a crash, is started again.
    service.set_failure_actions_on_non_crash_failures(true)?;
    println!(
        "Service {} installed; it runs {} with {}. Start it with `sc start {}`.",
        settings.service.name,
        info.executable_path.display(),
        config.display(),
        settings.service.name
    );
    Ok(())
}

pub fn uninstall(settings: &Settings) -> anyhow::Result<()> {
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)?;
    let service = manager.open_service(
        &settings.service.name,
        ServiceAccess::QUERY_STATUS | ServiceAccess::STOP | ServiceAccess::DELETE,
    )?;
    if service.query_status()?.current_state != ServiceState::Stopped {
        service.stop()?;
        let deadline = Instant::now() + Duration::from_secs(settings.service.stop_seconds + 5);
        while service.query_status()?.current_state != ServiceState::Stopped {
            anyhow::ensure!(
                Instant::now() < deadline,
                "service {} did not stop within {} s",
                settings.service.name,
                settings.service.stop_seconds
            );
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    service.delete()?;
    println!(
        "Service {} removed. The data, settings and log folders were not touched.",
        settings.service.name
    );
    Ok(())
}

pub fn status(settings: &Settings) -> anyhow::Result<()> {
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)?;
    match manager.open_service(&settings.service.name, ServiceAccess::QUERY_STATUS) {
        Ok(service) => {
            let status = service.query_status()?;
            println!(
                "Service {}: {:?}{}",
                settings.service.name,
                status.current_state,
                status
                    .process_id
                    .map(|pid| format!(", process {pid}"))
                    .unwrap_or_default()
            );
        }
        Err(_) => println!("Service {}: not installed", settings.service.name),
    }
    Ok(())
}

pub fn serve(settings: Settings, config: PathBuf, logs: PathBuf) -> anyhow::Result<()> {
    let name = settings.service.name.clone();
    PLAN.set((settings, config, logs))
        .map_err(|_| anyhow::anyhow!("the service host was started twice"))?;
    service_dispatcher::start(&name, ffi_service_main).map_err(|error| {
        anyhow::anyhow!("{error}: `kyubi service run` is started by the service manager")
    })
}

fn service_main(_arguments: Vec<OsString>) {
    let Some((settings, config, logs)) = PLAN.get() else {
        return;
    };
    // Nothing else can report a failure here: it goes to the log when the log opens.
    if let Err(error) = host(settings, config, logs)
        && let Ok(mut log) = RotatingLog::open(logs, &settings.logs)
    {
        let _ = log.line(&format!("could not run: {error:#}"));
    }
}

fn report(state: ServiceState, exit: u32, wait: Duration) -> ServiceStatus {
    ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: state,
        controls_accepted: if state == ServiceState::Running {
            ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN
        } else {
            ServiceControlAccept::empty()
        },
        exit_code: if exit == 0 {
            ServiceExitCode::Win32(0)
        } else {
            ServiceExitCode::ServiceSpecific(exit)
        },
        checkpoint: 0,
        wait_hint: wait,
        process_id: None,
    }
}

fn host(settings: &Settings, config: &Path, logs: &Path) -> anyhow::Result<()> {
    let (stop_requested, stop) = mpsc::channel();
    let handler = move |control| match control {
        ServiceControl::Stop | ServiceControl::Shutdown => {
            let _ = stop_requested.send(());
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        _ => ServiceControlHandlerResult::NotImplemented,
    };
    let manager = service_control_handler::register(&settings.service.name, handler)?;
    let stop_wait = Duration::from_secs(settings.service.stop_seconds);
    manager.set_service_status(report(ServiceState::StartPending, 0, stop_wait))?;
    let log = Arc::new(Mutex::new(RotatingLog::open(logs, &settings.logs)?));
    let line = |text: &str| {
        if let Ok(mut log) = log.lock() {
            let _ = log.line(text);
        }
    };
    let_children_stop_on_ctrl_c();
    // The version to run: the active one, or the one before a version on trial that did not
    // live to be proven healthy (crate::update); an alarm from that choice goes to the log once.
    let (program, alarm) = crate::update::program_to_start(&crate::update::places()?)?;
    if let Some(alarm) = alarm {
        line(&format!("alarm: {alarm}"));
    }
    // The local channel of `kyubi people`: made here, by the process the service manager
    // started, as the first instance of its name, and handed to the one child. A name some
    // other process already holds is a refusal to start, never a spoof.
    let pipe = match kyubi_security::local::windows::Pipe::create(
        kyubi_security::local::windows::SERVICE_PIPE,
        true,
    ) {
        Ok(pipe) => pipe,
        Err(error) => {
            line(&format!(
                "the local channel {} cannot be made ({error}): another process may hold the name; not starting",
                kyubi_security::local::windows::SERVICE_PIPE
            ));
            manager.set_service_status(report(ServiceState::Stopped, 1, Duration::ZERO))?;
            return Ok(());
        }
    };
    if let Err(error) = kyubi_security::local::windows::harden_process() {
        line(&format!(
            "the host could not close its memory to its own account: {error}"
        ));
    }
    let mut child = match Command::new(&program)
        .arg("run")
        .arg("--config")
        .arg(config)
        .env(
            kyubi_security::local::windows::HANDLE_ENV,
            pipe.handle_text(),
        )
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
    {
        Ok(child) => child,
        Err(error) => {
            line(&format!("could not start `kyubi run`: {error}"));
            manager.set_service_status(report(ServiceState::Stopped, 1, Duration::ZERO))?;
            return Ok(());
        }
    };
    // The child has it; nothing the host starts later can inherit it.
    if let Err(error) = pipe.not_inheritable() {
        line(&format!("the channel's handle stays inheritable: {error}"));
    }
    line(&format!(
        "started `kyubi run --config {}` as process {}",
        config.display(),
        child.id()
    ));
    let copies = [
        child.stdout.take().map(|out| copy(out, log.clone())),
        child.stderr.take().map(|out| copy(out, log.clone())),
    ];
    manager.set_service_status(report(ServiceState::Running, 0, Duration::ZERO))?;
    let exit = loop {
        if let Some(exit) = child.try_wait()? {
            line(&format!("`kyubi run` ended by itself: {exit}"));
            break exit.code().unwrap_or(1);
        }
        if stop.recv_timeout(Duration::from_millis(500)).is_ok() {
            manager.set_service_status(report(ServiceState::StopPending, 0, stop_wait))?;
            line("stop requested: asking the run to stop as Ctrl+C does");
            break stop_child(&mut child, stop_wait, &line)?;
        }
    };
    for copy in copies.into_iter().flatten() {
        let _ = copy.join();
    }
    line(&format!("stopped, exit status {exit}"));
    manager.set_service_status(report(
        ServiceState::Stopped,
        u32::try_from(exit).unwrap_or(1),
        Duration::ZERO,
    ))?;
    Ok(())
}

/// Copy one of the child's output streams into the log until the child closes it.
fn copy(
    mut from: impl Read + Send + 'static,
    log: Arc<Mutex<RotatingLog>>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut buffer = [0_u8; 8192];
        while let Ok(read) = from.read(&mut buffer) {
            if read == 0 {
                break;
            }
            if let Ok(mut log) = log.lock() {
                let _ = log.write_all(&buffer[..read]);
                let _ = log.flush();
            }
        }
    })
}

/// Let the next child stop on Ctrl+C. A process started with Ctrl+C ignored (some shells and
/// launchers do this) passes that on to every child it starts, and such a run would only ever
/// be ended hard at the deadline. Clearing it here, just before each start, makes the child
/// inherit normal Ctrl+C handling whoever started this host.
fn let_children_stop_on_ctrl_c() {
    use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
    // SAFETY: a plain call on this process's own console state with no handler pointer; it only
    // turns the inherited "ignore Ctrl+C" flag off again.
    unsafe {
        SetConsoleCtrlHandler(None, 0);
    }
}

/// Send Ctrl+C to the child's console, wait for it to stop, end it hard after `wait`.
fn stop_child(child: &mut Child, wait: Duration, line: &dyn Fn(&str)) -> anyhow::Result<i32> {
    use windows_sys::Win32::System::Console::{
        AttachConsole, CTRL_C_EVENT, FreeConsole, GenerateConsoleCtrlEvent, SetConsoleCtrlHandler,
    };
    // SAFETY: plain calls on this process's console state; the service has no console of its
    // own, it borrows the child's only to send the event and lets it go again. Ctrl+C is
    // ignored in this process first, so the event stops the run, never the host.
    let sent = unsafe {
        FreeConsole();
        let attached = AttachConsole(child.id()) != 0;
        let sent = attached
            && SetConsoleCtrlHandler(None, 1) != 0
            && GenerateConsoleCtrlEvent(CTRL_C_EVENT, 0) != 0;
        if attached {
            FreeConsole();
        }
        sent
    };
    if !sent {
        line("could not send Ctrl+C to the run; ending it hard");
    }
    let deadline = Instant::now() + wait;
    while sent && Instant::now() < deadline {
        if let Some(exit) = child.try_wait()? {
            return Ok(exit.code().unwrap_or(0));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    line(&format!(
        "the run did not stop within {} s; ending it hard",
        wait.as_secs()
    ));
    child.kill()?;
    Ok(child.wait()?.code().unwrap_or(1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// The unsafe calls: a child on its own hidden console stops by Ctrl+C, well before
    /// the deadline, without being ended hard, and this process (the host) keeps running.
    #[test]
    fn a_run_on_its_own_console_stops_by_ctrl_c_and_the_host_survives() {
        // `ping` stops at Ctrl+C; left alone it would run for a minute. Started the way the
        // host starts `kyubi run`, so it holds whoever started this test (Git Bash starts
        // programs with Ctrl+C ignored).
        let_children_stop_on_ctrl_c();
        let mut child = Command::new("ping")
            .args(["-n", "60", "127.0.0.1"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .unwrap();
        // Give the child time to set up its console and its Ctrl+C handling.
        std::thread::sleep(Duration::from_secs(1));
        let lines = RefCell::new(Vec::new());
        let started = Instant::now();
        stop_child(&mut child, Duration::from_secs(20), &|text| {
            lines.borrow_mut().push(text.to_owned());
        })
        .unwrap();
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "stopped by Ctrl+C, not by the deadline: {:?}",
            lines.borrow()
        );
        assert!(
            lines
                .borrow()
                .iter()
                .all(|line| !line.contains("ending it hard")),
            "{:?}",
            lines.borrow()
        );
        // Still here: the event stopped the child, never this process.
        assert!(child.try_wait().unwrap().is_some());
    }
}
