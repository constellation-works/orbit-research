//! Assemble application state without starting an execution engine.

use std::path::Path;

use crate::application::acceptance::NoAcceptanceStore;
use crate::runtime::Application;
use crate::{Research, Result};

impl Application {
    /// Open the corpus at `root` with no acceptance store: `assess` finds none until
    /// one is supplied.
    pub fn local(root: &Path) -> Result<Self> {
        Ok(Self {
            corpus: Research::open(root)?,
            acceptance: Box::new(NoAcceptanceStore),
        })
    }
}

/// Create a corpus at `path`, or validate the one already there.
pub fn init_workspace(path: &Path) -> Result<serde_json::Value> {
    orbit_research_store::workspace::init(path)
}

/// Explicitly prepare shared operational state on an existing primary corpus.
pub fn prepare_workspace_operations(path: &Path) -> Result<serde_json::Value> {
    orbit_research_store::request_log::prepare_workspace_operations(path)
}
