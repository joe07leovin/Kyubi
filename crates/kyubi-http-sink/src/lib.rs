//! HTTP-family destination mechanics; package profiles own vendor paths and fields.
use kyubi_sink_process::Error;
/// Validate a reviewed HTTP URL without credentials, queries or redirects.
pub fn endpoint(value: &str) -> Result<reqwest::Url, Error> {
    let url = reqwest::Url::parse(value).map_err(|_| Error::Protocol)?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(Error::Protocol);
    }
    Ok(url)
}
/// Verified TLS, bounded operation deadline, and no redirect credential forwarding.
///
/// # Errors
/// Returns client construction failures with their transport cause.
pub fn client(
    policy: &kyubi_adapter_contract::adapter_sink::DeliveryPolicy,
) -> Result<reqwest::Client, Error> {
    builder(policy).build().map_err(Error::cause)
}
/// Capture HTTP timeout and redirect policy before adding package-owned authentication.
pub fn builder(
    policy: &kyubi_adapter_contract::adapter_sink::DeliveryPolicy,
) -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_millis(
            policy.ack_timeout_ms.get(),
        ))
}
/// Require an actual final 2xx confirmation, not a transport queue receipt.
pub async fn confirmed(request: reqwest::RequestBuilder) -> Result<(), Error> {
    let response = request.send().await.map_err(|_error| {
        #[cfg(feature = "test-diagnostics")]
        eprintln!("HTTP transport: {:?}", _error.without_url());
        Error::Protocol
    })?;
    if !response.status().is_success() {
        #[cfg(feature = "test-diagnostics")]
        eprintln!("HTTP refusal: {}", response.status());
        return Err(Error::Protocol);
    }
    Ok(())
}

/// A confirmed HTTP response could not be admitted.
#[derive(Debug, thiserror::Error)]
pub enum ResponseError {
    /// Transport/TLS error; the original causal chain remains available.
    #[error("HTTP exchange failed: {0}")]
    Transport(#[from] reqwest::Error),
    /// An HTTP refusal is not confirmation.
    #[error("HTTP destination refused the request with status {0}")]
    Status(reqwest::StatusCode),
    /// Declared or streamed response exceeds the captured byte allowance.
    #[error("HTTP response exceeds its configured byte budget")]
    Budget,
}
/// Read a confirmed response without allowing either content length or chunking to bypass its cap.
///
/// # Errors
/// Returns the transport cause, a non-success HTTP status, or a response byte budget refusal.
pub async fn confirmed_body(
    request: reqwest::RequestBuilder,
    limit: std::num::NonZeroUsize,
) -> Result<Vec<u8>, ResponseError> {
    let mut response = request.send().await?;
    if !response.status().is_success() {
        return Err(ResponseError::Status(response.status()));
    }
    if response
        .content_length()
        .is_some_and(|n| n > limit.get() as u64)
    {
        return Err(ResponseError::Budget);
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if chunk.len() > limit.get().saturating_sub(body.len()) {
            return Err(ResponseError::Budget);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}
