//! The first admin, carried once from `first-run.json` into the people store. Data, not
//! configuration: the password hash is carried as it is (no password is ever known here) and the
//! caller id stays `admin.<name>`, so everything keyed by it keeps working.

use super::store::{Password, Person};
use crate::first_run::AdminCredentials;

/// The caller id of a first admin: `admin.` and the name with anything outside letters,
/// digits, `-`, `_` and `.` turned to `_`.
pub fn admin_caller(name: &str) -> String {
    let id: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("admin.{id}")
}

/// The first admin as a person with `role` (the front door settings' admin role).
pub fn carried(admin: AdminCredentials, role: &str) -> Person {
    Person {
        caller: admin_caller(&admin.name),
        name: admin.name,
        role: role.to_owned(),
        enabled: true,
        password: Some(Password::carried(admin.salt, admin.hash, admin.rounds)),
        code: None,
        epoch: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_caller_id_is_what_the_front_door_has_always_made() {
        assert_eq!(admin_caller("Anna Müller"), "admin.Anna_M_ller");
        assert_eq!(admin_caller("a.b-c_d"), "admin.a.b-c_d");
    }
}
