//! The broker's settings (`broker.toml`): its one listener, TLS, its users with what each may
//! publish and subscribe to, the leases it keeps, and its bounds.

use std::path::PathBuf;

/// `broker.toml`.
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// Where it listens, `host:port`.
    pub listen: String,
    /// Where it keeps what must survive a restart (each lease's highest generation).
    pub state_dir: PathBuf,
    /// TLS; required unless `plaintext_fixture`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls: Option<Tls>,
    /// Plain TCP, for a test's broker only.
    #[serde(default)]
    pub plaintext_fixture: bool,
    /// Its bounds.
    pub limits: Limits,
    /// Who may connect.
    pub users: Vec<User>,
    /// The leases it keeps.
    #[serde(default)]
    pub leases: Vec<LeaseName>,
}

/// `[tls]`.
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Tls {
    /// The certificate chain, PEM.
    pub certificate: PathBuf,
    /// A credential reference for the private key, PEM.
    pub private_key: String,
}

/// `[limits]`.
#[derive(Debug, Clone, Copy, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// Largest packet read or written.
    pub max_packet_bytes: usize,
    /// Connections at once.
    pub connections: usize,
    /// Longest topic name or filter.
    pub max_topic_bytes: usize,
    /// Most filters in one SUBSCRIBE.
    pub max_filters: usize,
    /// Most properties in one packet.
    pub max_properties: usize,
    /// Subscriptions one session holds.
    pub subscriptions: usize,
    /// Packets waiting to be sent to one session; a full one is disconnected.
    pub outbox: usize,
    /// QoS 1 messages sent to a session and not yet acknowledged.
    pub inflight: u16,
    /// Packets one connection may send in a second; more is a flood, disconnected.
    pub packets_per_second: u32,
    /// How long a new connection has to send its CONNECT, and to finish TLS, ms.
    pub connect_ms: u64,
    /// The longest keep alive granted, seconds.
    pub keep_alive_s: u16,
    /// The longest lease any box asks, ms (a restarted broker gives none for this long).
    pub longest_lease_ms: u64,
    /// Longest client identifier, bytes (MQTT lets a client choose any UTF-8 identifier).
    pub client_id_bytes: usize,
    /// Topics with a retained state kept at once (the latest value a new subscriber gets).
    pub retained_topics: usize,
    /// Bytes of retained payloads kept at once.
    pub retained_bytes: usize,
}

/// One `[[users]]`.
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct User {
    /// The user name.
    pub name: String,
    /// A credential reference for the password.
    pub password: String,
    /// What it may publish to: a topic prefix (whole segments: `plant` is `plant` and
    /// everything under it) or a filter (`plant/+/state`).
    #[serde(default)]
    pub publish: Vec<String>,
    /// What it may subscribe to: a topic prefix (whole segments) or a filter. A subscription is
    /// allowed when every topic it can match is inside one of these.
    #[serde(default)]
    pub subscribe: Vec<String>,
    /// The leases it may hold (by name).
    #[serde(default)]
    pub leases: Vec<String>,
}

/// One `[[leases]]`.
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct LeaseName {
    /// The lease's name (one site's writer).
    pub name: String,
}

/// Whether `topic` starts with `prefix` on whole segments (`a/b` covers `a/b` and `a/b/c`).
/// Whether `filter` is a valid MQTT topic filter: `+` alone in its level, `#` alone and last.
pub fn valid_filter(filter: &str) -> bool {
    let levels: Vec<&str> = filter.split('/').collect();
    !filter.is_empty()
        && levels.iter().enumerate().all(|(i, level)| {
            (!level.contains('+') || *level == "+")
                && (!level.contains('#') || (*level == "#" && i == levels.len() - 1))
        })
}

/// Whether `topic` matches `filter` (MQTT: `+` one level, `#` this level and all below). A topic
/// starting with `$` is never matched by a filter starting with a wildcard.
pub fn matches(filter: &str, topic: &str) -> bool {
    if topic.starts_with('$') && filter.starts_with(['+', '#']) {
        return false;
    }
    let mut topic_levels = topic.split('/');
    for level in filter.split('/') {
        match level {
            "#" => return true,
            "+" => {
                if topic_levels.next().is_none() {
                    return false;
                }
            }
            literal => {
                if topic_levels.next() != Some(literal) {
                    return false;
                }
            }
        }
    }
    topic_levels.next().is_none()
}

/// An access entry as a filter: a plain prefix means itself and everything under it.
fn entry_filters(entry: &str) -> [String; 2] {
    if entry.contains(['+', '#']) {
        [entry.to_owned(), entry.to_owned()]
    } else {
        [entry.to_owned(), format!("{entry}/#")]
    }
}

/// Whether `outer` covers every topic `inner` can match (filter containment, level by level).
fn covers(outer: &str, inner: &str) -> bool {
    let mut inner_levels = inner.split('/');
    for level in outer.split('/') {
        if level == "#" {
            return true;
        }
        match inner_levels.next() {
            None => return false,
            Some("#") => return false,
            Some(inner_level) => {
                if level != "+" && (inner_level == "+" || inner_level != level) {
                    return false;
                }
            }
        }
    }
    inner_levels.next().is_none()
}

/// Whether access `entries` allow `topic` (publish).
pub fn allows_topic(entries: &[String], topic: &str) -> bool {
    entries
        .iter()
        .flat_map(|e| entry_filters(e))
        .any(|f| matches(&f, topic))
}

/// Whether access `entries` allow subscribing to `filter`: every topic it can match is allowed.
pub fn allows_filter(entries: &[String], filter: &str) -> bool {
    entries
        .iter()
        .flat_map(|e| entry_filters(e))
        .any(|f| covers(&f, filter))
}

pub fn under(topic: &str, prefix: &str) -> bool {
    topic == prefix
        || topic
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// The lease topics: requests, each holder's answers, and the retained state.
pub mod topics {
    /// Where a holder asks about lease `name`.
    pub fn request(name: &str) -> String {
        format!("$kyubi/lease/{name}/request")
    }
    /// Where `user` is answered about lease `name`.
    pub fn answer(name: &str, user: &str) -> String {
        format!("$kyubi/lease/{name}/answer/{user}")
    }
    /// The retained state of lease `name`.
    pub fn state(name: &str) -> String {
        format!("$kyubi/lease/{name}/state")
    }
    /// Whether `topic` is one of the lease topics (the only ones with retained messages).
    pub fn is_lease(topic: &str) -> bool {
        topic.starts_with("$kyubi/lease/")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_match_by_level_and_rights_cover_what_a_filter_can_match() {
        for (filter, topic, expected) in [
            ("a/+/c", "a/b/c", true),
            ("a/+/c", "a/b/x/c", false),
            ("a/#", "a", true),
            ("a/#", "a/b/c", true),
            ("#", "a/b", true),
            ("#", "$kyubi/lease/x/state", false),
            ("+/b", "$x/b", false),
            ("a/b", "a/b", true),
            ("a/b", "a/b/c", false),
        ] {
            assert_eq!(matches(filter, topic), expected, "{filter} vs {topic}");
        }
        for (filter, valid) in [
            ("a/#", true),
            ("a/#/b", false),
            ("a/b#", false),
            ("a/+x", false),
            ("+", true),
            ("", false),
        ] {
            assert_eq!(valid_filter(filter), valid, "{filter}");
        }
        let rights = ["plant".to_owned(), "site/+/state".to_owned()];
        for (filter, allowed) in [
            ("plant/#", true),
            ("plant/+/flow", true),
            ("plant", true),
            ("#", false),
            ("+/flow", false),
            ("site/a/state", true),
            ("site/+/state", true),
            ("site/#", false),
            ("other/x", false),
        ] {
            assert_eq!(allows_filter(&rights, filter), allowed, "{filter}");
        }
        assert!(allows_topic(&rights, "plant/a/b"));
        assert!(allows_topic(&rights, "site/x/state"));
        assert!(!allows_topic(&rights, "site/x/other"));
    }
}
