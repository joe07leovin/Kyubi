use crate::{Refused, Settings};
use std::collections::VecDeque;

/// What arrived at one output: the last payloads as sent, newest first, kept to the hard bound
/// of the settings. Read-only to the screens.
#[derive(Debug, Clone)]
pub struct Arrived<T> {
    kept: VecDeque<T>,
    max: usize,
}

/// One page of what arrived.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page<T> {
    /// Its items, newest first.
    pub items: Vec<T>,
    /// Items kept in all.
    pub total: usize,
    /// Where the next page starts; none at the end.
    pub next: Option<usize>,
}

impl<T: Clone> Arrived<T> {
    /// An empty record holding at most the settings' hard bound.
    #[must_use]
    pub fn new(settings: &Settings) -> Self {
        Self {
            kept: VecDeque::new(),
            max: settings.arrived.max,
        }
    }

    /// One more payload as sent; the oldest goes beyond the bound.
    pub fn sent(&mut self, item: T) {
        if self.kept.len() == self.max {
            self.kept.pop_back();
        }
        self.kept.push_front(item);
    }

    /// A page: `limit` items from `from` (newest first); no limit means the settings' default.
    ///
    /// # Errors
    /// A limit of 0, or above the hard bound.
    pub fn page(
        &self,
        from: usize,
        limit: Option<usize>,
        settings: &Settings,
    ) -> Result<Page<T>, Refused> {
        let limit = limit.unwrap_or(settings.arrived.default);
        if limit == 0 || limit > settings.arrived.max {
            return Err(Refused::new(format!(
                "what arrived: a page of {limit}; at most {}",
                settings.arrived.max
            )));
        }
        let items: Vec<T> = self.kept.iter().skip(from).take(limit).cloned().collect();
        let end = from + items.len();
        Ok(Page {
            next: (end < self.kept.len()).then_some(end),
            total: self.kept.len(),
            items,
        })
    }
}
