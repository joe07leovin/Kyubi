//! The people policy (`people.toml` beside the configuration; shipped defaults in
//! config/people.toml, which a test holds equal to [`Policy::default`]).

/// Who may use `kyubi people` on this box.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LocalAdmin {
    /// Root, or an elevated Administrator.
    #[default]
    Root,
    /// Also the service's own account (a container, `kubectl exec`): weaker, and said so.
    ServiceAccount,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Policy {
    /// How long a reset link lives, in milliseconds.
    pub code_life_ms: i64,
    /// Longest typed code taken, in bytes; longer is refused unread.
    pub code_typed_bytes: usize,
    /// Wrong tries of one name before a wait begins.
    pub tries: u32,
    /// The first wait, doubled for each further wrong try.
    pub wait_base_ms: i64,
    /// The longest wait.
    pub wait_max_ms: i64,
    /// A name's wrong tries are forgotten after this long without one.
    pub forget_after_ms: i64,
    /// Wrong tries from one address in one window.
    pub address_tries: u32,
    /// The window of the address limit.
    pub window_ms: i64,
    /// Password hashes running at once.
    pub hash_slots: usize,
    /// Redeems from one address in one window.
    pub redeem_per_address: u32,
    /// Redeems from the whole box in one window.
    pub redeem_per_box: u32,
    /// The window of the redeem limits.
    pub redeem_window_ms: i64,
    /// Most names and addresses the limits remember at once.
    pub limits_max: usize,
    /// Shortest password, in characters.
    pub password_chars: usize,
    /// Longest password, in bytes.
    pub password_bytes: usize,
    /// Longest name, in characters.
    pub name_chars: usize,
    /// Most people in the store.
    pub people_max: usize,
    /// Largest store file read, in bytes.
    pub state_bytes: usize,
    /// Largest frame on the local channel, in bytes.
    pub frame_bytes: usize,
    /// How long one request on the local channel may take, in milliseconds.
    pub deadline_ms: u64,
    /// Who may use `kyubi people`.
    pub local_admin: LocalAdmin,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            code_life_ms: 3_600_000,
            code_typed_bytes: 32,
            tries: 5,
            wait_base_ms: 30_000,
            wait_max_ms: 900_000,
            forget_after_ms: 1_800_000,
            address_tries: 20,
            window_ms: 60_000,
            hash_slots: 2,
            redeem_per_address: 10,
            redeem_per_box: 60,
            redeem_window_ms: 60_000,
            limits_max: 10_000,
            password_chars: 12,
            password_bytes: 256,
            name_chars: 64,
            people_max: 10_000,
            state_bytes: 4 * 1024 * 1024,
            frame_bytes: 4096,
            deadline_ms: 5000,
            local_admin: LocalAdmin::Root,
        }
    }
}

impl Policy {
    /// The policy in `text` (people.toml).
    ///
    /// # Errors
    /// The text is not valid, or a value is out of range.
    pub fn parse(text: &str) -> Result<Self, String> {
        let policy: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        policy.checked()
    }

    fn checked(self) -> Result<Self, String> {
        let ok = self.code_life_ms > 0
            && self.tries > 0
            && self.wait_base_ms > 0
            && self.wait_max_ms >= self.wait_base_ms
            && self.window_ms > 0
            && self.redeem_window_ms > 0
            && self.hash_slots > 0
            && self.redeem_per_address > 0
            && self.redeem_per_box > 0
            && self.limits_max > 0
            && self.frame_bytes >= 256
            && self.deadline_ms > 0
            && self.password_chars >= 8;
        ok.then_some(self)
            .ok_or_else(|| "a people.toml value is out of range".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_policy_file_equals_the_defaults() {
        let shipped = Policy::parse(include_str!("../../../../config/people.toml")).expect("valid");
        assert_eq!(shipped, Policy::default());
    }

    #[test]
    fn an_unknown_key_or_a_zero_limit_is_refused() {
        assert!(Policy::parse("surprise = 1").is_err());
        assert!(Policy::parse("hash_slots = 0").is_err());
        assert!(Policy::parse("wait_base_ms = 10\nwait_max_ms = 5").is_err());
    }
}
