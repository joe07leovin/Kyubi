//! The existing sandbox request envelope, shared by all document readers.
use crate::Settings;
const PREFIX: usize = std::mem::size_of::<u32>();
pub(crate) fn input(settings: &Settings, bytes: &[u8]) -> Vec<u8> {
    let bounds = serde_json::to_vec(settings).unwrap_or_default();
    let mut out = Vec::with_capacity(PREFIX + bounds.len() + bytes.len());
    out.extend_from_slice(
        &u32::try_from(bounds.len())
            .unwrap_or(u32::MAX)
            .to_be_bytes(),
    );
    out.extend_from_slice(&bounds);
    out.extend_from_slice(bytes);
    out
}
pub(crate) fn request(input: &[u8]) -> Result<(Settings, &[u8]), String> {
    let prefix: [u8; PREFIX] = input
        .get(..PREFIX)
        .ok_or("no bounds")?
        .try_into()
        .map_err(|_| "no bounds")?;
    let end = PREFIX
        .checked_add(u32::from_be_bytes(prefix) as usize)
        .ok_or("no bounds")?;
    let settings = serde_json::from_slice(input.get(PREFIX..end).ok_or("no bounds")?)
        .map_err(|e| e.to_string())?;
    Ok((settings, input.get(end..).unwrap_or(&[])))
}
