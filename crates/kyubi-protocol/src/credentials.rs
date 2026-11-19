//! Logins as transferred provider values: what a protocol client sends, never
//! what a config file holds.

/// A login (user name and password) resolved by the host's credential
/// provider from references; never read from the config text. `Debug` never shows the
/// password.
#[derive(Clone)]
pub struct Credentials {
    username: kyubi_core::credentials::SecretValue,
    password: kyubi_core::credentials::SecretValue,
}

impl Credentials {
    /// Transferred, bounded provider values; no persistent/plaintext copy.
    pub fn new(
        username: kyubi_core::credentials::SecretValue,
        password: kyubi_core::credentials::SecretValue,
    ) -> Self {
        Self { username, password }
    }

    /// The user name.
    pub fn username(&self) -> &str {
        self.username.expose()
    }

    /// The password, for the protocol client only.
    pub fn password(&self) -> &str {
        self.password.expose()
    }
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credentials")
            .field("username", &self.username)
            .field("password", &"<redacted>")
            .finish()
    }
}

impl Credentials {
    /// The same login with the user name as `<prefix><separator><user>`
    /// (a broker's virtual host, a tenant).
    ///
    /// # Errors
    /// The combined name does not fit a secret value.
    pub fn with_user_prefix(
        self,
        prefix: &str,
        separator: &str,
    ) -> Result<Self, kyubi_core::credentials::CredentialError> {
        let text = format!("{prefix}{separator}{}", self.username.expose());
        let limit = std::num::NonZeroUsize::new(text.len().max(1))
            .ok_or(kyubi_core::credentials::CredentialError::Unavailable)?;
        Ok(Self {
            username: kyubi_core::credentials::SecretValue::new(text, limit)?,
            password: self.password,
        })
    }
}
