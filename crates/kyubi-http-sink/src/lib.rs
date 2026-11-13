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
pub fn client(policy: &kyubi_core::adapter_sink::DeliveryPolicy) -> Result<reqwest::Client, Error> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_millis(
            policy.ack_timeout_ms.get(),
        ))
        .build()
        .map_err(|_| Error::Protocol)
}
/// Require an actual final 2xx confirmation, not a transport queue receipt.
pub async fn confirmed(request: reqwest::RequestBuilder) -> Result<(), Error> {
    let response = request.send().await.map_err(|_| Error::Protocol)?;
    if !response.status().is_success() {
        return Err(Error::Protocol);
    }
    Ok(())
}
