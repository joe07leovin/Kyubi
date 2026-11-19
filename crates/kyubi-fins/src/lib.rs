//! FINS read-only polling package. Protocol interpretation stays in this crate.
mod codec;
pub mod package;
mod point;
mod profile;
mod settings;
#[cfg(test)]
mod tests;
mod transport;
