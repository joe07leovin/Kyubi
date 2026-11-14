//! `Authorization` header values built from resolved credentials. Values are
//! checked so a credential can never smuggle a header break into a request.
use base64::Engine as _;

/// HTTP Basic (RFC 7617): `Basic base64(user ":" password)`. The user must be
/// non-empty and hold no colon; neither part may hold control characters.
pub fn basic(user: &str, password: &str) -> Result<String, String> {
    if user.is_empty()
        || user.contains(':')
        || user.chars().chain(password.chars()).any(char::is_control)
    {
        return Err("Invalid Basic credential".into());
    }
    Ok(format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!("{user}:{password}"))
    ))
}

/// Bearer token (RFC 6750): non-empty, no whitespace or control characters.
pub fn bearer(token: &str) -> Result<String, String> {
    if token.is_empty() || token.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("Invalid bearer credential".into());
    }
    Ok(format!("Bearer {token}"))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn rfc_examples_and_refusals() {
        // RFC 7617 section 2.
        assert_eq!(
            basic("Aladdin", "open sesame").unwrap(),
            "Basic QWxhZGRpbjpvcGVuIHNlc2FtZQ=="
        );
        assert_eq!(basic("a", "").unwrap(), "Basic YTo=");
        assert!(basic("a:b", "c").is_err());
        assert!(basic("", "c").is_err());
        assert!(basic("a", "c\n").is_err());
        assert_eq!(bearer("abc.def").unwrap(), "Bearer abc.def");
        assert!(bearer("abc def").is_err());
        assert!(bearer("").is_err());
    }
}
