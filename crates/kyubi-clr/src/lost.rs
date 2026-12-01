//! What delivered records were written without (hole 60). Every CLR form carries its losses
//! ([`crate::output::Loss`]): a value written as no value, with the field and why. "Will send"
//! shows them; a delivery counts them here, from the forms it delivered, so the package hands
//! the host one bounded answer per confirmed batch ([`Lost`]): how many, and the first.
use kyubi_adapter_contract::adapter_sink::Lost;
use kyubi_core::SeqId;

use crate::output::{EncodedMessage, Loss, MetricList, ModelSet, TypedRow};

/// A CLR form that may carry losses: a message, a typed row or a metric list.
pub trait Written {
    /// What of its record was written as no value, and why.
    fn losses(&self) -> &[Loss];
}

impl Written for EncodedMessage {
    fn losses(&self) -> &[Loss] {
        EncodedMessage::losses(self)
    }
}

impl Written for TypedRow {
    fn losses(&self) -> &[Loss] {
        TypedRow::losses(self)
    }
}

impl Written for ModelSet {
    fn losses(&self) -> &[Loss] {
        ModelSet::losses(self)
    }
}

impl Written for MetricList {
    fn losses(&self) -> &[Loss] {
        MetricList::losses(self)
    }
}

/// The losses of what one delivery sends, counted per record and taken once by the package
/// after the delivery: a count and the first loss, so its size never grows with the batch.
///
/// A record is counted once until the tally is taken: forms of a record counted again in the
/// same delivery (a batch encoded twice, a retry within it) change nothing.
#[derive(Debug, Clone, Default)]
pub struct LossTally {
    lost: Option<Lost>,
    /// The newest record counted since the tally was last taken.
    through: Option<SeqId>,
}

impl LossTally {
    /// Count the losses of `written`, each item with its record's position, in log order; all
    /// the forms of one record come in the same call.
    pub fn count<'a, W: Written + ?Sized + 'a>(
        &mut self,
        written: impl IntoIterator<Item = (SeqId, &'a W)>,
    ) {
        let before = self.through;
        for (at, form) in written {
            if before.is_some_and(|through| at <= through) {
                continue;
            }
            self.through = self.through.max(Some(at));
            for loss in form.losses() {
                match &mut self.lost {
                    // Only the first is kept: one more is a count, never another copy.
                    Some(lost) => lost.values = lost.values.saturating_add(1),
                    None => self.lost = Some(Lost::one(at, &loss.field, loss.reason)),
                }
            }
        }
    }

    /// What was counted since the last take, and start again.
    pub fn take(&mut self) -> Option<Lost> {
        self.through = None;
        self.lost.take()
    }
}
