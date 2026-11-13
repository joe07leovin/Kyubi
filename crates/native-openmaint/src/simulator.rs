//! Loopback-only disposable CMDBuild-v3-shaped server; not an openMAINT
//! installation. It reads its record file on every request and never writes.
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Directory the simulator serves, as a real installation would under its
/// web application path.
pub const PREFIX: &str = "/openmaint/services/rest/v3/";

/// Bind a numeric loopback address and serve until stopped.
pub async fn simulate(address: &str, record: &Path, session: &str) -> Result<(), String> {
    let address: std::net::SocketAddr = address.parse().map_err(|_| "Invalid simulator address")?;
    if !address.ip().is_loopback() {
        return Err("Simulator requires loopback".into());
    }
    let listener = tokio::net::TcpListener::bind(address)
        .await
        .map_err(|e| e.to_string())?;
    println!(
        "READY http://{}{PREFIX}",
        listener.local_addr().map_err(|e| e.to_string())?
    );
    serve(listener, record, session, Arc::default()).await
}

/// Existing-listener variant for race-free tests. `requests` counts every
/// request received, so tests can prove nothing is retried.
pub async fn serve(
    listener: tokio::net::TcpListener,
    record: &Path,
    session: &str,
    requests: Arc<AtomicUsize>,
) -> Result<(), String> {
    let limits = crate::policy()?;
    loop {
        let (mut stream, _) = listener.accept().await.map_err(|e| e.to_string())?;
        requests.fetch_add(1, Ordering::SeqCst);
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
            let (status, body) = respond(
                &String::from_utf8_lossy(&header),
                record,
                session,
                limits.http.response_bytes.get(),
            );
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
            stream
                .write_all(body.as_bytes())
                .await
                .map_err(|e| e.to_string())
        };
        let _ = tokio::time::timeout(
            std::time::Duration::from_millis(limits.http.timeout_ms.get()),
            exchange,
        )
        .await;
    }
}

const FAILED: &str = "{\"success\":false}";

fn respond(header: &str, record: &Path, session: &str, budget: usize) -> (&'static str, String) {
    let mut lines = header.split("\r\n");
    let mut request = lines.next().unwrap_or_default().split(' ');
    let (Some("GET"), Some(target), Some("HTTP/1.1")) =
        (request.next(), request.next(), request.next())
    else {
        return ("405 Method Not Allowed", FAILED.into());
    };
    let presented = lines
        .filter_map(|line| line.split_once(':'))
        .find_map(|(name, value)| {
            name.eq_ignore_ascii_case(crate::cmdbuild::SESSION_HEADER)
                .then(|| value.trim())
        });
    if presented != Some(session) {
        return ("401 Unauthorized", FAILED.into());
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let Some(route) = path.strip_prefix(PREFIX) else {
        return ("404 Not Found", FAILED.into());
    };
    let name = match route.split('/').collect::<Vec<_>>()[..] {
        ["classes", name, "cards"] | ["processes", name, "instances"] => name,
        _ => return ("404 Not Found", FAILED.into()),
    };
    let mut start = 0usize;
    let mut limit = usize::MAX;
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        match key {
            "start" => match value.parse() {
                Ok(value) => start = value,
                Err(_) => return ("400 Bad Request", FAILED.into()),
            },
            "limit" => match value.parse() {
                Ok(value) => limit = value,
                Err(_) => return ("400 Bad Request", FAILED.into()),
            },
            _ => {}
        }
    }
    match page(record, name, start, limit, budget) {
        Some(body) => ("200 OK", body),
        None => ("500 Internal Server Error", FAILED.into()),
    }
}

/// Records whose `_type` equals the requested class/process, in file order.
fn page(record: &Path, name: &str, start: usize, limit: usize, budget: usize) -> Option<String> {
    let text = std::fs::read_to_string(record).ok()?;
    if text.len() > budget {
        return None;
    }
    let root: &serde_json::value::RawValue = serde_json::from_str(&text).ok()?;
    let all = if root.get().starts_with('[') {
        crate::canonical::items(root).ok()?
    } else {
        vec![root]
    };
    let matching: Vec<_> = all
        .into_iter()
        .filter(|value| {
            crate::canonical::pairs(value).is_ok_and(|fields| {
                fields.iter().any(|(key, value)| {
                    key == "_type" && crate::canonical::text(value).as_deref() == Some(name)
                })
            })
        })
        .collect();
    let data: Vec<&str> = matching
        .iter()
        .skip(start)
        .take(limit)
        .map(|value| value.get())
        .collect();
    Some(format!(
        "{{\"success\":true,\"data\":[{}],\"meta\":{{\"total\":{}}}}}",
        data.join(","),
        matching.len()
    ))
}
