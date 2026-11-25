//! The terminal role: draws the screens the base prepares for `open`, `workspace open`,
//! `mapping review`, `names review` and a first `open` with no workspace. It adds no command;
//! without it those commands say which role they need.

use std::sync::Arc;

use anyhow::anyhow;
use kyubi_role_interface::{MappingReview, Role, Terminal, WorkspaceScreens};

/// The terminal role.
#[derive(Debug, Default)]
pub struct TerminalScreen;

impl Role for TerminalScreen {
    fn name(&self) -> &str {
        "terminal"
    }
    fn terminal(&self) -> Option<Arc<dyn Terminal>> {
        Some(Arc::new(Screens))
    }
}

struct Screens;

impl Terminal for Screens {
    fn workspace(&self, screens: WorkspaceScreens) -> anyhow::Result<()> {
        let settings = kyubi_tui::theme::Settings::parse(&screens.appearance)
            .map_err(anyhow::Error::msg)?
            .with_policy(screens.ui)
            .with_inspection(screens.inspection);
        kyubi_tui::run::run_application(
            screens.io,
            screens.evidence,
            screens.business_evidence,
            screens.status,
            kyubi_tui::theme::Theme::new(screens.plain, kyubi_tui::theme::utf8_locale()),
            settings,
        )
        .map_err(anyhow::Error::from)
    }

    fn review(&self, review: MappingReview) -> anyhow::Result<()> {
        kyubi_tui::run_with_context(
            review.session,
            review.open_digest,
            review.draft_meta,
            review.file,
            review.by,
            review.applier,
            review.saver,
        )
        .map_err(|e| anyhow!("TUI error: {e}"))
    }

    fn setup_workspace(
        &self,
        create: &mut dyn FnMut(&[String; 3]) -> Result<(), String>,
    ) -> anyhow::Result<bool> {
        Ok(kyubi_tui::run::setup_workspace(|fields| create(fields))?.is_some())
    }
}
