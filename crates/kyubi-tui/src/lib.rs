//! Terminal UI adapter for mapping review (ADR 0019, step 2).
//!
//! This crate is a thin rendering layer over [`ReviewSession`](kyubi_context::mapping_review::ReviewSession). All review logic
//! lives in `kyubi-core`; this crate only draws, handles keys, and calls the
//! session's methods.
//!

#[cfg(test)]
extern crate self as kyubi_tui;

pub mod app;
pub mod render;
pub mod run;
pub mod theme;

pub use app::App;
pub use run::{run, run_with_context};

pub mod connection_setup;
pub mod workspace;
mod workspace_render;

mod workspace_tree;

pub mod bulk_form;

mod bulk_render;

pub mod workspace_inspector;

pub mod operate;

pub mod shell;

mod business_catalog;
pub mod inspect;

mod help;
mod presentation;
mod settings_screen;
