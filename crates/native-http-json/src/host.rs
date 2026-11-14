//! Host side of the generic reader: credential headers, the optional login
//! step, one request per page and visible refusals. Credentials are resolved
//! here only, never in the plugin process. Uses the shared fixed-origin read
//! transport (GET, or the POST query a profile declares); nothing here names
//! a vendor.
use crate::{Header, Login, Method, RestSettings, Stage};
use kyubi_ingest_json::{
    business_reader::Limits,
    http_read::{DeclaredBody, HttpReadConfig, HttpReadTransport, TrustRoots},
    plugin::read::{ReadMethod, ReadPlan},
};
use serde_json::{Value, json};

/// Resolves a `provider:name` reference to its value.
pub type Resolve<'a> = dyn FnMut(&str) -> Result<String, String> + 'a;

/// Resolve headers; plain values pass through, references are resolved here.
pub fn headers(list: &[Header], resolve: &mut Resolve) -> Result<Vec<(String, String)>, String> {
    list.iter()
        .map(|header| {
            let value = match (&header.value, &header.reference, &header.basic) {
                (Some(value), None, None) => value.clone(),
                (None, Some(reference), None) => {
                    let secret = credential(reference, resolve)?;
                    match &header.prefix {
                        Some(prefix) => format!("{prefix} {secret}"),
                        None => secret,
                    }
                }
                (None, None, Some(basic)) => kyubi_http_authorization::basic(
                    &credential(&basic.user, resolve)?,
                    &credential(&basic.password, resolve)?,
                )?,
                _ => return Err(format!("Header {} is ambiguous", header.name)),
            };
            if value.chars().any(char::is_control) {
                return Err(format!("Header {} holds a control character", header.name));
            }
            Ok((header.name.clone(), value))
        })
        .collect()
}

/// Resolve one reference, naming it (never its value) when it cannot be.
fn credential(reference: &str, resolve: &mut Resolve) -> Result<String, String> {
    resolve(reference).map_err(|e| {
        format!("Missing credential {reference}: provide it before collecting; no request was made ({e})")
    })
}

/// A connected source: the transport every data request uses.
pub struct Session {
    /// Fixed-origin transport at the data base address.
    pub transport: HttpReadTransport,
    /// Base address of the data requests.
    pub base: String,
}

fn transport(
    base: &str,
    headers: Vec<(String, String)>,
    limits: &Limits,
    method: Method,
) -> Result<HttpReadTransport, String> {
    let read_body = match method {
        Method::Get => None,
        Method::Post => Some(DeclaredBody {
            method: ReadMethod::Post,
            content_type: "application/json".into(),
        }),
    };
    configured_transport(base, headers, limits.http, true, read_body).map_err(|e| e.to_string())
}

/// Construct one fixed-origin GET transport for records or signals.
pub fn fixed_transport(
    base: &str,
    headers: Vec<(String, String)>,
    limits: kyubi_ingest_json::http_read::HttpReadLimits,
    allow_loopback_http: bool,
) -> Result<HttpReadTransport, kyubi_ingest_json::http_read::HttpReadError> {
    configured_transport(base, headers, limits, allow_loopback_http, None)
}
fn configured_transport(
    base: &str,
    headers: Vec<(String, String)>,
    limits: kyubi_ingest_json::http_read::HttpReadLimits,
    allow_loopback_http: bool,
    read_body: Option<DeclaredBody>,
) -> Result<HttpReadTransport, kyubi_ingest_json::http_read::HttpReadError> {
    HttpReadTransport::new(
        HttpReadConfig {
            base_url: base.into(),
            headers,
            allow_loopback_http,
            trust: TrustRoots::System,
            read_body,
        },
        limits,
    )
}

/// Explain a non-success status: the profile's documented message, or the
/// bare status. Nothing is retried.
pub fn refused(settings: &RestSettings, status: u16, stage: Stage) -> String {
    match settings.refusal(status, stage) {
        Some(message) => format!(
            "HTTP {status}: {message}. Nothing was retried and no unconfirmed page was accepted"
        ),
        None => format!(
            "The far side answered HTTP {status}; nothing was retried and no unconfirmed page was accepted"
        ),
    }
}

/// The address every later call goes to, from the login answer.
pub fn server_base(endpoint: &str, server: Option<&str>, login: &Login) -> Result<String, String> {
    let Some(server) = server else {
        return Ok(endpoint.into());
    };
    if server.is_empty()
        || server
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || "?#@\\%".contains(c))
    {
        return Err("Login answered a malformed server address".into());
    }
    let after = match (
        server.strip_prefix("https://"),
        server.strip_prefix("http://"),
    ) {
        (Some(after), _) => after,
        // Plain HTTP only when the endpoint itself is (the loopback simulator);
        // the shared transport further requires a numeric loopback address.
        (None, Some(after)) if endpoint.starts_with("http://") => after,
        _ => return Err("Login answered a server address that is not HTTPS".into()),
    };
    let end = after.find('/').unwrap_or(after.len());
    let origin = &server[..server.len() - after.len() + end];
    if !login.servers.is_empty()
        && !login
            .servers
            .iter()
            .any(|allowed| allowed.trim_end_matches('/') == origin)
    {
        return Err(format!(
            "Login answered server {} which is not in the profile's allowed servers",
            crate::shown(origin)
        ));
    }
    if login
        .server_path
        .iter()
        .any(|s| s.is_empty() || matches!(s.as_str(), "." | "..") || s.contains(['/', '\\', '%']))
    {
        return Err("Invalid server path".into());
    }
    let mut base = server.trim_end_matches('/').to_owned();
    base.push('/');
    for segment in &login.server_path {
        base.push_str(segment);
        base.push('/');
    }
    Ok(base)
}

/// Connect: resolve headers, run the login step if the profile has one, and
/// open the transport at the data address.
pub fn connect(
    runtime: &tokio::runtime::Runtime,
    settings: &RestSettings,
    endpoint: &str,
    limits: &Limits,
    resolve: &mut Resolve,
) -> Result<Session, String> {
    if let Some(suffix) = &settings.endpoint_suffix
        && !endpoint.ends_with(suffix.as_str())
    {
        return Err(format!(
            "Endpoint must end in {suffix}: this profile speaks that API directory only"
        ));
    }
    let _guard = runtime.enter();
    let fixed = headers(&settings.headers, resolve)?;
    let Some(login) = &settings.login else {
        return Ok(Session {
            transport: transport(endpoint, fixed, limits, settings.method)?,
            base: endpoint.into(),
        });
    };
    let mut first = fixed.clone();
    first.extend(headers(&login.headers, resolve)?);
    let gate = transport(endpoint, first, limits, Method::Get)?;
    let plan = ReadPlan::decode(json!({"path":login.path,"query":[]}), limits.plan)
        .map_err(|e| e.to_string())?;
    let response = runtime
        .block_on(gate.read(&plan))
        .map_err(|e| format!("Login request failed: {e}"))?;
    if response.ensure_success().is_err() {
        return Err(format!(
            "Login refused. {}",
            refused(settings, response.status, Stage::Login)
        ));
    }
    let answer: Value =
        serde_json::from_slice(&response.body).map_err(|_| "Login answer is not JSON")?;
    if let Some(accept) = &login.accept {
        accept
            .check(&answer)
            .map_err(|e| format!("Login refused: {e}"))?;
    }
    let token = answer
        .pointer(&login.token)
        .and_then(Value::as_str)
        .ok_or("Login answer holds no token")?;
    let server = match login.server.as_str() {
        "" => None,
        pointer => Some(
            answer
                .pointer(pointer)
                .and_then(Value::as_str)
                .ok_or("Login answer holds no server address")?,
        ),
    };
    let base = server_base(endpoint, server, login)?;
    let mut later = fixed;
    later.push((
        "Authorization".into(),
        kyubi_http_authorization::bearer(token)?,
    ));
    Ok(Session {
        transport: transport(&base, later, limits, settings.method)?,
        base,
    })
}

/// One data request for a validated plan (GET, or the profile's POST query
/// with the planned body); never retried.
pub async fn fetch(
    session: &Session,
    settings: &RestSettings,
    plan: &ReadPlan,
) -> Result<Vec<u8>, String> {
    let response = session
        .transport
        .read(plan)
        .await
        .map_err(|e| e.to_string())?;
    if response.ensure_success().is_err() {
        return Err(refused(settings, response.status, Stage::Read));
    }
    let root: Value =
        serde_json::from_slice(&response.body).map_err(|_| "The far side answered no JSON")?;
    if let Some(accept) = &settings.accept {
        accept
            .check(&root)
            .map_err(|e| format!("Page refused: {e}"))?;
    }
    Ok(response.body)
}
