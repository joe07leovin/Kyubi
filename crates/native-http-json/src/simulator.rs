//! Loopback record system shaped by a profile's own settings: the same list
//! path, method, paging fields, records pointer, position fields and login a
//! profile reads, so a profile folder needs no simulator code. It serves the
//! records of an editable file and never changes anything else.
use crate::{Method, Paging, Place, RestSettings, policy};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// Token the simulator issues at login and then requires as Bearer.
pub const TOKEN: &str = "simulated-session-token";
const RECORDS: &str = "@@KYUBI-SIMULATED-RECORDS@@";

/// The `simulator` part of a profile's `profile.json`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shape {
    /// Path below the address where the endpoint starts, e.g. `maximo/`.
    #[serde(default)]
    pub base: String,
    /// Status of a data request with missing or wrong credentials.
    #[serde(default)]
    pub refused_status: Option<u16>,
    /// Body sent with that status.
    #[serde(default)]
    pub refused_body: Option<Value>,
}

/// What the loopback stand-in serves and requires.
pub struct Simulator {
    /// The profile settings it answers.
    pub settings: RestSettings,
    /// Address shape.
    pub shape: Shape,
    /// Editable record file (one object or an array).
    pub record: PathBuf,
    /// Optional fixed records appended after `record`.
    pub also: Option<PathBuf>,
    /// Exact headers every data request must carry (resolved values).
    pub headers: Vec<(String, String)>,
    /// Exact headers the login must carry; then data needs `Bearer TOKEN`.
    pub login: Vec<(String, String)>,
    /// Requests received, so a test can prove nothing was retried.
    pub requests: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

/// Bind a numeric loopback address and serve until stopped.
pub async fn simulate(address: &str, simulator: Simulator) -> Result<(), String> {
    let address: std::net::SocketAddr = address.parse().map_err(|_| "Invalid simulator address")?;
    if !address.ip().is_loopback() {
        return Err("Simulator requires loopback".into());
    }
    let listener = tokio::net::TcpListener::bind(address)
        .await
        .map_err(|e| e.to_string())?;
    println!(
        "READY http://{}/{}",
        listener.local_addr().map_err(|e| e.to_string())?,
        simulator.shape.base
    );
    serve(listener, simulator).await
}

/// Existing-listener variant for race-free disposable tests.
pub async fn serve(listener: tokio::net::TcpListener, simulator: Simulator) -> Result<(), String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let limits = policy()?;
    let address = listener.local_addr().map_err(|e| e.to_string())?;
    loop {
        let (mut stream, _) = listener.accept().await.map_err(|e| e.to_string())?;
        simulator
            .requests
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let exchange = async {
            let mut header = Vec::new();
            loop {
                if header.len() >= limits.http.response_header_bytes.get() {
                    return Err("Simulator request budget".to_owned());
                }
                header.push(stream.read_u8().await.map_err(|e| e.to_string())?);
                if header.ends_with(b"\r\n\r\n") {
                    break;
                }
            }
            let length = std::str::from_utf8(&header)
                .ok()
                .and_then(|text| {
                    text.split("\r\n").find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse::<usize>().ok())?
                    })
                })
                .unwrap_or(0);
            if length > limits.http.response_bytes.get() {
                return Err("Simulator request budget".to_owned());
            }
            let mut body = vec![0; length];
            stream
                .read_exact(&mut body)
                .await
                .map_err(|e| e.to_string())?;
            let (status, body) = simulator.respond(&address.to_string(), &header, &body);
            stream
                .write_all(
                    format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    )
                    .as_bytes(),
                )
                .await
                .map_err(|e| e.to_string())?;
            stream.write_all(&body).await.map_err(|e| e.to_string())
        };
        let _ = tokio::time::timeout(
            std::time::Duration::from_millis(limits.http.timeout_ms.get()),
            exchange,
        )
        .await;
    }
}

const BAD: &str = "400 Bad Request";

fn reason(status: u16) -> &'static str {
    match status {
        401 => "401 Unauthorized",
        403 => "403 Forbidden",
        405 => "405 Method Not Allowed",
        _ => "400 Bad Request",
    }
}

/// Set `value` at an RFC 6901 pointer, creating objects on the way.
fn put(root: &mut Value, pointer: &str, value: Value) -> Result<(), &'static str> {
    if pointer.is_empty() {
        *root = value;
        return Ok(());
    }
    let mut at = root;
    let tokens: Vec<String> = pointer
        .strip_prefix('/')
        .ok_or(BAD)?
        .split('/')
        .map(|t| t.replace("~1", "/").replace("~0", "~"))
        .collect();
    for (index, token) in tokens.iter().enumerate() {
        if !at.is_object() {
            *at = json!({});
        }
        let map = at.as_object_mut().ok_or(BAD)?;
        if index + 1 == tokens.len() {
            map.insert(token.clone(), value);
            return Ok(());
        }
        at = map.entry(token.clone()).or_insert_with(|| json!({}));
    }
    Ok(())
}

impl Simulator {
    fn respond(&self, address: &str, head: &[u8], body: &[u8]) -> (&'static str, Vec<u8>) {
        match self.answer(address, head, body) {
            Ok(body) => ("200 OK", body),
            Err((status, body)) => (status, body),
        }
    }

    fn refuse(&self) -> (&'static str, Vec<u8>) {
        let status = self.shape.refused_status.unwrap_or(401);
        let body = self
            .shape
            .refused_body
            .as_ref()
            .map(|b| b.to_string().into_bytes())
            .unwrap_or_default();
        (reason(status), body)
    }

    fn answer(
        &self,
        address: &str,
        head: &[u8],
        body: &[u8],
    ) -> Result<Vec<u8>, (&'static str, Vec<u8>)> {
        let bad = || (BAD, Vec::new());
        let text = std::str::from_utf8(head).map_err(|_| bad())?;
        let mut lines = text.split("\r\n");
        let (method, target) = lines
            .next()
            .and_then(|line| line.strip_suffix(" HTTP/1.1"))
            .and_then(|line| line.split_once(' '))
            .ok_or_else(bad)?;
        let sent: Vec<(String, String)> = lines
            .filter_map(|line| {
                let (name, value) = line.split_once(':')?;
                Some((name.trim().to_ascii_lowercase(), value.trim().to_owned()))
            })
            .collect();
        let carries = |required: &[(String, String)]| {
            required.iter().all(|(name, value)| {
                sent.iter()
                    .any(|(n, v)| n.eq_ignore_ascii_case(name) && v == value)
            })
        };
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let base = format!("/{}", self.shape.base);
        let rest = path
            .strip_prefix(&base)
            .ok_or(("404 Not Found", Vec::new()))?;
        let segments: Vec<String> = if rest.is_empty() {
            vec![]
        } else {
            rest.split('/').map(str::to_owned).collect()
        };
        let mut list = Vec::new();
        if let Some(login) = &self.settings.login {
            if segments == login.path {
                if method != "GET" {
                    return Err(("405 Method Not Allowed", Vec::new()));
                }
                if !carries(&self.login) {
                    return Err((
                        "401 Unauthorized",
                        json!({"valid":false,"message":"Login refused","token":null})
                            .to_string()
                            .into_bytes(),
                    ));
                }
                let mut answer = json!({});
                if let Some(accept) = &login.accept {
                    put(&mut answer, &accept.pointer, accept.equals.clone()).map_err(|_| bad())?;
                    if let Some(message) = &accept.message {
                        put(&mut answer, message, json!("")).map_err(|_| bad())?;
                    }
                }
                put(&mut answer, &login.token, json!(TOKEN)).map_err(|_| bad())?;
                if !login.server.is_empty() {
                    let server = format!("http://{address}{}", base.trim_end_matches('/'));
                    put(&mut answer, &login.server, json!(server)).map_err(|_| bad())?;
                }
                return Ok(answer.to_string().into_bytes());
            }
            list.extend(login.server_path.iter().cloned());
        }
        let expected = match self.settings.method {
            Method::Get => "GET",
            Method::Post => "POST",
        };
        if method != expected {
            return Err(("405 Method Not Allowed", Vec::new()));
        }
        let bearer = format!("Bearer {TOKEN}");
        if !carries(&self.headers)
            || (self.settings.login.is_some()
                && !sent
                    .iter()
                    .any(|(n, v)| n == "authorization" && *v == bearer))
        {
            return Err(self.refuse());
        }
        list.extend(self.settings.list_path().map_err(|_| bad())?);
        if segments != list {
            return Err(("404 Not Found", Vec::new()));
        }
        // Request fields: query pairs, or the top-level fields of the body.
        let query = crate::parse_query(query).map_err(|_| bad())?;
        let fields: serde_json::Map<String, Value> = match self.settings.method {
            Method::Get => query.iter().map(|(n, v)| (n.clone(), json!(v))).collect(),
            Method::Post => match serde_json::from_slice(body) {
                Ok(Value::Object(map)) => map,
                _ => return Err(bad()),
            },
        };
        // The fixed parts of the plan must arrive unchanged on a first request
        // (a next link carries the server's own query).
        let continued = matches!(self.settings.paging, Paging::NextLink { .. })
            && query.iter().any(|(n, _)| n == "cursor");
        let fixed = if continued {
            vec![]
        } else {
            self.settings.fixed_query().map_err(|_| bad())?
        };
        for (name, value) in fixed {
            if query.iter().find(|(n, _)| *n == name).map(|(_, v)| v) != Some(&value) {
                return Err(bad());
            }
        }
        if let Some(template) = &self.settings.body {
            let filled = self.settings.fill(template).map_err(|_| bad())?;
            for (name, value) in filled.as_object().ok_or_else(bad)? {
                if fields.get(name) != Some(value) {
                    return Err(bad());
                }
            }
        }
        let number = |name: &str, place: Place| -> Result<Option<usize>, (&'static str, Vec<u8>)> {
            let value = match place {
                Place::Query => fields.get(name).and_then(Value::as_str).map(str::to_owned),
                Place::Body => fields
                    .get(name)
                    .and_then(Value::as_u64)
                    .map(|n| n.to_string()),
            };
            value
                .map(|v| v.parse::<usize>().map_err(|_| bad()))
                .transpose()
        };
        let mut records =
            load(&self.record).map_err(|_| ("500 Internal Server Error", Vec::new()))?;
        if let Some(also) = &self.also {
            records.extend(load(also).map_err(|_| ("500 Internal Server Error", Vec::new()))?);
        }
        let total = records.len();
        let mut envelope = json!({});
        let (start, count) = match &self.settings.paging {
            Paging::None => (0, total),
            Paging::NextLink { next, .. } => {
                let start = number("cursor", Place::Query)?.unwrap_or(0);
                if start + 2 < total {
                    let link = format!("/{}?cursor={}", path.trim_start_matches('/'), start + 2);
                    put(&mut envelope, next, json!(link)).map_err(|_| bad())?;
                }
                (start, 2)
            }
            Paging::Page {
                page_param,
                size_param,
                first,
                position,
                more,
                send_first,
                place,
                ..
            } => {
                let page = match number(page_param, *place)? {
                    Some(page) => page,
                    None if !send_first => *first as usize,
                    None => return Err(bad()),
                };
                let size = number(size_param, *place)?
                    .filter(|s| *s >= 1)
                    .ok_or_else(bad)?;
                let index = page.checked_sub(*first as usize).ok_or_else(bad)?;
                if let Some(position) = position {
                    put(&mut envelope, position, json!(page)).map_err(|_| bad())?;
                }
                let start = index.saturating_mul(size);
                if let Some(more) = more
                    && start.saturating_add(size) < total
                {
                    let link = format!("http://localhost{path}?{page_param}={}", page + 1);
                    put(&mut envelope, more, json!({"href": link})).map_err(|_| bad())?;
                }
                (start, size)
            }
            Paging::Offset {
                offset_param,
                limit_param,
                position,
                total: stated,
                place,
                ..
            } => {
                let offset = number(offset_param, *place)?.ok_or_else(bad)?;
                let limit = number(limit_param, *place)?
                    .filter(|l| *l >= 1)
                    .ok_or_else(bad)?;
                if let Some(position) = position {
                    put(&mut envelope, position, json!(offset)).map_err(|_| bad())?;
                }
                if let Some(stated) = stated {
                    put(&mut envelope, stated, json!(total)).map_err(|_| bad())?;
                }
                (offset, limit)
            }
        };
        if let Some(accept) = &self.settings.accept {
            put(&mut envelope, &accept.pointer, accept.equals.clone()).map_err(|_| bad())?;
            if let Some(message) = &accept.message {
                put(&mut envelope, message, json!("")).map_err(|_| bad())?;
            }
        }
        let pointer = self.settings.records_pointer().map_err(|_| bad())?;
        put(&mut envelope, &pointer, json!(RECORDS)).map_err(|_| bad())?;
        let page = records
            .iter()
            .skip(start)
            .take(count)
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(",");
        let text =
            envelope
                .to_string()
                .replacen(&format!("\"{RECORDS}\""), &format!("[{page}]"), 1);
        Ok(text.into_bytes())
    }
}

/// Exact record slices of a file holding one object or an array of objects.
pub fn load(path: &Path) -> Result<Vec<String>, String> {
    use std::io::Read;
    let limit = policy()?.http.response_bytes.get();
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|e| e.to_string())?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > limit {
        return Err("Record file exceeds the budget".into());
    }
    let text = std::str::from_utf8(&bytes)
        .map_err(|e| e.to_string())?
        .trim();
    if text.starts_with('[') {
        let items: Vec<&serde_json::value::RawValue> =
            serde_json::from_str(text).map_err(|e| e.to_string())?;
        Ok(items.into_iter().map(|raw| raw.get().to_owned()).collect())
    } else {
        let raw: &serde_json::value::RawValue =
            serde_json::from_str(text).map_err(|e| e.to_string())?;
        Ok(vec![raw.get().to_owned()])
    }
}
