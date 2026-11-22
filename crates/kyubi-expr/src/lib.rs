//! The rules language's bounded evaluator and sample history, shared by the engines that compute
//! over sealed readings (rules, formulas). A library, not an engine: engines depend on it, never
//! on each other.
pub mod evaluate;
pub mod history;
pub mod logic;
