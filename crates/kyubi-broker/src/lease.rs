//! The lease the broker keeps, as a service on its own topics (audit N02): a holder publishes a
//! request to `$kyubi/lease/<name>/request` with a response topic (its own answer topic) and
//! correlation data; the broker answers there, and keeps the lease's state retained on
//! `$kyubi/lease/<name>/state`. One request at a time per lease: the compare-and-swap is the
//! broker's own lock. A holder may act only as its authenticated user.
//!
//! A new tenure's generation is written to the state folder before it is granted; a restarted
//! broker gives no lease until the longest one could have run out.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use kyubi_lease_contract::{Answer, LeaseCore};

/// A request, as a holder sends it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    /// `acquire`, `renew` or `read`.
    pub op: String,
    /// The holder: must be the authenticated user.
    pub holder: String,
    /// The tenure renewed (`renew`).
    #[serde(default)]
    pub generation: u64,
    /// The highest generation the asker's write log sealed (`acquire`): a new tenure is above it.
    #[serde(default)]
    pub floor: u64,
    /// How long the lease is asked for, ms.
    #[serde(default)]
    pub ttl_ms: u64,
}

/// An answer, as the broker sends it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Reply {
    /// `granted`, `held`, `none` (read: never held) or `refused`.
    pub answer: String,
    /// The holder (empty: none).
    #[serde(default)]
    pub holder: String,
    /// The generation.
    #[serde(default)]
    pub generation: u64,
    /// Why, when refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

impl Reply {
    fn refused(why: impl Into<String>) -> Self {
        Self {
            answer: "refused".into(),
            holder: String::new(),
            generation: 0,
            why: Some(why.into()),
        }
    }
}

/// Every lease the broker keeps.
pub struct Leases {
    dir: PathBuf,
    started: Instant,
    longest: Duration,
    cores: BTreeMap<String, LeaseCore>,
}

impl Leases {
    /// The leases named, each taken up from its kept generation (a restart).
    ///
    /// # Errors
    /// A kept generation that cannot be read: never guessed (a broker that cannot know the
    /// highest generation given does not start).
    pub fn open(dir: &Path, names: &[String], longest: Duration) -> Result<Self, String> {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let started = Instant::now();
        let mut cores = BTreeMap::new();
        for name in names {
            let path = dir.join(format!("{name}.generation"));
            let core = match std::fs::read_to_string(&path) {
                Ok(text) => {
                    let generation: u64 = text.trim().parse().map_err(|_| {
                        format!(
                            "the kept generation {} is damaged; left as found",
                            path.display()
                        )
                    })?;
                    LeaseCore::restarted(generation, 0, longest)
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => LeaseCore::new(),
                Err(e) => return Err(format!("{}: {e}", path.display())),
            };
            cores.insert(name.clone(), core);
        }
        Ok(Self {
            dir: dir.to_owned(),
            started,
            longest,
            cores,
        })
    }

    fn now_ms(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// Whether `name` is a lease this broker keeps.
    pub fn has(&self, name: &str) -> bool {
        self.cores.contains_key(name)
    }

    /// Answer `user`'s request about lease `name`; the state to keep retained, when it changed.
    pub fn handle(&mut self, name: &str, user: &str, request: &[u8]) -> (Reply, Option<Reply>) {
        let Ok(request) = serde_json::from_slice::<Request>(request) else {
            return (Reply::refused("not a lease request"), None);
        };
        if request.holder != user {
            return (
                Reply::refused("a box asks for itself only (the holder is its user name)"),
                None,
            );
        }
        let ttl = Duration::from_millis(request.ttl_ms);
        if matches!(request.op.as_str(), "acquire" | "renew")
            && (ttl.is_zero() || ttl > self.longest)
        {
            return (
                Reply::refused(format!(
                    "a lease of {} ms is outside what this broker gives (1 to {} ms)",
                    request.ttl_ms,
                    self.longest.as_millis()
                )),
                None,
            );
        }
        let now = self.now_ms();
        let dir = self.dir.clone();
        let Some(core) = self.cores.get_mut(name) else {
            return (
                Reply::refused("this broker keeps no lease of that name"),
                None,
            );
        };
        let before = core.generation();
        let answer = match request.op.as_str() {
            "acquire" => core.acquire(user, ttl, request.floor, now),
            "renew" => core.renew(user, request.generation, ttl, now),
            "read" => {
                return (
                    match core.held(now) {
                        Some(l) => Reply {
                            answer: "held".into(),
                            holder: l.holder.clone(),
                            generation: l.generation,
                            why: None,
                        },
                        None if core.generation() == 0 => Reply {
                            answer: "none".into(),
                            holder: String::new(),
                            generation: 0,
                            why: None,
                        },
                        None => Reply {
                            answer: "held".into(),
                            holder: String::new(),
                            generation: core.generation(),
                            why: None,
                        },
                    },
                    None,
                );
            }
            _ => return (Reply::refused("the op is acquire, renew or read"), None),
        };
        if core.generation() != before {
            // The new tenure is kept before it is given: a restart never gives it again.
            let path = dir.join(format!("{name}.generation"));
            if let Err(e) = kyubi_fs::save(&path, core.generation().to_string().as_bytes()) {
                *core = LeaseCore::restarted(before, now, self.longest);
                return (
                    Reply::refused(format!("the new tenure cannot be kept: {e}")),
                    None,
                );
            }
        }
        let reply = match answer {
            Answer::Granted(l) => Reply {
                answer: "granted".into(),
                holder: l.holder,
                generation: l.generation,
                why: None,
            },
            Answer::Held(l) => Reply {
                answer: "held".into(),
                holder: l.holder,
                generation: l.generation,
                why: None,
            },
        };
        let state = (core.generation() != before).then(|| Reply {
            answer: "held".into(),
            holder: reply.holder.clone(),
            generation: reply.generation,
            why: None,
        });
        (reply, state)
    }
}
