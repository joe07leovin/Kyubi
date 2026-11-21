//! Protocol-neutral onboarding actions. Storage and execution enter through ports.
pub mod sources;
use kyubi_adapter_contract::adapter::{InstalledAdapter, PackageRepository, PackageReview};

struct Pending {
    source: String,
    proposal: PackageReview,
}

/// One bounded package-review session, independent of HTTP, UI and plugin language.
/// Installation is code trust only; it never authorizes a device connection or write.
pub struct PackageManager {
    repository: Box<dyn PackageRepository>,
    pending: Option<Pending>,
    completed: Option<(String, InstalledAdapter)>,
}

impl PackageManager {
    /// Inject the managed storage port; construction performs no I/O.
    pub fn new(repository: Box<dyn PackageRepository>) -> Self {
        Self {
            repository,
            pending: None,
            completed: None,
        }
    }

    /// Read verified installations. A storage failure is never an empty-list fallback.
    pub fn installed(&self) -> Result<Vec<InstalledAdapter>, String> {
        self.repository
            .installed()
            .map_err(|error| error.to_string())
    }

    /// Capture one exact package; a new attempt invalidates any older review first.
    pub fn review(&mut self, source: &str) -> Result<PackageReview, String> {
        self.pending = None;
        self.completed = None;
        let proposal = self
            .repository
            .review(source)
            .map_err(|error| error.to_string())?;
        self.pending = Some(Pending {
            source: source.into(),
            proposal: proposal.clone(),
        });
        Ok(proposal)
    }

    /// Discard review intent without changing installed code or caller configuration.
    pub fn cancel(&mut self) {
        self.pending = None;
        self.completed = None;
    }

    /// Install only the displayed digest and explicit local-code trust decision.
    /// Duplicate delivery of the last successful action returns its existing receipt.
    /// Failed/ambiguous storage results remain visible and never trigger an automatic retry.
    pub fn install(&mut self, review: &str, trust_code: bool) -> Result<InstalledAdapter, String> {
        if !trust_code {
            return Err(
                "Explicitly approve trusting this adapter's local code before installing".into(),
            );
        }
        if let Some((digest, receipt)) = &self.completed
            && digest == review
        {
            return self
                .repository
                .installed()
                .map_err(|error| error.to_string())?
                .into_iter()
                .find(|p| p.digest == receipt.digest)
                .ok_or_else(|| "The prior installation is no longer present; review again".into());
        }
        let pending = self
            .pending
            .as_ref()
            .ok_or("Review a package before installing")?;
        if pending.proposal.review != review {
            return Err("This review is no longer selected; review the package again".into());
        }
        let receipt = self
            .repository
            .install(&pending.source, review)
            .map_err(|error| error.to_string())?;
        self.pending = None;
        self.completed = Some((review.into(), receipt.clone()));
        Ok(receipt)
    }
}
