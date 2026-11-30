//! A write gateway's point declarations and the parts of its settings file a screen may show.
//! The gateway owns the file and every rule about it (crates/kyubi-gateway); this module only
//! holds the point's shape, shared by the gateway and the screens, and reads the declared points
//! and the write log's folder, never the gateway's credentials or launch settings.
use serde::{Deserialize, Serialize};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

/// One point a gateway may write, with its limits.
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct WritePoint {
    /// The name requests use.
    pub alias: String,
    /// The source (device) the point belongs to.
    pub device: String,
    /// The device's endpoint.
    pub endpoint: String,
    /// The point's address at the device.
    pub address: String,
    /// The unit the point's values are in, when it declares one; shown with the value and part
    /// of what an approver signs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// What the point holds: a payload encoding's name (`i16be`, `u32be`, `f32be`, `bool`…);
    /// `i16be` when not given. Its values, limits and read-back follow it.
    #[serde(default = "default_datatype")]
    pub datatype: String,
    /// Smallest value a write may set.
    pub minimum: f64,
    /// Largest value a write may set.
    pub maximum: f64,
    /// Largest change from the value read just before.
    pub max_step: f64,
    /// How long a request stays valid.
    pub ttl_ms: u32,
    /// Oldest reading a write may be judged against.
    pub observation_age_ms: u32,
    /// How long sending may take.
    pub write_timeout_ms: u32,
    /// How long the read-back confirmation may take.
    pub confirmation_timeout_ms: u32,
    /// Approvals this point takes per second, at most (`4` when not given).
    #[serde(default = "default_writes_per_s")]
    pub writes_per_s: u32,
    /// The process value this set point drives: its address on the same device. With it, a
    /// written value is also checked for being reached.
    #[serde(default)]
    pub pv: Option<String>,
    /// What the process value holds; the set point's `datatype` when not given.
    #[serde(default)]
    pub pv_datatype: Option<String>,
    /// How far the process value may stay from the target and still count as reached.
    #[serde(default)]
    pub tolerance: f64,
    /// How long after the read-back the process value has to come within tolerance.
    #[serde(default)]
    pub settle_ms: u32,
    /// Raise an alarm when the process value did not follow.
    #[serde(default)]
    pub alarm_not_reached: bool,
    /// The smallest step the device keeps, in the point's value (a device that rounds or scales
    /// what it is sent); none: what the datatype itself resolves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolution: Option<f64>,
    /// The source's deadband, in the point's value: a change smaller than it is never reported,
    /// so it is neither another writer nor a failed read-back. Shown beside the point.
    #[serde(default, skip_serializing_if = "zero")]
    pub deadband: f64,
    /// Tightens the point's one tolerance (compare before write, another writer, read-back);
    /// never below what the datatype and the device resolve, never above what they and the
    /// deadband give.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub readback_tolerance: Option<f64>,
    /// A business point (`datatype = "json"`): where the business reader records the records it
    /// creates, so the id the system gave is read back. With `settle_ms`, a created record not
    /// read back in that time is not reached.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record: Option<RecordBinding>,
}

/// Which business records a business point's read-back looks at: the reader's identity parts.
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RecordBinding {
    /// The reader's scope.
    pub scope: String,
    /// The reader's instance.
    pub instance: String,
    /// The kind of record the reader records it as (`cmdbuild.process.CorrectiveMaint`).
    pub entity_kind: String,
}
fn default_datatype() -> String {
    "i16be".into()
}
fn default_writes_per_s() -> u32 {
    4
}
#[allow(clippy::trivially_copy_pass_by_ref)] // serde's skip_serializing_if passes a reference
fn zero(value: &f64) -> bool {
    *value == 0.0
}

/// What a screen reads of a gateway's settings: its points and where it seals its writes.
#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct Declared {
    /// The gateway's edge.
    pub edge: String,
    /// The folder of its write log (absolute, as the gateway requires).
    pub write_dir: PathBuf,
    /// The points it may write.
    pub points: Vec<WritePoint>,
    /// The signed approval policy file the gateway takes its next version from. Who may ask
    /// and approve is that policy's to say, never this file's; a screen writes a version there
    /// only once the admins' signatures make it valid, and the gateway checks it again.
    #[serde(default)]
    pub approval_policy: Option<PathBuf>,
}

/// The file, in the gateway's policy archive (`<write_dir>.policies`), naming the policy in force.
pub const CURRENT_POLICY: &str = "current";

/// The file, beside [`CURRENT_POLICY`], naming the signed approval policy in force (hex digest).
pub const CURRENT_APPROVAL: &str = "current-approval";

/// The digest of the policy the gateway runs now, as it wrote it at its last start.
pub fn current_policy(write_dir: &Path) -> Option<String> {
    let path = write_dir.with_extension("policies").join(CURRENT_POLICY);
    let bytes = crate::input::read_bounded(&path, NonZeroUsize::new(128)?).ok()?;
    let text = std::str::from_utf8(&bytes).ok()?.trim();
    (text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit())).then(|| text.to_owned())
}

/// Read a gateway settings file's declared points; bounded by `limit` bytes.
///
/// # Errors
/// The file cannot be read, is not UTF-8 TOML, or does not declare points as the gateway does.
pub fn declared(path: &Path, limit: NonZeroUsize) -> Result<Declared, String> {
    let bytes = crate::input::read_bounded(path, limit)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let text =
        std::str::from_utf8(&bytes).map_err(|_| format!("{} is not UTF-8", path.display()))?;
    let declared: Declared =
        crate::input::parse_toml(text).map_err(|e| format!("{}: {e}", path.display()))?;
    if !declared.write_dir.is_absolute() {
        return Err(format!("{}: write_dir must be absolute", path.display()));
    }
    Ok(declared)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn the_declared_points_are_read_and_nothing_secret_is_kept() {
        let dir =
            std::env::temp_dir().join(format!("kyubi-gateway-declared-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("gateway.toml");
        let write_dir = if cfg!(windows) {
            "C:/kyubi/write"
        } else {
            "/kyubi/write"
        };
        std::fs::write(
            &path,
            format!(
                "edge = \"edge-a\"\nwrite_dir = \"{write_dir}\"\nusername = \"env:USER\"\npassword = \"env:SECRET\"\napproval_policy = \"{write_dir}.json\"\n[[points]]\nalias = \"speed-sp\"\ndevice = \"pump-1\"\nendpoint = \"127.0.0.1:1883\"\naddress = \"pump-1/speed_sp\"\nminimum = -100\nmaximum = 100\nmax_step = 10\nttl_ms = 30000\nobservation_age_ms = 60000\nwrite_timeout_ms = 5000\nconfirmation_timeout_ms = 5000\n"
            ),
        )
        .unwrap();
        let read = declared(&path, NonZeroUsize::new(64 * 1024).unwrap()).unwrap();
        assert_eq!(read.points.len(), 1);
        assert_eq!(
            (read.points[0].minimum, read.points[0].maximum),
            (-100.0, 100.0)
        );
        assert_eq!(
            read.approval_policy,
            Some(PathBuf::from(format!("{write_dir}.json")))
        );
        assert!(!format!("{read:?}").contains("SECRET"));
        std::fs::write(
            &path,
            "edge = \"e\"\nwrite_dir = \"relative\"\npoints = []\n",
        )
        .unwrap();
        assert!(declared(&path, NonZeroUsize::new(1024).unwrap()).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
