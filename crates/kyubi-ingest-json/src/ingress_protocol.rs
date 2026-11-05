//! Fixed v1 route and response vocabulary shared by host client and listener.
pub(crate) const OBSERVATIONS_PATH: &str = "/business/v1/observations";
pub(crate) const ACCEPTED_NEW: u16 = 201;
pub(crate) const ACCEPTED_DUPLICATE: u16 = 200;
pub(crate) const REVISION_CONFLICT: u16 = 409;

pub(crate) fn valid_token(value: &str) -> bool {
    const MIN_BYTES: usize = 32;
    const MAX_BYTES: usize = 256;
    (MIN_BYTES..=MAX_BYTES).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_graphic())
}
