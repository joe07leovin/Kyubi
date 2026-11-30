//! The lease contract (audit N02, docs/designs/site-exclusion.md), with no protocol in it: the
//! lease and the answers about it, the witness interface, the compare-and-swap core a witness
//! keeps, and the frame contract between a box and a witness package (`frames`). The box side
//! (timing, holder, settings) is `kyubi-lease`; a witness package (Kyubi's broker) depends on
//! this crate only.

use std::time::Duration;

pub mod frames;

/// A lease as the witness holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lease {
    /// The holder's name at the witness (its open frame's `holder`).
    pub holder: String,
    /// Its tenure's number: the fencing number its writes carry.
    pub generation: u64,
}

/// A witness's answer to an acquire or a renew.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// The asker holds the lease, until `ttl` after the witness took the request.
    Granted(Lease),
    /// Another holds it (or held it too recently to give away).
    Held(Lease),
}

/// Why a witness gave no answer.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WitnessError {
    /// It could not be reached or did not answer in time.
    #[error("the witness cannot be reached: {0}")]
    Unreachable(String),
    /// It answered outside its contract (a hostile or broken witness).
    #[error("the witness answered outside its contract: {0}")]
    Contract(String),
    /// It refused the request itself (authentication, a bad request).
    #[error("the witness refused: {0}")]
    Refused(String),
}

/// Boxed and `Send`: a witness's call may run on any runtime thread.
pub type Pending<'a, T> =
    std::pin::Pin<Box<dyn std::future::Future<Output = Result<T, WitnessError>> + Send + 'a>>;

/// Where the lease is kept. Every call is one compare-and-swap at the witness.
pub trait Witness: Send + Sync {
    /// Where it is (`host` or `host:port`), to refuse a witness on either box.
    fn place(&self) -> String;
    /// The lease as it stands; `None` when no lease was ever held.
    fn read(&self) -> Pending<'_, Option<Lease>>;
    /// Take the lease for `holder` when no one holds it, or when it ran out by the witness's
    /// judgment (a new tenure); a holder asking again keeps its tenure, unless that tenure's
    /// generation is not above `floor` (it gave it up: the other box's log already wrote under
    /// it), and then it takes a new tenure at once. A new tenure's generation
    /// is `max(the witness's counter, floor) + 1`, kept before the answer: `floor` is the highest
    /// generation the asker's write log sealed, so neither a witness reset nor a restored log
    /// ever gives a generation again (docs/designs/write-ownership.md, section 2).
    fn acquire<'a>(&'a self, holder: &'a str, ttl: Duration, floor: u64) -> Pending<'a, Answer>;
    /// Extend `holder`'s tenure `generation` by `ttl`; refused once it ran out or another holds it.
    fn renew<'a>(&'a self, holder: &'a str, generation: u64, ttl: Duration) -> Pending<'a, Answer>;
}

/// The witness's lease state, time passed in as milliseconds on the witness's own monotonic
/// clock. A witness keeps `generation` durably and starts with [`LeaseCore::restarted`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeaseCore {
    lease: Option<Lease>,
    /// The highest generation given, held across restarts of the witness.
    generation: u64,
    /// Until when the current lease holds (or, after a restart, nothing may be given).
    until_ms: u64,
}

impl LeaseCore {
    /// A witness that never gave a lease.
    pub fn new() -> Self {
        Self {
            lease: None,
            generation: 0,
            until_ms: 0,
        }
    }

    /// A witness that restarted at `now_ms`, having given up to `generation`: it does not know
    /// whether a lease is still held, so it gives none until the longest lease has run out.
    pub fn restarted(generation: u64, now_ms: u64, longest_ttl: Duration) -> Self {
        Self {
            lease: None,
            generation,
            until_ms: now_ms.saturating_add(millis(longest_ttl)),
        }
    }

    /// The highest generation given: the witness keeps it before it answers.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// `None` once the lease ran out at `now_ms`, or when none was given.
    pub fn held(&self, now_ms: u64) -> Option<&Lease> {
        self.lease.as_ref().filter(|_| now_ms < self.until_ms)
    }

    /// See [`Witness::acquire`].
    pub fn acquire(&mut self, holder: &str, ttl: Duration, floor: u64, now_ms: u64) -> Answer {
        if now_ms < self.until_ms {
            match &self.lease {
                Some(lease) if lease.holder == holder && lease.generation > floor => {
                    self.until_ms = now_ms.saturating_add(millis(ttl));
                    return Answer::Granted(lease.clone());
                }
                // Its own tenure, given up: a new one, below.
                Some(lease) if lease.holder == holder => {}
                Some(lease) => return Answer::Held(lease.clone()),
                // After a restart: nothing is given until every earlier lease ran out.
                None => {
                    return Answer::Held(Lease {
                        holder: String::new(),
                        generation: self.generation,
                    });
                }
            }
        }
        self.generation = self.generation.max(floor).saturating_add(1);
        let lease = Lease {
            holder: holder.to_owned(),
            generation: self.generation,
        };
        self.lease = Some(lease.clone());
        self.until_ms = now_ms.saturating_add(millis(ttl));
        Answer::Granted(lease)
    }

    /// See [`Witness::renew`].
    pub fn renew(&mut self, holder: &str, generation: u64, ttl: Duration, now_ms: u64) -> Answer {
        match &self.lease {
            Some(lease)
                if now_ms < self.until_ms
                    && lease.holder == holder
                    && lease.generation == generation =>
            {
                self.until_ms = now_ms.saturating_add(millis(ttl));
                Answer::Granted(lease.clone())
            }
            Some(lease) => Answer::Held(lease.clone()),
            None => Answer::Held(Lease {
                holder: String::new(),
                generation: self.generation,
            }),
        }
    }
}

impl Default for LeaseCore {
    fn default() -> Self {
        Self::new()
    }
}

fn millis(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}
