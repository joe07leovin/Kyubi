//! What a person's security key signs for one write request: the canonical facts of the
//! request and their digest. The write gateway checks every signature over this digest and the
//! front door shows and asks for it, so both build it here and nowhere else (hole 63).
use crate::command::CommandRequest;
use sha2::{Digest as _, Sha256};

/// The digest's domain: a request digest is never the digest of anything else.
const DOMAIN: &[u8] = b"kyubi-write-request-v1\0";

/// The facts of one write request a person signs: what is written where, by whom, valid when,
/// under which gateway and approval policies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestFacts<'a> {
    /// The command id (the request's nonce: one id is one command).
    pub id: &'a str,
    /// The point's alias.
    pub target: &'a str,
    /// The point's encoding name (`i16be`, `f32be`, `json`...).
    pub encoding: &'a str,
    /// The value as sealed, in the encoding's raw form (0 for a business point).
    pub value: i64,
    /// A business point's fields as sealed (empty for a device point).
    pub parameters: &'a [u8],
    /// The point's unit, when it declares one (empty when not).
    pub unit: &'a str,
    /// The requester the request claims (`CommandContext::by`), not yet authenticated.
    pub by: &'a str,
    /// When it was asked, UTC ms.
    pub issued_at_ms: i64,
    /// When it expires, UTC ms.
    pub expires_at_ms: i64,
    /// The gateway policy's digest the request names.
    pub gateway_policy: &'a [u8; 32],
    /// The signed approval policy's digest in force.
    pub approval_policy: &'a [u8; 32],
}

impl<'a> RequestFacts<'a> {
    /// The facts of a sealed `request` on the point `alias` (its `unit` as the gateway declares
    /// it, empty when none), under the approval policy `approval`.
    pub fn sealed(
        request: &'a CommandRequest,
        alias: &'a str,
        unit: &'a str,
        approval: &'a [u8; 32],
    ) -> Self {
        let context = request.context();
        Self {
            id: request.id().as_str(),
            target: alias,
            encoding: request.target().encoding.name(),
            value: request.value(),
            parameters: request.parameters(),
            unit,
            by: context.by.as_str(),
            issued_at_ms: context.issued_at.get(),
            expires_at_ms: context.expires_at.get(),
            gateway_policy: context.policy.as_bytes(),
            approval_policy: approval,
        }
    }

    /// The canonical bytes: the domain, then every part length-prefixed (u64 big-endian), in
    /// this order.
    pub fn canonical(&self) -> Vec<u8> {
        let value = self.value.to_be_bytes();
        let issued = self.issued_at_ms.to_be_bytes();
        let expires = self.expires_at_ms.to_be_bytes();
        let parts: [&[u8]; 11] = [
            self.id.as_bytes(),
            self.target.as_bytes(),
            self.encoding.as_bytes(),
            &value,
            self.parameters,
            self.unit.as_bytes(),
            self.by.as_bytes(),
            &issued,
            &expires,
            self.gateway_policy,
            self.approval_policy,
        ];
        let mut bytes = Vec::with_capacity(
            DOMAIN.len()
                + parts
                    .iter()
                    .map(|p| p.len().saturating_add(8))
                    .sum::<usize>(),
        );
        bytes.extend_from_slice(DOMAIN);
        for part in parts {
            bytes.extend_from_slice(&u64::try_from(part.len()).unwrap_or(u64::MAX).to_be_bytes());
            bytes.extend_from_slice(part);
        }
        bytes
    }

    /// The request's digest: SHA-256 of [`Self::canonical`].
    pub fn digest(&self) -> [u8; 32] {
        Sha256::digest(self.canonical()).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing as f;

    /// The front door builds the facts from the fields it hands over (before any request is
    /// sealed); the gateway builds them from the sealed request. Same request, same bytes.
    #[test]
    fn the_front_doors_facts_and_the_gateways_sealed_facts_are_the_same_bytes() {
        let request = f::request("w-1");
        let approval = [7; 32];
        let gateway = RequestFacts::sealed(&request, "speed", "rpm", &approval);
        let context = request.context();
        let front_door = RequestFacts {
            id: "w-1",
            target: "speed",
            encoding: request.target().encoding.name(),
            value: request.value(),
            parameters: &[],
            unit: "rpm",
            by: context.by.as_str(),
            issued_at_ms: context.issued_at.get(),
            expires_at_ms: context.expires_at.get(),
            gateway_policy: context.policy.as_bytes(),
            approval_policy: &approval,
        };
        assert_eq!(front_door, gateway);
        assert_eq!(front_door.canonical(), gateway.canonical());
        assert_eq!(front_door.digest(), gateway.digest());
        // The digest is SHA-256 of exactly those bytes, under the request's own domain.
        assert!(gateway.canonical().starts_with(DOMAIN));
        assert_eq!(
            gateway.digest(),
            <[u8; 32]>::from(Sha256::digest(gateway.canonical()))
        );
    }

    #[test]
    fn every_field_changes_the_digest() {
        let request = f::request("w-1");
        let (approval, other_policy) = ([7; 32], [8; 32]);
        let base = RequestFacts::sealed(&request, "speed", "rpm", &approval);
        let changed = [
            RequestFacts { id: "w-2", ..base },
            RequestFacts {
                target: "speed2",
                ..base
            },
            RequestFacts {
                encoding: "f32be",
                ..base
            },
            RequestFacts {
                value: base.value + 1,
                ..base
            },
            RequestFacts {
                parameters: b"{}",
                ..base
            },
            RequestFacts {
                unit: "rps",
                ..base
            },
            RequestFacts { by: "bea", ..base },
            RequestFacts {
                issued_at_ms: base.issued_at_ms + 1,
                ..base
            },
            RequestFacts {
                expires_at_ms: base.expires_at_ms + 1,
                ..base
            },
            RequestFacts {
                gateway_policy: &other_policy,
                ..base
            },
            RequestFacts {
                approval_policy: &other_policy,
                ..base
            },
            // A byte moved between two neighbouring parts: the length prefixes tell them apart.
            RequestFacts {
                target: "spee",
                encoding: "di16be",
                ..RequestFacts {
                    encoding: "i16be",
                    ..base
                }
            },
        ];
        let digests: std::collections::BTreeSet<[u8; 32]> = changed
            .iter()
            .map(RequestFacts::digest)
            .chain([base.digest()])
            .collect();
        assert_eq!(
            digests.len(),
            changed.len() + 1,
            "every change is its own digest"
        );
    }
}
