//! Fixed v1 route and response vocabulary shared by host client and listener.
pub(crate) const OBSERVATIONS_PATH: &str = "/business/v1/observations";
pub(crate) const ACCEPTED_NEW: u16 = 201;
pub(crate) const ACCEPTED_DUPLICATE: u16 = 200;
pub(crate) const REVISION_CONFLICT: u16 = 409;
/// Frozen v1 credential representation ceiling, preserved from the existing validator.
pub(crate) const TOKEN_MAX_BYTES: usize = 256;

pub(crate) fn valid_token(value: &str) -> bool {
    const MIN_BYTES: usize = 32;
    (MIN_BYTES..=TOKEN_MAX_BYTES).contains(&value.len())
        && value.bytes().all(|b| b.is_ascii_graphic())
}
