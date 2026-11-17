//! The embedded web app: fixed files compiled into the binary, served without reading a disk
//! or calling out. App files hold no plant data, so they need no login; every view the app
//! shows comes through the guarded API with the person's token.
use axum::{
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};

include!(concat!(env!("OUT_DIR"), "/web_assets.rs"));

/// Same-origin only: no script, style, font or call may come from anywhere else.
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; font-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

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
    let found = FILES.iter().find(|(name, ..)| *name == path).or_else(|| {
        (!path.starts_with("/assets/"))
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
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(POLICY),
    );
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
