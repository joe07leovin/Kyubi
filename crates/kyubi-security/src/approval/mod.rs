//! Write approvals that nothing on the box can forge (hole 63). The trust root is the admins' own
//! security keys: the approval policy (who holds which key, who may approve which targets, how
//! many approvers each needs) is valid only with their signatures, and every request, approval,
//! refusal and kill-switch clear is a signature the gateway checks with `ring` against that
//! policy. A file, a package or a broker can carry a signature but can never make one.
//!
//! Built here, with no WebAuthn or CBOR crate: a bounded CBOR reader ([`cbor`]), COSE keys
//! ([`cose`]), assertion checks ([`webauthn`]), registration ([`registration`]), the signed
//! policy chain ([`policy`]), the digests people sign ([`digest`]) and the sealed trust records
//! with the state rebuilt from them ([`trust`]).
pub mod cbor;
pub mod cose;
pub mod digest;
pub mod ownership;
pub mod policy;
pub mod registration;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
pub mod trust;
pub mod webauthn;

#[cfg(test)]
mod tests;
