//! The kinds table check, shared by the build (which loads `config/kinds.toml`) and the crate.

/// One row of the kinds table: a listed code, its kind's name and the crate that owns it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row<'a> {
    /// Code in the frame.
    pub code: u8,
    /// Name of the kind.
    pub name: &'a str,
    /// Crate that encodes and decodes the kind.
    pub owner: &'a str,
}

/// Refuses a table that repeats a code or a name, lists a frame code, or leaves a field empty.
///
/// # Errors
/// The reason the table is refused.
pub fn check(rows: &[Row<'_>], frame_codes: [u8; 2]) -> Result<(), String> {
    if frame_codes[0] == frame_codes[1] {
        return Err(format!("frame codes collide at {}", frame_codes[0]));
    }
    for (i, row) in rows.iter().enumerate() {
        if frame_codes.contains(&row.code) {
            return Err(format!("code {} is a frame code, not a kind", row.code));
        }
        if row.name.is_empty() || row.owner.is_empty() {
            return Err(format!("code {} has an empty name or owner", row.code));
        }
        if let Some(other) = rows[..i]
            .iter()
            .find(|o| o.code == row.code || o.name == row.name)
        {
            return Err(format!(
                "kinds {} ({}) and {} ({}) collide",
                other.name, other.code, row.name, row.code
            ));
        }
    }
    Ok(())
}
