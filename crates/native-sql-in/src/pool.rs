//! A bounded pool of read-only sessions to one database server with one login. A read takes a
//! lease; a lease not given back (an error, a timeout, a cancelled read) closes its connection
//! and frees its place when it is dropped, so open connections never exceed the pool's size.
use crate::db::{self, Database, DbError};
use crate::profile::Dialect;
use kyubi_credentials::CredentialValues;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// The pool's settings (`limits.toml`).
#[derive(Debug, Clone, Copy)]
pub struct PoolLimits {
    /// Connections open at once, at most.
    pub size: usize,
    /// An idle connection unused this long is closed.
    pub idle: Duration,
    /// A connection older than this is closed when it comes back.
    pub lifetime: Duration,
}

/// Where the pool connects; owned, so the pool outlives the settings it came from.
#[derive(Debug, Clone)]
pub struct Server {
    /// Host name or address.
    pub host: String,
    /// Port.
    pub port: u16,
    /// Database name.
    pub database: String,
    /// TLS required.
    pub tls: bool,
    /// Connect deadline.
    pub timeout: Duration,
}

struct Idle {
    session: Box<dyn Database>,
    opened: Instant,
    used: Instant,
}

/// One session lent out. Give it back with [`Pool::give_back`]; dropped instead, its connection
/// closes and its place is freed.
pub struct Lease {
    session: Option<Box<dyn Database>>,
    opened: Instant,
    open: Arc<AtomicUsize>,
}

impl Lease {
    /// The session.
    ///
    /// # Panics
    /// Never: a lease holds its session until it is given back.
    pub fn session(&mut self) -> &mut dyn Database {
        self.session
            .as_deref_mut()
            .unwrap_or_else(|| unreachable!("a lease holds its session until given back"))
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        if self.session.take().is_some() {
            // Not given back: the session (and its connection) is dropped here.
            self.open.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

/// The pool.
pub struct Pool {
    dialect: Dialect,
    server: Server,
    credentials: CredentialValues,
    limits: PoolLimits,
    idle: Vec<Idle>,
    open: Arc<AtomicUsize>,
}

impl Pool {
    /// An empty pool; nothing connects until a lease is taken.
    pub fn new(
        dialect: Dialect,
        server: Server,
        credentials: CredentialValues,
        limits: PoolLimits,
    ) -> Self {
        Self {
            dialect,
            server,
            credentials,
            limits,
            idle: Vec::new(),
            open: Arc::new(AtomicUsize::new(0)),
        }
    }

    /// Connections open now: idle ones and those lent out.
    pub fn open(&self) -> usize {
        self.open.load(Ordering::SeqCst)
    }

    /// A session: an idle one still fresh, else a new one while the pool has room.
    ///
    /// # Errors
    /// Every place is taken, or connecting fails (the session is then not counted).
    pub async fn take(&mut self) -> Result<Lease, DbError> {
        let now = Instant::now();
        while let Some(idle) = self.idle.pop() {
            if now.duration_since(idle.used) < self.limits.idle
                && now.duration_since(idle.opened) < self.limits.lifetime
            {
                return Ok(Lease {
                    session: Some(idle.session),
                    opened: idle.opened,
                    open: self.open.clone(),
                });
            }
            // Idle too long or too old: closed.
            self.open.fetch_sub(1, Ordering::SeqCst);
        }
        if self.open() >= self.limits.size {
            return Err(DbError::Connect(format!(
                "all {} connections of the pool are in use",
                self.limits.size
            )));
        }
        // Counted before connecting, so a cancelled connect frees its place too.
        self.open.fetch_add(1, Ordering::SeqCst);
        let mut lease = Lease {
            session: None,
            opened: now,
            open: self.open.clone(),
        };
        let target = db::Target {
            host: &self.server.host,
            port: self.server.port,
            database: &self.server.database,
            tls: self.server.tls,
            timeout: self.server.timeout,
        };
        match db::open(&self.dialect, &target, &self.credentials).await {
            Ok(session) => {
                lease.session = Some(session);
                Ok(lease)
            }
            Err(error) => {
                self.open.fetch_sub(1, Ordering::SeqCst);
                Err(error)
            }
        }
    }

    /// Give a session back for the next read; one past its lifetime is closed instead.
    pub fn give_back(&mut self, mut lease: Lease) {
        let Some(session) = lease.session.take() else {
            return;
        };
        let now = Instant::now();
        if now.duration_since(lease.opened) >= self.limits.lifetime {
            drop(session);
            self.open.fetch_sub(1, Ordering::SeqCst);
            return;
        }
        self.idle.push(Idle {
            session,
            opened: lease.opened,
            used: now,
        });
    }
}
