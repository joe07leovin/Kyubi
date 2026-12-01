//! The `kyubi` program: the base and the roles this build carries.
//!
//! This is the one place a role is chosen: each optional role is a cargo feature named as in
//! profiles.toml, and build.rs names the profile the enabled features make. `kyubi service` is
//! the service host (src/service.rs), in every profile.

mod install;

fn main() -> std::process::ExitCode {
    let args: Vec<std::ffi::OsString> = std::env::args_os().collect();
    if kyubi_host::service::requested(&args) {
        return kyubi_host::service::main(args, &service_manager());
    }
    if kyubi_host::update::requested(&args) {
        return kyubi_host::update::main(args);
    }
    // A confined child of this program opening an untrusted workbook: before anything else.
    #[cfg(feature = "workbook")]
    if let Some(code) = kyubi_role_workbook::confined_child(&args) {
        return std::process::ExitCode::from(u8::try_from(code).unwrap_or(1));
    }
    // A confined child reading an untrusted document (a workbook, a PLC program export).
    #[cfg(feature = "screen")]
    if let Some(code) = kyubi_role_screen::confined_child(&args) {
        return std::process::ExitCode::from(u8::try_from(code).unwrap_or(1));
    }
    // Before any thread or child: the local channel's endpoint the service manager passed is
    // taken close-on-exec / not inheritable (whatever the roles and settings), and the process
    // closes its memory to its own account.
    let started = kyubi_security::local::adopt_at_start();
    if let Err(e) = &started.hardened {
        eprintln!("kyubi: the process could not close its memory to its own account: {e}");
    }
    // The screen role serves the channel; without it the endpoint is closed here.
    #[cfg(feature = "screen")]
    let screen = kyubi_role_screen::Screen::serving(started.endpoint);
    #[cfg(not(feature = "screen"))]
    drop(started);
    let roles: Vec<Box<dyn kyubi_base::role::Role>> = vec![
        #[cfg(feature = "central")]
        Box::new(kyubi_role_central::Central),
        #[cfg(feature = "screen")]
        Box::new(screen),
        #[cfg(feature = "exports")]
        Box::new(kyubi_role_exports::Exports),
        #[cfg(feature = "terminal")]
        Box::new(kyubi_role_terminal::TerminalScreen),
        #[cfg(feature = "workbook")]
        Box::new(kyubi_role_workbook::Workbook),
        #[cfg(feature = "rules")]
        Box::new(kyubi_role_rules::Rules),
        #[cfg(feature = "deploy")]
        Box::new(kyubi_role_deploy::Deploy),
        #[cfg(feature = "generate")]
        Box::new(kyubi_role_generate::Generate),
    ];
    // The role this box was installed as: only that profile's roles register.
    let installed = match install::profile() {
        Ok(installed) => installed,
        Err(e) => {
            eprintln!("kyubi: {e:#}");
            return std::process::ExitCode::FAILURE;
        }
    };
    kyubi_base::main(kyubi_base::role::Program {
        roles,
        profiles: include_str!("../profiles.toml"),
        profile: env!("KYUBI_PROFILE"),
        // The one place the owners of record kinds are named; every log reader gets these.
        owners: std::sync::Arc::new(
            kyubi_business::owners()
                .into_iter()
                .chain(kyubi_command_contract::owners())
                .chain(kyubi_rules_contract::owners())
                .chain(kyubi_health::record::owners())
                .chain(kyubi_formula::owners())
                .chain(kyubi_context_contract::owners())
                .chain(kyubi_context::owners())
                .chain(kyubi_security::owners())
                .chain(kyubi_history_contract::owners())
                .chain(kyubi_adapter_contract::owners())
                .chain(kyubi_observation_contract::owners())
                .collect(),
        ),
        installed,
        clock: kyubi_collector::engine_ports::system_clock(),
        logs: kyubi_collector::engine_ports::disk(),
    })
}

/// This platform's service manager: the one place it is chosen.
#[cfg(windows)]
fn service_manager() -> kyubi_host::service::WindowsService {
    kyubi_host::service::WindowsService
}

/// This platform's service manager: the one place it is chosen.
#[cfg(target_os = "macos")]
fn service_manager() -> kyubi_host::service::Launchd {
    kyubi_host::service::Launchd::system()
}

/// This platform's service manager: the one place it is chosen.
#[cfg(not(any(windows, target_os = "macos")))]
fn service_manager() -> kyubi_host::service::Systemd {
    kyubi_host::service::Systemd
}
