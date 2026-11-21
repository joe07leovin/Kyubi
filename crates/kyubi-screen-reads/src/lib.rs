//! Read sides for the screens, each a [`kyubi_profiler::read::Feed`] the shared follower feeds
//! in seal order. Nothing here reads files or clocks: the caller follows the log and passes the
//! time a view is asked at.
pub mod flows;
pub mod kept;

pub use flows::{FlowSettings, Flows, SourceFlow};
pub use kept::{Account, Check, Kept, KindCount};
