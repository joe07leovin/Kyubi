//! Reviewed HTTP and process drafting providers. Applications consume the neutral contract;
//! the executable supplies this implementation at composition time.

pub mod http;
pub mod package;
pub mod providers;

#[cfg(test)]
mod tests;
