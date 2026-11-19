//! Outbound box enrolment and verified replication capability. No device commands.
use crate::{Error, LogName, Name};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};

/// Peer identity provided by the verified TLS session, never a request header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peer {
    /// SHA-256 of the authenticated leaf certificate's DER representation.
    pub certificate: Option<String>,
}

/// Bounded requests admitted by the transport before reaching the engine.
#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    /// Authenticate the box and discover the actual link protocol version.
    Hello {
        /// Existing box log.
        log: LogName,
        /// Approved site.
        site: Name,
    },
    /// Consume an enrolment invitation and submit a public certificate request.
    Enrol {
        /// One-time invitation. Transport and engine must never log request bodies.
        code: String,
        /// Existing box chain; not a filesystem path.
        log: LogName,
        /// First sequence that will use the enrolled site identity.
        valid_from: u64,
        /// PKCS#10 DER public request with proof of private-key possession.
        request: Vec<u8>,
    },
    /// Read the public certificate only after a person approves its request digest.
    Certificate {
        /// Digest of the submitted certificate request.
        request: String,
    },
    /// Import one contiguous sealed batch. Receipt means the copy is durable.
    Import {
        /// Original box chain.
        log: LogName,
        /// Site assigned by the approved enrolment.
        site: Name,
        /// Original sealed bytes in strict sequence order.
        envelopes: Vec<Vec<u8>>,
    },
}

/// Confirmations contain no private keys or enrolment codes.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case", deny_unknown_fields)]
pub enum Reply {
    /// This peer speaks the announced link version.
    Ready {
        /// Actual peer protocol version.
        version: String,
    },
    /// Submitted request waits for a person's approval.
    Pending {
        /// Public CSR digest, never the invitation code.
        request: String,
        /// Site captured when the invitation is consumed.
        site: Name,
        /// First sequence attributed to that site.
        valid_from: u64,
    },
    /// Approved public certificate and the assigned site boundary.
    Certificate {
        /// Approved DER certificate.
        certificate: Vec<u8>,
        /// Assigned site.
        site: Name,
        /// First attributed sequence.
        valid_from: u64,
    },
    /// Exact durable head; senders compare both sequence and hash.
    Confirmed {
        /// Last contiguous durable sequence.
        sequence: u64,
        /// Its exact seal hash.
        hash: String,
    },
}

/// Small central capability, independent of how the transport establishes identity.
#[async_trait]
pub trait Link: Send + Sync {
    /// Process one authenticated or enrolment request within captured limits.
    ///
    /// # Errors
    /// Refuses unknown/revoked identities, invalid enrolment, broken chains and unavailable storage.
    async fn exchange(&self, peer: Peer, request: Request) -> Result<Reply, Error>;
}

impl std::fmt::Debug for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Hello { log, site } => f
                .debug_struct("Hello")
                .field("log", log)
                .field("site", site)
                .finish(),
            Self::Enrol {
                log,
                valid_from,
                request,
                ..
            } => f
                .debug_struct("Enrol")
                .field("code", &"[redacted]")
                .field("log", log)
                .field("valid_from", valid_from)
                .field("request_bytes", &request.len())
                .finish(),
            Self::Certificate { request } => f
                .debug_struct("Certificate")
                .field("request", request)
                .finish(),
            Self::Import {
                log,
                site,
                envelopes,
            } => f
                .debug_struct("Import")
                .field("log", log)
                .field("site", site)
                .field("records", &envelopes.len())
                .finish(),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn enrolment_debug_never_discloses_the_code_or_body() -> Result<(), crate::Error> {
        let request = super::Request::Enrol {
            code: "sensitive-code".into(),
            log: crate::LogName::try_from("box/raw".to_owned())?,
            valid_from: 1,
            request: b"request-body".to_vec(),
        };
        let debug = format!("{request:?}");
        assert!(!debug.contains("sensitive-code"));
        assert!(!debug.contains("request-body"));
        assert!(debug.contains("[redacted]"));
        let reply = super::AdminReply::Invitation {
            code: "private-invitation".into(),
            expires_at: 123,
        };
        assert!(!format!("{reply:?}").contains("private-invitation"));
        Ok(())
    }
    #[test]
    fn issued_subject_names_its_site_once() -> Result<(), crate::Error> {
        let log = crate::LogName::try_from("box-one/raw".to_owned())?;
        let site = crate::Name::new("plant-one")?;
        let subject = super::certificate_subject(&log, &site);
        assert_eq!(super::certificate_site(&subject), Some(site.clone()));
        // Printed subjects list the last name first; order does not matter.
        assert_eq!(
            super::certificate_site("OU=plant-one,CN=box-one"),
            Some(site)
        );
        assert_eq!(super::certificate_site("CN=box-one"), None);
        assert_eq!(super::certificate_site("OU=a,OU=b,CN=box-one"), None);
        assert_eq!(super::certificate_site("OU=../x,CN=box-one"), None);
        Ok(())
    }
}

/// Human-only enrolment administration; a box certificate grants none of these operations.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum Administration {
    /// Invite one box into a site.
    Invite {
        /// Assigned site identity.
        site: Name,
    },
    /// Approve the exact public request digest reviewed by a person.
    Approve {
        /// Digest returned by enrolment.
        request: String,
    },
    /// Revoke the box owning this original log.
    Revoke {
        /// Existing box log.
        log: LogName,
    },
}
/// Human administration response. Debug never reveals the invitation.
#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case", deny_unknown_fields)]
pub enum AdminReply {
    /// A newly issued invitation; shown once and stored only as a hash.
    Invitation {
        /// Secret one-time code.
        code: String,
        /// Exclusive expiration, Unix milliseconds.
        expires_at: i64,
    },
    /// The approval or revocation is durable.
    Recorded {},
}
impl std::fmt::Debug for AdminReply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invitation { expires_at, .. } => f
                .debug_struct("Invitation")
                .field("code", &"[redacted]")
                .field("expires_at", expires_at)
                .finish(),
            Self::Recorded {} => f.write_str("Recorded"),
        }
    }
}
/// Human administration is granted independently of the replication capability.
#[async_trait]
pub trait Administer: Send + Sync {
    /// Record an authenticated person's enrolment decision before acting on it.
    ///
    /// # Errors
    /// Refuses anonymous callers, stale requests, invalid identities, exhausted quotas and storage failures.
    async fn administer(
        &self,
        caller: &crate::Caller,
        change: Administration,
    ) -> Result<AdminReply, Error>;
}

/// Subject of the certificate Nexo issues for an approved box: the box as its common name and
/// the approved site as its organisational unit. Both are plain [`Name`]s, so nothing needs
/// escaping.
pub fn certificate_subject(log: &LogName, site: &Name) -> String {
    format!("CN={},OU={}", log.0.edge, site.as_str())
}

/// The site named by an issued certificate's subject (as printed by the certificate
/// inspection), or `None` when the certificate names none or names it more than once.
pub fn certificate_site(subject: &str) -> Option<Name> {
    let mut sites = subject
        .split(',')
        .filter_map(|part| part.trim().strip_prefix("OU="));
    let site = sites.next()?;
    if sites.next().is_some() {
        return None;
    }
    Name::new(site).ok()
}
