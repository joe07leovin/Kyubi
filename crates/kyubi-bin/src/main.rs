//! The `kyubi` program: the base and the roles this build carries.
//!
//! This is the one place a role is chosen: each optional role is a cargo feature named as in
//! profiles.toml, and build.rs names the profile the enabled features make. `kyubi service` is
//! the service host (src/service.rs), in every profile.

mod service;

fn main() -> std::process::ExitCode {
    let args: Vec<std::ffi::OsString> = std::env::args_os().collect();
    if service::requested(&args) {
        return service::main(args);
    }
    let roles: Vec<Box<dyn kyubi_base::role::Role>> = vec![
        #[cfg(feature = "central")]
        Box::new(kyubi_role_central::Central),
        #[cfg(feature = "screen")]
        Box::new(kyubi_role_screen::Screen),
        #[cfg(feature = "exports")]
        Box::new(kyubi_role_exports::Exports),
        #[cfg(feature = "terminal")]
        Box::new(kyubi_role_terminal::TerminalScreen),
        #[cfg(feature = "workbook")]
        Box::new(kyubi_role_workbook::Workbook),
        #[cfg(feature = "rules")]
        Box::new(kyubi_role_rules::Rules),
    ];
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
                .chain(kyubi_context_contract::owners())
                .chain(kyubi_history_contract::owners())
                .chain(kyubi_adapter_contract::owners())
                .collect(),
        ),
    })
}
