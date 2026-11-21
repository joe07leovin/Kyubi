//! `kyubi update`: Kyubi updates itself from a signed release (tasks/lanes/self-update.md).
//! A release is checked (kyubi-security::release), staged beside the running version, switched
//! to on trial, and kept only once its own probe answers healthy in time; otherwise Kyubi
//! switches back by itself and raises one alarm. Only the program folder is ever written: the
//! data folder is not touched.

// The command that drives these (step 3 of the lane) comes next; until then only the tests do.
#[allow(dead_code)]
mod places;

#[cfg(test)]
mod tests;
