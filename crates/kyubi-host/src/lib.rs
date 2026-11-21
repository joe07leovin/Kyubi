//! The host around the `kyubi` program: running under the platform's service manager
//! (`kyubi service`, one [`service::ServiceManager`] per manager, chosen by the program) and
//! updating itself from a signed release (`kyubi update`). It knows no role and no part of the
//! base: the program calls it before the base starts.

pub mod service;
pub mod update;
