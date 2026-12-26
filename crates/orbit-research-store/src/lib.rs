//! Canonical corpus and request-log persistence. No transports or runtime.

pub mod corpus;
pub mod delivery;
pub mod edit;
mod git;
mod record;
pub mod request_log;
mod request_log_layout;
mod validation;
pub mod workspace;
pub mod worktree;
pub mod writer;

pub use orbit_research_common::{Error, Result};
pub use record::initial_status;

#[cfg(test)]
mod tests;
