//! The hook the access log calls when it makes a file offline: give it to the service account.

use std::io;
use std::path::Path;

pub struct ServiceAccountOwner {
    account: kyubi_fs::Account,
}

impl ServiceAccountOwner {
    pub fn new(account: kyubi_fs::Account) -> Self {
        Self { account }
    }

    /// The owner for the account called `name`.
    ///
    /// # Errors
    /// The system does not know the account.
    pub fn named(name: &str) -> io::Result<Self> {
        kyubi_fs::Account::resolve(name).map(Self::new)
    }
}

impl kyubi_wal::FileOwner for ServiceAccountOwner {
    fn own(&self, path: &Path) -> io::Result<()> {
        kyubi_fs::give_to(path, &self.account)
    }
}
