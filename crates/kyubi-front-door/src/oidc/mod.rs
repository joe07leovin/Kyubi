//! Work-account ID-token verification for an OIDC code-flow callback, not API bearer auth.
//! The front-door adapter verifies identity; existing role grants and engine audit/approval
//! boundaries still decide what an authenticated person may do. No HTTP or key discovery here.
/// Browser-bound authorization-code coordinator; transport and session issuance stay injected.
pub mod flow;
mod policy;
mod token;
use crate::settings::Settings;
use kyubi_engine_api::{Caller, Name};
pub use policy::{Algorithm, Binding, Limits, Policy, Provider};
use sha2::{Digest as _, Sha256};
use std::{
    collections::BTreeMap,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

/// Safe failure categories; tokens, subjects, URLs and parser causes are never retained.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    /// Local trust or role mapping is invalid.
    #[error("Work-account trust settings are invalid")]
    Policy,
    /// Captured keys expired; a trusted refresh is required, never an unknown token URL.
    #[error("Work-account verification keys need refreshing")]
    KeysExpired,
    /// No valid, unconsumed login attempt matches this callback.
    #[error("Work-account sign-in attempt has expired or was already used")]
    Challenge,
    /// Signature or required identity claims are invalid.
    #[error("Work-account token was not accepted")]
    Token,
    /// The one-use token exchange did not complete; start a new sign-in, never retry the code.
    #[error("Work-account code exchange did not complete")]
    Exchange,
    /// This issuer/subject has no reviewed local role binding.
    #[error("Work account has no role at this site")]
    Unmapped,
    /// The bounded challenge or verification capacity is exhausted.
    #[error("Work-account sign-in is busy")]
    Busy,
    /// Randomness or synchronization failed; no identity is returned.
    #[error("Work-account sign-in is unavailable")]
    Unavailable,
}
/// Trusted clocks supplied by composition, never by the browser or token.
#[derive(Clone, Copy)]
pub struct Time {
    /// UTC seconds since Unix epoch, for ID-token claims.
    pub unix_s: u64,
    /// Monotonic milliseconds, for local challenges and captured-key freshness.
    pub monotonic_ms: u64,
}
/// A random nonce sent to the identity provider and kept by the code-flow coordinator.
/// It is deliberately not Debug/Serialize: it is not a log message or API credential.
pub struct Challenge {
    nonce: String,
}
impl Challenge {
    /// Value for the authorization request's nonce parameter, never an API bearer token.
    pub fn nonce(&self) -> &str {
        &self.nonce
    }
}
struct Pending {
    provider: Name,
    from_ms: u64,
    until_ms: u64,
}
struct Captured {
    provider: Provider,
    keys: BTreeMap<String, token::Key>,
    people: BTreeMap<String, Caller>,
}
/// Immutable trust plus bounded, single-use challenge state; no attacker-keyed user cache.
pub struct Verifier {
    limits: Limits,
    providers: BTreeMap<Name, Captured>,
    challenges: Mutex<BTreeMap<[u8; 32], Pending>>,
    captured_ms: u64,
    until_ms: u64,
    checks: AtomicUsize,
}
struct Check<'a>(&'a AtomicUsize);
impl<'a> Check<'a> {
    fn acquire(checks: &'a AtomicUsize, limit: usize) -> Result<Self, Refused> {
        let mut current = checks.load(Ordering::Acquire);
        loop {
            if current >= limit {
                return Err(Refused::Busy);
            }
            match checks.compare_exchange_weak(
                current,
                current + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return Ok(Self(checks)),
                Err(next) => current = next,
            }
        }
    }
}
impl Drop for Check<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}
impl Verifier {
    /// Capture locally selected trust bytes and role mappings before opening sign-in.
    /// Each map entry is a public JWKS obtained from that configured provider's trusted path.
    /// Unsupported/ambiguous keys and unknown local roles are refused, without echoing input.
    pub fn capture(
        policy: Policy,
        public_keys: BTreeMap<Name, Vec<u8>>,
        settings: &Settings,
        now_ms: u64,
    ) -> Result<Self, Refused> {
        settings.validate().map_err(|_| Refused::Policy)?;
        let limits = policy.limits;
        if policy.providers.len() > limits.providers.get()
            || public_keys.len() != policy.providers.len()
            || limits.clock_skew_s > limits.token_age_s.get()
        {
            return Err(Refused::Policy);
        }
        let until_ms = now_ms
            .checked_add(limits.keyset_ms.get())
            .ok_or(Refused::Policy)?;
        let mut providers = BTreeMap::new();
        let mut people: BTreeMap<Name, Name> = BTreeMap::new();
        for identity in &settings.identities {
            if people
                .get(&identity.person)
                .is_some_and(|r| r != &identity.role)
            {
                return Err(Refused::Policy);
            }
            people.insert(identity.person.clone(), identity.role.clone());
        }
        if people.len() > settings.limits.max_people.get() {
            return Err(Refused::Policy);
        }
        let mut accounts = BTreeMap::<(String, String), (Name, Name)>::new();
        let mut mappings = 0_usize;
        for provider in policy.providers {
            if !policy::issuer(&provider.issuer, limits.text_bytes.get())
                || !policy::text(&provider.client_id, limits.text_bytes.get())
                || provider.id.as_str().len() > settings.limits.identity_bytes.get()
                || providers.contains_key(&provider.id)
            {
                return Err(Refused::Policy);
            }
            let mut bound = BTreeMap::new();
            for binding in &provider.bindings {
                mappings = mappings.checked_add(1).ok_or(Refused::Policy)?;
                if mappings > limits.bindings.get()
                    || !policy::text(&binding.subject, limits.text_bytes.get())
                    || binding.person.as_str().len() > settings.limits.identity_bytes.get()
                    || binding.role.as_str().len() > settings.limits.identity_bytes.get()
                    || !settings.roles.contains_key(&binding.role)
                    || bound.contains_key(&binding.subject)
                    || people
                        .get(&binding.person)
                        .is_some_and(|r| r != &binding.role)
                {
                    return Err(Refused::Policy);
                }
                let account = (provider.issuer.clone(), binding.subject.clone());
                let local = (binding.person.clone(), binding.role.clone());
                if accounts.get(&account).is_some_and(|prior| prior != &local) {
                    return Err(Refused::Policy);
                }
                accounts.insert(account, local);
                people.insert(binding.person.clone(), binding.role.clone());
                if people.len() > settings.limits.max_people.get() {
                    return Err(Refused::Policy);
                }
                bound.insert(
                    binding.subject.clone(),
                    Caller {
                        person: Some(binding.person.clone()),
                        role: Some(binding.role.clone()),
                    },
                );
            }
            let keys = token::keys(
                public_keys.get(&provider.id).ok_or(Refused::Policy)?,
                &limits,
            )?;
            providers.insert(
                provider.id.clone(),
                Captured {
                    provider,
                    keys,
                    people: bound,
                },
            );
        }
        Ok(Self {
            limits,
            providers,
            challenges: Mutex::new(BTreeMap::new()),
            captured_ms: now_ms,
            until_ms,
            checks: AtomicUsize::new(0),
        })
    }
    fn cancel(&self, challenge: &Challenge) {
        if let Ok(mut pending) = self.challenges.lock() {
            let hash: [u8; 32] = Sha256::digest(challenge.nonce().as_bytes()).into();
            pending.remove(&hash);
        }
    }
    fn fresh(&self, now_ms: u64) -> Result<(), Refused> {
        if now_ms < self.captured_ms || now_ms >= self.until_ms {
            return Err(Refused::KeysExpired);
        }
        Ok(())
    }
    /// Start a bounded login attempt. Existing attempts are never evicted to admit a new one.
    pub fn begin(&self, provider: &Name, now_ms: u64) -> Result<Challenge, Refused> {
        self.fresh(now_ms)?;
        if !self.providers.contains_key(provider) {
            return Err(Refused::Policy);
        }
        let until_ms = now_ms
            .checked_add(self.limits.challenge_ms.get())
            .ok_or(Refused::Challenge)?;
        let mut pending = self.challenges.lock().map_err(|_| Refused::Unavailable)?;
        pending.retain(|_, p| p.until_ms > now_ms);
        if pending.len() >= self.limits.challenges.get() {
            return Err(Refused::Busy);
        }
        // 256-bit cryptographic entropy, not an operational capacity or timing choice.
        let mut random = [0_u8; 32];
        getrandom::fill(&mut random).map_err(|_| Refused::Unavailable)?;
        let nonce = kyubi_fs::hex::encode(&random);
        let hash: [u8; 32] = Sha256::digest(nonce.as_bytes()).into();
        if pending.contains_key(&hash) {
            return Err(Refused::Unavailable);
        }
        pending.insert(
            hash,
            Pending {
                provider: provider.clone(),
                from_ms: now_ms,
                until_ms,
            },
        );
        Ok(Challenge { nonce })
    }
    /// Consume exactly one local attempt, verify the signed ID token, then map a local caller.
    /// Every admitted attempt is consumed even on refusal. Busy does not consume an attempt.
    /// Successful output is identity only: it grants no command signature or approval.
    pub fn verify(
        &self,
        provider: &Name,
        nonce: &str,
        raw: &str,
        now: Time,
    ) -> Result<Caller, Refused> {
        self.fresh(now.monotonic_ms)?;
        let _check = Check::acquire(&self.checks, self.limits.checks_in_flight.get())?;
        // The entropy size is fixed by begin; do not hash an unbounded callback string.
        if nonce.len() != 32 * 2 {
            return Err(Refused::Challenge);
        }
        let hash: [u8; 32] = Sha256::digest(nonce.as_bytes()).into();
        let attempt = self
            .challenges
            .lock()
            .map_err(|_| Refused::Unavailable)?
            .remove(&hash)
            .ok_or(Refused::Challenge)?;
        if &attempt.provider != provider
            || now.monotonic_ms < attempt.from_ms
            || now.monotonic_ms >= attempt.until_ms
        {
            return Err(Refused::Challenge);
        }
        let issuer = self.providers.get(provider).ok_or(Refused::Policy)?;
        let subject = token::subject(
            raw,
            nonce,
            &issuer.provider,
            &issuer.keys,
            &self.limits,
            now,
        )?;
        issuer
            .people
            .get(&subject)
            .cloned()
            .ok_or(Refused::Unmapped)
    }
}
#[cfg(test)]
mod tests;
