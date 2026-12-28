//! Process-scoped state shared by all application transports.

use orbit_research_store::corpus::Corpus;
use orbit_research_store::delivery::{DeliveryReport, Expected};
use std::path::Path;

use crate::application::acceptance::AcceptanceLookup;
use crate::{Reservation, Result, Snapshot};

/// One corpus and the acceptance lookup its operations use.
pub struct Application {
    pub(crate) corpus: Research,
    pub(crate) acceptance: Box<dyn AcceptanceLookup>,
}

impl Application {
    /// Replace the acceptance lookup `assess` consults.
    pub fn with_acceptance(mut self, lookup: impl AcceptanceLookup + 'static) -> Self {
        self.acceptance = Box::new(lookup);
        self
    }

    /// The sandboxed plugin must use state prepared outside Git metadata.
    pub fn require_prepared_operations(&self) -> Result<()> {
        self.corpus.store.require_prepared_operations()
    }
}

/// The research corpus as the application reads and writes it.
pub struct Research {
    pub(crate) store: Corpus,
}

impl Research {
    /// Open the corpus at `root`.
    pub fn open(root: &Path) -> Result<Self> {
        Ok(Self {
            store: Corpus::open(root)?,
        })
    }

    /// The checkout directory of the corpus.
    pub fn root(&self) -> &Path {
        self.store.root()
    }

    /// Every record in the working tree, uncommitted edits included.
    pub fn snapshot(&self) -> Result<Snapshot> {
        self.store.snapshot()
    }

    /// Records and owner schema read from the checkout's HEAD commit, ignoring
    /// uncommitted working-tree edits. Work plans and links read this view.
    pub fn committed_snapshot(&self) -> Result<Snapshot> {
        self.store.committed_snapshot()
    }

    /// The delivery gate: check one research record in this checkout (a run
    /// worktree or the primary) against the delivery's base. Read-only.
    pub fn validate_delivery(&self, expected: &Expected<'_>) -> Result<DeliveryReport> {
        self.store.validate_delivery(expected)
    }

    /// Validate acceptance against the target README and manifest at one HEAD.
    pub fn validate_committed_delivery(&self, expected: &Expected<'_>) -> Result<DeliveryReport> {
        self.store.validate_committed_delivery(expected)
    }

    /// Create a record under the next free id of `kind` and commit it. Repeating the
    /// request under the same `key` returns the first receipt.
    pub fn reserve(
        &self,
        key: &str,
        kind: &str,
        title: &str,
        body: &str,
        tags: Vec<String>,
        parents: Vec<String>,
    ) -> Result<Reservation> {
        self.store.reserve(key, kind, title, body, tags, parents)
    }

    /// Change a question whose current Git blob is still `blob`, and commit it.
    pub fn revise_question(
        &self,
        id: &str,
        blob: &str,
        title: Option<&str>,
        body: Option<&str>,
        tags: Option<Vec<String>>,
    ) -> Result<Reservation> {
        self.store.revise_question(id, blob, title, body, tags)
    }
}
