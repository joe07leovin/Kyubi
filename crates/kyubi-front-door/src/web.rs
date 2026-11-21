//! The embedded web app: fixed files compiled into the binary, served without reading a disk
//! or calling out. App files hold no plant data, so they need no login; every view the app
//! shows comes through the guarded API with the person's token.
use axum::{
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};

include!(concat!(env!("OUT_DIR"), "/web_assets.rs"));

/// Same-origin only: no script, style, font or call may come from anywhere else. Frames only
/// from this origin: the visualisers' pages.
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; font-src 'self'; connect-src 'self'; frame-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

/// A visualiser's page: sandboxed even when opened on its own (scripts only, an opaque origin:
/// no cookies, storage or access to the screen), no network at all, framed only by the screen.
const VISUALISER_POLICY: &str = "sandbox allow-scripts; default-src 'none'; script-src 'self'; style-src 'self'; img-src data:; font-src 'self'; connect-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'self'";

/// Where installed visualisers' pages are served from.
const VISUALISERS: &str = "/visualisers/";

/// Whether a GET path belongs to the app rather than the API.
pub(crate) fn is_app(path: &str) -> bool {
    path != "/health"
        && !path.starts_with("/v1/")
        && path != "/v1"
        && !path.contains('%')
        && !path.contains('\\')
        && !path.split('/').any(|s| matches!(s, "." | ".."))
}

/// Exact file, else the app's entry page for its own screen paths.
pub(crate) fn serve(path: &str) -> Response {
    // A missing asset or visualiser is a plain 404, never the app's page in its place.
    let found = FILES.iter().find(|(name, ..)| *name == path).or_else(|| {
        (!path.starts_with("/assets/") && !path.starts_with(VISUALISERS))
            .then(|| FILES.iter().find(|(name, ..)| *name == "/index.html"))
            .flatten()
    });
    let mut response = match found {
        Some((_, kind, bytes)) => {
            ([(header::CONTENT_TYPE, *kind)], *bytes).into_response()
        }
        None if FILES.is_empty() => (
            StatusCode::SERVICE_UNAVAILABLE,
            [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
            "The web app is not part of this build. Build it (npm --prefix web run build), then build Kyubi again.",
        )
            .into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    };
    let headers = response.headers_mut();
    let policy = if path.starts_with(VISUALISERS) && path.ends_with(".html") {
        VISUALISER_POLICY
    } else {
        POLICY
    };
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(policy),
    );
    if path.starts_with("/assets/") {
        // Static scripts and styles, no plant data: a sandboxed visualiser (an opaque origin)
        // loads its module scripts in CORS mode, so they may be read from any origin.
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_ORIGIN,
            HeaderValue::from_static("*"),
        );
    }
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(response: &Response, name: header::HeaderName) -> Option<String> {
        response
            .headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
    }

    #[test]
    fn a_visualiser_page_is_sandboxed_without_network_and_framed_only_here() {
        let page = serve("/visualisers/trend/index.html");
        let policy = header(&page, header::CONTENT_SECURITY_POLICY).unwrap_or_default();
        for part in [
            "sandbox allow-scripts;",
            "connect-src 'none'",
            "frame-ancestors 'self'",
            "form-action 'none'",
        ] {
            assert!(policy.contains(part), "{part} in {policy}");
        }
        assert!(!policy.contains("allow-same-origin"), "{policy}");
        // The screen itself may frame only this origin and is framed by nobody.
        let app = header(&serve("/"), header::CONTENT_SECURITY_POLICY).unwrap_or_default();
        assert!(
            app.contains("frame-src 'self'") && app.contains("frame-ancestors 'none'"),
            "{app}"
        );
    }

    #[test]
    fn a_removed_or_unknown_visualiser_is_not_found_never_the_app() {
        let missing = serve("/visualisers/removed/index.html");
        assert!(
            missing.status() == StatusCode::NOT_FOUND
                || missing.status() == StatusCode::SERVICE_UNAVAILABLE,
            "{}",
            missing.status()
        );
    }
}
