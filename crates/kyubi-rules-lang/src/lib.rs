//! Strict rule documents and frozen unit contracts. Runtime starts in piece 1A1.
//! Documents are proposals; this crate cannot activate them or write a log.
pub mod document;
pub mod pack;
pub mod site;

pub mod expression;

mod canonical;
