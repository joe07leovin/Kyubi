//! The screen role: the web front door and its pages, a service `kyubi run` starts beside
//! collection when the settings ask for one. Built on the base's role port, the shared front
//! door and engine API libraries, and the base's own views of the log, mapping and model.

// The composition test target supplies the real host and runs the private suites.
#[cfg(not(test))]
include!("screen.rs");
