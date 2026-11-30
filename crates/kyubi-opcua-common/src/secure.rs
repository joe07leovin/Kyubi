//! A secured OPC UA session's choices and checks, shared by the reader and the write driver
//! (docs/designs/write-ownership.md, decision 5): the security policy, the login, which offered
//! endpoint is taken, the server certificate against the trust store, and the client's own key
//! pair. One implementation: the reader (crates/kyubi-connectors) and the writer
//! (crates/kyubi-opcua-write) both call it.
use std::path::{Path, PathBuf};

/// Which security policy a secured session uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolicyChoice {
    /// The strongest the server offers, in the order of [`Policy::PREFERENCE`]: `policy` left
    /// out of the configuration.
    Strongest,
    /// Exactly this one; no other is tried.
    Only(Policy),
}

/// The security policies Kyubi accepts. The deprecated `Basic128Rsa15` and `Basic256` are
/// refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Policy {
    /// `Basic256Sha256`.
    Basic256Sha256,
    /// `Aes128_Sha256_RsaOaep`.
    Aes128Sha256RsaOaep,
    /// `Aes256_Sha256_RsaPss`; preferred where offered (ADR 0008, RSA advisory).
    Aes256Sha256RsaPss,
}

/// Why a policy name is not accepted.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PolicyRefused {
    /// A policy OPC UA deprecated.
    #[error("security policy {0} is deprecated")]
    Deprecated(String),
    /// Not an OPC UA policy name Kyubi knows.
    #[error("unknown security policy {0}")]
    Unknown(String),
}

impl Policy {
    /// Strongest first: `Aes256_Sha256_RsaPss` (blinded PSS signatures, ADR 0008's RSA
    /// conditions), then `Aes128_Sha256_RsaOaep`, then `Basic256Sha256`.
    pub const PREFERENCE: [Self; 3] = [
        Self::Aes256Sha256RsaPss,
        Self::Aes128Sha256RsaOaep,
        Self::Basic256Sha256,
    ];

    /// The OPC UA name, as written in the configuration.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Basic256Sha256 => "Basic256Sha256",
            Self::Aes128Sha256RsaOaep => "Aes128_Sha256_RsaOaep",
            Self::Aes256Sha256RsaPss => "Aes256_Sha256_RsaPss",
        }
    }

    /// The policy a configuration names.
    ///
    /// # Errors
    /// A deprecated or unknown name.
    pub fn parse(name: &str) -> Result<Self, PolicyRefused> {
        match name {
            "Basic256Sha256" => Ok(Self::Basic256Sha256),
            "Aes128_Sha256_RsaOaep" => Ok(Self::Aes128Sha256RsaOaep),
            "Aes256_Sha256_RsaPss" => Ok(Self::Aes256Sha256RsaPss),
            "Basic128Rsa15" | "Basic256" => Err(PolicyRefused::Deprecated(name.to_owned())),
            _ => Err(PolicyRefused::Unknown(name.to_owned())),
        }
    }
}

/// Who Kyubi logs in to the server as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Identity {
    /// No user.
    Anonymous,
    /// A user name; the password is read when connecting.
    UserName {
        /// The user name's credential reference.
        user: String,
        /// Where the password comes from (a credential reference).
        password: String,
    },
    /// An X.509 user certificate.
    X509 {
        /// The certificate file.
        cert: PathBuf,
        /// The private key file.
        key: PathBuf,
    },
}

/// The write production profile's channel mode. The network door opens only encrypted and
/// signed in: signing alone and `None` are never one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecuredMode {
    /// Messages are signed and encrypted.
    SignAndEncrypt,
}

/// The host of an `opc.tcp://host:port/path` URL, without IPv6 brackets.
pub fn endpoint_host(url: &str) -> &str {
    let rest = url.strip_prefix("opc.tcp://").unwrap_or(url);
    let authority = rest.split('/').next().unwrap_or_default();
    let host = match authority.rsplit_once(':') {
        Some((host, port)) if !port.contains(']') => host,
        _ => authority,
    };
    host.trim_start_matches('[').trim_end_matches(']')
}

/// The write driver's production profile, from its settings document's
/// `[opcua_write_security]` table: signed and encrypted, a policy (or the strongest), the
/// certificate store, and a login that is not anonymous.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteSecurity {
    /// Always signed and encrypted.
    pub mode: SecuredMode,
    /// The policy.
    pub policy: PolicyChoice,
    /// The certificate store: `own/` and `private/` for this box's key pair, `trusted/` and
    /// `rejected/` for server certificates.
    pub pki_dir: PathBuf,
    /// The login; never anonymous.
    pub identity: Identity,
}

/// The table of the write driver's settings document the production profile reads.
pub const WRITE_SECURITY_TABLE: &str = "opcua_write_security";

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RawWriteSecurity {
    mode: String,
    #[serde(default)]
    policy: Option<String>,
    pki_dir: PathBuf,
    #[serde(default)]
    username: Option<String>,
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    user_cert: Option<PathBuf>,
    #[serde(default)]
    user_key: Option<PathBuf>,
}

impl WriteSecurity {
    /// Reads the production profile from a settings document.
    ///
    /// # Errors
    /// No `[opcua_write_security]` table, a mode other than `sign_and_encrypt`, a refused policy, an empty or
    /// relative certificate store, an anonymous login, or a login given two ways.
    pub fn from_document(document: &str) -> Result<Self, String> {
        let document: toml::Table =
            toml::from_str(document).map_err(|_| "settings document is not TOML".to_owned())?;
        let raw: RawWriteSecurity = document
            .get(WRITE_SECURITY_TABLE)
            .cloned()
            .ok_or_else(|| {
                format!(
                    "writing off the simulator profile needs a secured session: add [{WRITE_SECURITY_TABLE}]"
                )
            })?
            .try_into()
            .map_err(|e: toml::de::Error| format!("[{WRITE_SECURITY_TABLE}]: {}", e.message()))?;
        let mode = match raw.mode.as_str() {
            "sign_and_encrypt" => SecuredMode::SignAndEncrypt,
            "sign" => {
                return Err(
                    "security mode sign is refused: a plant write is signed and encrypted (sign_and_encrypt)"
                        .into(),
                );
            }
            "none" => {
                return Err(
                    "security mode none is the simulator profile only; a plant write is signed"
                        .into(),
                );
            }
            other => return Err(format!("unknown security mode {other}")),
        };
        let policy = match raw.policy.as_deref() {
            None => PolicyChoice::Strongest,
            Some(name) => PolicyChoice::Only(Policy::parse(name).map_err(|e| e.to_string())?),
        };
        if !raw.pki_dir.is_absolute() {
            return Err("pki_dir must be an absolute folder".into());
        }
        let identity = match (raw.username, raw.password, raw.user_cert, raw.user_key) {
            (Some(user), Some(password), None, None) => Identity::UserName { user, password },
            (None, None, Some(cert), Some(key)) => Identity::X509 { cert, key },
            (None, None, None, None) => {
                return Err(
                    "an anonymous login is the simulator profile only: give username and password references, or user_cert and user_key"
                        .into(),
                );
            }
            _ => {
                return Err("give either username and password, or user_cert and user_key".into());
            }
        };
        Ok(Self {
            mode,
            policy,
            pki_dir: raw.pki_dir,
            identity,
        })
    }

    /// The canonical, secret-free settings a gateway binds into its policy digest.
    pub fn canonical(&self) -> CanonicalSecurity {
        let (login, username, user_cert) = match &self.identity {
            Identity::Anonymous => ("anonymous", None, None),
            Identity::UserName { user, .. } => ("username", Some(user.clone()), None),
            Identity::X509 { cert, .. } => ("x509", None, Some(cert.display().to_string())),
        };
        CanonicalSecurity {
            mode: match self.mode {
                SecuredMode::SignAndEncrypt => "sign_and_encrypt",
            },
            policy: match self.policy {
                PolicyChoice::Strongest => None,
                PolicyChoice::Only(policy) => Some(policy.name()),
            },
            pki_dir: self.pki_dir.display().to_string(),
            login,
            username,
            user_cert,
        }
    }
}

/// [`WriteSecurity`] as bound into a policy digest: no secret, only references and paths.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct CanonicalSecurity {
    /// `sign_and_encrypt`.
    pub mode: &'static str,
    /// The policy, or none for the strongest offered.
    pub policy: Option<&'static str>,
    /// The certificate store.
    pub pki_dir: String,
    /// `username` or `x509`.
    pub login: &'static str,
    /// The user name's credential reference.
    pub username: Option<String>,
    /// The user certificate file.
    pub user_cert: Option<String>,
}

pub use native::*;

mod native {
    use super::{Identity, Path, PathBuf, Policy, PolicyChoice};
    use opcua::client::{IdentityToken, Password};
    use opcua::crypto::{CertificateStore, SecurityPolicy, X509};
    use opcua::types::{EndpointDescription, MessageSecurityMode, StatusCode, UserTokenType};

    /// Why a secured session is not opened.
    #[derive(Debug, thiserror::Error)]
    pub enum SecureError {
        /// The client's own certificate or key is missing or unreadable.
        #[error("the client certificate {} or its key {} is missing or unreadable", cert.display(), key.display())]
        MissingClientCertificate {
            /// Where the certificate is expected.
            cert: PathBuf,
            /// Where the private key is expected.
            key: PathBuf,
        },
        /// The client's own certificate is not valid now.
        #[error("the client certificate {} expired at {not_after}", cert.display())]
        ClientCertificateExpired {
            /// The certificate.
            cert: PathBuf,
            /// The end of its validity, RFC 3339.
            not_after: String,
        },
        /// The login's secret was not delivered.
        #[error("login credentials were not delivered")]
        Credentials,
        /// The server certificate is not in `trusted/`; it was stored in `rejected/`.
        #[error("the server certificate {thumbprint} is not trusted; it is in {}", file.display())]
        ServerCertificateUntrusted {
            /// Its thumbprint (SHA-1, hex).
            thumbprint: String,
            /// Where it was stored.
            file: PathBuf,
        },
        /// The server certificate is trusted but not valid now.
        #[error("the server certificate {thumbprint} is valid from {not_before} to {not_after}")]
        ServerCertificateExpired {
            /// Its thumbprint.
            thumbprint: String,
            /// Valid from (RFC 3339).
            not_before: String,
            /// Valid until (RFC 3339).
            not_after: String,
        },
        /// The server certificate does not name the host connected to.
        #[error("the server certificate {thumbprint} does not name the host {host}")]
        ServerCertificateHostname {
            /// Its thumbprint.
            thumbprint: String,
            /// The configured host.
            host: String,
        },
        /// The server certificate is missing, unreadable or fails another check.
        #[error("the server certificate {thumbprint} is not acceptable: {reason}")]
        ServerCertificateInvalid {
            /// Its thumbprint, or "none".
            thumbprint: String,
            /// Why.
            reason: String,
        },
        /// The user certificate or its key could not be read.
        #[error("cannot read the user certificate or key {}: {reason}", path.display())]
        UserCertificate {
            /// The file.
            path: PathBuf,
            /// Why.
            reason: String,
        },
        /// The server offers no endpoint with the wanted security and login.
        #[error("{url} offers no endpoint for {wanted}; it offers: {}", offered.join("; "))]
        NoMatchingEndpoint {
            /// The configured URL.
            url: String,
            /// The wanted mode, policy and login.
            wanted: String,
            /// What the server offers.
            offered: Vec<String>,
        },
    }

    /// Checks the server certificate offered with `endpoint` against the certificate store in
    /// `pki_dir`, as the library does when it opens the channel: trusted (an unknown one is
    /// stored in `rejected/`), valid now, naming `host`, and naming the server's application
    /// URI.
    ///
    /// # Errors
    /// The certificate is untrusted, expired, for another host, or otherwise unacceptable.
    pub fn verify_server_certificate(
        pki_dir: &Path,
        endpoint: &EndpointDescription,
        host: &str,
    ) -> Result<(), SecureError> {
        let store = CertificateStore::new(pki_dir);
        let cert = X509::from_byte_string(&endpoint.server_certificate).map_err(|e| {
            SecureError::ServerCertificateInvalid {
                thumbprint: "none".to_owned(),
                reason: format!("the server sent no readable certificate ({e})"),
            }
        })?;
        let thumbprint = cert.thumbprint().as_hex_string();
        let policy = SecurityPolicy::from_uri(endpoint.security_policy_uri.as_ref());
        let application_uri = endpoint.server.application_uri.as_ref();
        let Err(error) = store.validate_or_reject_application_instance_cert(
            &cert,
            policy,
            Some(host),
            Some(application_uri),
        ) else {
            return Ok(());
        };
        let rejected = store
            .rejected_certs_dir()
            .join(CertificateStore::cert_file_name(&cert));
        let unknown = |_| "unknown".to_owned();
        Err(match error.status() {
            // Unknown, or already in `rejected/` from an earlier attempt.
            StatusCode::BadCertificateUntrusted | StatusCode::BadSecurityChecksFailed
                if rejected.is_file() =>
            {
                SecureError::ServerCertificateUntrusted {
                    thumbprint,
                    file: rejected,
                }
            }
            StatusCode::BadCertificateTimeInvalid => SecureError::ServerCertificateExpired {
                thumbprint,
                not_before: cert.not_before().map_or_else(unknown, |d| d.to_rfc3339()),
                not_after: cert.not_after().map_or_else(unknown, |d| d.to_rfc3339()),
            },
            StatusCode::BadCertificateHostNameInvalid => SecureError::ServerCertificateHostname {
                thumbprint,
                host: host.to_owned(),
            },
            _ => SecureError::ServerCertificateInvalid {
                thumbprint,
                reason: error.to_string(),
            },
        })
    }

    /// This box's own certificate in `pki_dir`, with where it and its key are; a secured
    /// session needs it, made beforehand (`kyubi cert create`).
    ///
    /// # Errors
    /// The certificate or key is missing or unreadable.
    pub fn own_certificate(pki_dir: &Path) -> Result<(X509, PathBuf, PathBuf), SecureError> {
        let store = CertificateStore::new(pki_dir);
        let cert_path = store.own_certificate_path();
        let key_path = store.own_private_key_path();
        match (store.read_own_cert(), store.read_own_pkey()) {
            (Ok(cert), Ok(_)) => Ok((cert, cert_path, key_path)),
            _ => Err(SecureError::MissingClientCertificate {
                cert: cert_path,
                key: key_path,
            }),
        }
    }

    /// The own certificate, refused when it is not valid at `now_ms` (UTC ms).
    ///
    /// # Errors
    /// Missing, unreadable, or expired.
    pub fn valid_own_certificate(pki_dir: &Path, now_ms: i64) -> Result<(), SecureError> {
        let (cert, cert_path, key_path) = own_certificate(pki_dir)?;
        let not_after = cert
            .not_after()
            .map_err(|_| SecureError::MissingClientCertificate {
                cert: cert_path.clone(),
                key: key_path,
            })?;
        if not_after.timestamp_millis() <= now_ms {
            return Err(SecureError::ClientCertificateExpired {
                cert: cert_path,
                not_after: not_after.to_rfc3339(),
            });
        }
        Ok(())
    }

    /// The login token; a user name and password come as their resolved values.
    ///
    /// # Errors
    /// A user name login without both values, or an unreadable user certificate or key.
    pub fn identity_token(
        identity: &Identity,
        login: Option<(&str, &str)>,
    ) -> Result<IdentityToken, SecureError> {
        Ok(match identity {
            Identity::Anonymous => IdentityToken::Anonymous,
            Identity::UserName { .. } => {
                let (user, password) = login.ok_or(SecureError::Credentials)?;
                IdentityToken::UserName(user.to_owned(), Password::new(password))
            }
            Identity::X509 { cert, key } => IdentityToken::X509(
                Box::new(CertificateStore::read_cert(cert).map_err(unreadable(cert))?),
                Box::new(CertificateStore::read_pkey(key).map_err(unreadable(key))?),
            ),
        })
    }

    fn unreadable(path: &Path) -> impl FnOnce(String) -> SecureError + '_ {
        move |reason| SecureError::UserCertificate {
            path: path.to_owned(),
            reason,
        }
    }

    /// The endpoint to connect to: the first one the server offers with `mode` and the policy
    /// that accepts the login, with its URL replaced by `url` (ADR 0008, finding 5): behind
    /// port mapping the advertised host or port is wrong. `None` for a policy is mode `None`.
    ///
    /// # Errors
    /// No offered endpoint matches.
    pub fn select_endpoint(
        offered: &[EndpointDescription],
        url: &str,
        mode: MessageSecurityMode,
        choice: Option<PolicyChoice>,
        identity: &Identity,
    ) -> Result<EndpointDescription, SecureError> {
        let policies: Vec<SecurityPolicy> = match choice {
            None => vec![SecurityPolicy::None],
            Some(PolicyChoice::Only(policy)) => vec![security_policy(policy)],
            Some(PolicyChoice::Strongest) => Policy::PREFERENCE
                .iter()
                .map(|p| security_policy(*p))
                .collect(),
        };
        let token = match identity {
            Identity::Anonymous => UserTokenType::Anonymous,
            Identity::UserName { .. } => UserTokenType::UserName,
            Identity::X509 { .. } => UserTokenType::Certificate,
        };
        let accepts_login = |endpoint: &EndpointDescription| match &endpoint.user_identity_tokens {
            Some(tokens) => tokens.iter().any(|t| t.token_type == token),
            // No token policies listed: only an anonymous login can be assumed.
            None => token == UserTokenType::Anonymous,
        };
        policies
            .iter()
            .find_map(|&policy| {
                offered.iter().find(|e| {
                    e.security_mode == mode
                        && SecurityPolicy::from_uri(e.security_policy_uri.as_ref()) == policy
                        && accepts_login(e)
                })
            })
            .map(|e| EndpointDescription {
                endpoint_url: url.into(),
                ..e.clone()
            })
            .ok_or_else(|| {
                let names: Vec<&str> = policies.iter().map(|p| policy_name(*p)).collect();
                SecureError::NoMatchingEndpoint {
                    url: url.to_owned(),
                    wanted: format!("{mode:?} {} with {token:?} login", names.join(" or ")),
                    offered: offered.iter().map(describe).collect(),
                }
            })
    }

    /// The library's policy for one Kyubi accepts.
    pub fn security_policy(policy: Policy) -> SecurityPolicy {
        match policy {
            Policy::Basic256Sha256 => SecurityPolicy::Basic256Sha256,
            Policy::Aes128Sha256RsaOaep => SecurityPolicy::Aes128Sha256RsaOaep,
            Policy::Aes256Sha256RsaPss => SecurityPolicy::Aes256Sha256RsaPss,
        }
    }

    /// One offered endpoint, for an error message.
    fn describe(endpoint: &EndpointDescription) -> String {
        let tokens: Vec<String> = endpoint
            .user_identity_tokens
            .iter()
            .flatten()
            .map(|t| format!("{:?}", t.token_type))
            .collect();
        format!(
            "{:?} {} [{}]",
            endpoint.security_mode,
            policy_name(SecurityPolicy::from_uri(
                endpoint.security_policy_uri.as_ref()
            )),
            tokens.join(", ")
        )
    }

    /// A policy as a configuration spells it (the end of its OPC UA URI).
    pub fn policy_name(policy: SecurityPolicy) -> &'static str {
        match policy {
            SecurityPolicy::None => "None",
            SecurityPolicy::Basic256Sha256 => Policy::Basic256Sha256.name(),
            SecurityPolicy::Aes128Sha256RsaOaep => Policy::Aes128Sha256RsaOaep.name(),
            SecurityPolicy::Aes256Sha256RsaPss => Policy::Aes256Sha256RsaPss.name(),
            SecurityPolicy::Basic128Rsa15 => "Basic128Rsa15",
            SecurityPolicy::Basic256 => "Basic256",
            SecurityPolicy::Unknown => "an unknown policy",
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// The production profile with its certificate store in a state folder: absolute on the
    /// platform the test runs on (a Unix root path such as `/var/...` is not absolute on Windows).
    fn secured(state: &Path) -> (String, String) {
        let pki = state.join("pki").display().to_string();
        let document = format!(
            "[opcua_write_security]\nmode = 'sign_and_encrypt'\npki_dir = '{pki}'\nusername = 'env:WRITER_USER'\npassword = 'env:WRITER_PASSWORD'\n"
        );
        (document, pki)
    }

    #[test]
    fn the_production_profile_is_secured_and_never_anonymous() {
        let state = tempfile::tempdir().unwrap();
        let (document, pki) = secured(state.path());
        let secured = document.as_str();
        let security = WriteSecurity::from_document(secured).unwrap();
        assert!(
            security.pki_dir.is_absolute(),
            "{}",
            security.pki_dir.display()
        );
        assert_eq!(security.pki_dir, state.path().join("pki"));
        assert_eq!(security.mode, SecuredMode::SignAndEncrypt);
        assert_eq!(security.policy, PolicyChoice::Strongest);
        assert!(matches!(security.identity, Identity::UserName { .. }));
        let canonical = security.canonical();
        assert_eq!(canonical.username.as_deref(), Some("env:WRITER_USER"));
        assert!(!format!("{canonical:?}").contains("WRITER_PASSWORD"));
        for (document, why) in [
            ("", "needs a secured session"),
            (
                &secured.replace("sign_and_encrypt", "none"),
                "simulator profile only",
            ),
            (
                &secured.replace("sign_and_encrypt", "sign"),
                "signed and encrypted",
            ),
            (
                &secured
                    .replace("username = 'env:WRITER_USER'\n", "")
                    .replace("password = 'env:WRITER_PASSWORD'\n", ""),
                "anonymous",
            ),
            (&format!("{secured}policy = 'Basic256'\n"), "deprecated"),
            (&secured.replace(&pki, "pki"), "absolute"),
            (
                &format!("{secured}user_cert = '/c'\nuser_key = '/k'\n"),
                "either",
            ),
        ] {
            let error = WriteSecurity::from_document(document).unwrap_err();
            assert!(error.contains(why), "{error}");
        }
        let x509 = WriteSecurity::from_document(
            &secured
                .replace("username = 'env:WRITER_USER'\n", "user_cert = '/c'\n")
                .replace("password = 'env:WRITER_PASSWORD'\n", "user_key = '/k'\n"),
        )
        .unwrap();
        assert_eq!(x509.mode, SecuredMode::SignAndEncrypt);
        assert!(matches!(x509.identity, Identity::X509 { .. }));
    }

    #[test]
    fn endpoint_host_drops_port_path_and_brackets() {
        assert_eq!(endpoint_host("opc.tcp://plc.local:4840/x"), "plc.local");
        assert_eq!(endpoint_host("opc.tcp://[::1]:4840"), "::1");
        assert_eq!(endpoint_host("opc.tcp://[::1]"), "::1");
    }
}
