//! JetStream domains. A server joined to another as a leaf node keeps its own JetStream
//! under its own domain; a stream that lives in another domain is reached through that
//! domain's API prefix `$JS.<domain>.API.` instead of `$JS.API.`, which always means the
//! JetStream of the server the client is connected to. Ordinary publishes are not
//! prefixed: a stream in another domain stores a message published at the leaf when it
//! captures the subject, and its acknowledgement names the domain it was stored in.
//! The client prefix, the simulators' routing and their acknowledgements all live here.

/// An optional JetStream domain; `local()` (an empty setting) is the connected server's own.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Domain(Option<String>);

/// How a simulated server configured with a domain treats one published subject.
#[derive(Debug, PartialEq, Eq)]
pub enum Api<'a> {
    /// A JetStream API request for this domain: the part after the API prefix.
    Request(&'a str),
    /// A JetStream API request nobody here answers: the plain prefix while a domain is
    /// configured (the leaf's own JetStream does not hold the stream) or another domain.
    Unanswered,
    /// Not a JetStream API subject.
    Message,
}

impl Domain {
    /// The connected server's own JetStream (`$JS.API.`).
    pub fn local() -> Self {
        Self(None)
    }
    /// An empty setting is the local JetStream; otherwise one subject token without
    /// dots, wildcards, separators or whitespace (`_` is reserved by the server for "no
    /// domain"). `None` when the text is not a domain name.
    pub fn parse(text: &str) -> Option<Self> {
        if text.is_empty() {
            return Some(Self::local());
        }
        let valid = text != "_"
            && !text.chars().any(|c| {
                c.is_whitespace() || c.is_control() || matches!(c, '.' | '*' | '>' | '/' | '\\')
            });
        valid.then(|| Self(Some(text.to_owned())))
    }
    /// The configured domain name, when one is set.
    pub fn name(&self) -> Option<&str> {
        self.0.as_deref()
    }
    /// Full API subject for `request`, for example `STREAM.INFO.plant`.
    pub fn api(&self, request: &str) -> String {
        match &self.0 {
            Some(domain) => format!("$JS.{domain}.API.{request}"),
            None => format!("$JS.API.{request}"),
        }
    }
    /// Server side: which API, if any, `subject` addresses for a server in this domain.
    /// Without a domain only the plain prefix is answered; with one only its own prefix.
    pub fn route<'a>(&self, subject: &'a str) -> Api<'a> {
        if let Some(request) = subject.strip_prefix(&self.api("")) {
            return Api::Request(request);
        }
        let mut tokens = subject.splitn(4, '.');
        // `$JS.API.…` or `$JS.<domain>.API.…`.
        let api = matches!(
            (tokens.next(), tokens.next(), tokens.next()),
            (Some("$JS"), Some("API"), _) | (Some("$JS"), Some(_), Some("API"))
        );
        if api { Api::Unanswered } else { Api::Message }
    }
    /// Server side: the JetStream publish acknowledgement for a stored message, naming
    /// the domain when one is configured, as a real server does.
    pub fn acknowledgement(
        &self,
        stream: &str,
        sequence: u64,
        duplicate: bool,
    ) -> serde_json::Value {
        let mut ack = serde_json::json!({"stream": stream, "seq": sequence});
        if let Some(domain) = &self.0 {
            ack["domain"] = domain.as_str().into();
        }
        if duplicate {
            ack["duplicate"] = true.into();
        }
        ack
    }
    /// Client side: an acknowledgement naming `announced` (empty when it names none)
    /// confirms a store in this domain. Without a configured domain any store counts,
    /// as before domains were configurable.
    pub fn confirms(&self, announced: &str) -> bool {
        self.0.as_deref().is_none_or(|domain| domain == announced)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    #[test]
    fn prefixes_routes_and_acknowledgements_follow_the_domain() {
        let local = Domain::parse("").unwrap();
        assert_eq!(local, Domain::local());
        assert_eq!(local.name(), None);
        assert_eq!(local.api("STREAM.INFO.plant"), "$JS.API.STREAM.INFO.plant");
        let hub = Domain::parse("hub").unwrap();
        assert_eq!(hub.name(), Some("hub"));
        assert_eq!(
            hub.api("CONSUMER.MSG.NEXT.plant.C1"),
            "$JS.hub.API.CONSUMER.MSG.NEXT.plant.C1"
        );
        for invalid in ["a.b", "hub*", ">", "a b", "_", "a/b"] {
            assert_eq!(Domain::parse(invalid), None, "{invalid}");
        }

        assert_eq!(
            local.route("$JS.API.STREAM.INFO.plant"),
            Api::Request("STREAM.INFO.plant")
        );
        assert_eq!(
            local.route("$JS.hub.API.STREAM.INFO.plant"),
            Api::Unanswered
        );
        assert_eq!(
            hub.route("$JS.hub.API.STREAM.INFO.plant"),
            Api::Request("STREAM.INFO.plant")
        );
        assert_eq!(hub.route("$JS.API.STREAM.INFO.plant"), Api::Unanswered);
        assert_eq!(hub.route("$JS.leaf.API.STREAM.INFO.plant"), Api::Unanswered);
        assert_eq!(hub.route("plant.line1"), Api::Message);
        assert_eq!(hub.route("$JS.ACK.plant.C1.1.2.3.4.0"), Api::Message);

        assert_eq!(
            local.acknowledgement("evidence", 3, false),
            serde_json::json!({"stream": "evidence", "seq": 3})
        );
        assert_eq!(
            hub.acknowledgement("evidence", 3, true),
            serde_json::json!({"stream": "evidence", "seq": 3, "domain": "hub", "duplicate": true})
        );
        assert!(local.confirms(""));
        assert!(local.confirms("hub"));
        assert!(hub.confirms("hub"));
        assert!(!hub.confirms(""));
        assert!(!hub.confirms("leaf"));
    }
}
