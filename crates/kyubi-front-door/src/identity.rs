//! Resolve references once; retain only fixed-size token hashes and configured identities.
use crate::settings::{Settings, StartError};
use kyubi_core::credentials::CredentialProvider;
use kyubi_engine_api::{Caller, Error, Name};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use subtle::ConstantTimeEq;
struct Binding {
    hash: [u8; 32],
    caller: Caller,
    slot: usize,
}
pub(crate) struct Identities {
    bindings: Vec<Binding>,
    anonymous: Option<(Caller, usize)>,
    slots: usize,
}
impl Identities {
    pub fn capture(
        settings: &Settings,
        provider: &dyn CredentialProvider,
    ) -> Result<Self, StartError> {
        let mut people = BTreeMap::<Option<Name>, usize>::new();
        let mut bindings = Vec::new();
        for identity in &settings.identities {
            provider
                .validate(&identity.reference)
                .map_err(|_| StartError::Identity)?;
            let secret = provider
                .resolve(&identity.reference, settings.limits.token_bytes)
                .map_err(|_| StartError::Identity)?;
            let _validated = zeroize::Zeroizing::new(
                kyubi_http_authorization::bearer(secret.expose())
                    .map_err(|_| StartError::Identity)?,
            );
            let hash: [u8; 32] = Sha256::digest(secret.expose().as_bytes()).into();
            if bindings
                .iter()
                .any(|b: &Binding| bool::from(b.hash.ct_eq(&hash)))
            {
                return Err(StartError::Identity);
            }
            let next = people.len();
            let slot = *people.entry(Some(identity.person.clone())).or_insert(next);
            bindings.push(Binding {
                hash,
                caller: Caller {
                    person: Some(identity.person.clone()),
                    role: Some(identity.role.clone()),
                },
                slot,
            });
        }
        let anonymous = if settings.login_required {
            None
        } else {
            let slot = people.len();
            people.insert(None, slot);
            Some((
                Caller {
                    person: None,
                    role: settings.anonymous_role.clone(),
                },
                slot,
            ))
        };
        if people.len() > settings.limits.max_people.get() {
            return Err(StartError::Settings);
        }
        Ok(Self {
            slots: people.len(),
            bindings,
            anonymous,
        })
    }
    pub fn slots(&self) -> usize {
        self.slots
    }
    pub fn caller(&self, headers: &axum::http::HeaderMap) -> Result<(Caller, usize), Error> {
        let mut values = headers.get_all(axum::http::header::AUTHORIZATION).iter();
        let Some(value) = values.next() else {
            return self.anonymous.clone().ok_or(Error::Unauthorized);
        };
        if values.next().is_some() {
            return Err(Error::InvalidRequest);
        }
        let value = value.to_str().map_err(|_| Error::Unauthorized)?;
        let (scheme, token) = value.split_once(' ').ok_or(Error::Unauthorized)?;
        if !scheme.eq_ignore_ascii_case("Bearer") {
            return Err(Error::Unauthorized);
        }
        let _validated = zeroize::Zeroizing::new(
            kyubi_http_authorization::bearer(token).map_err(|_| Error::Unauthorized)?,
        );
        let hash: [u8; 32] = Sha256::digest(token.as_bytes()).into();
        let mut found = None;
        for binding in &self.bindings {
            if bool::from(binding.hash.ct_eq(&hash)) {
                found = Some((binding.caller.clone(), binding.slot));
            }
        }
        found.ok_or(Error::Unauthorized)
    }
}
