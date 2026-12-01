//! Contract, load, failure and hostile-input tests of the shared HTTP mechanics against the
//! in-process test server.
#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]
use kyubi_credentials::{CredentialError, CredentialProvider, SecretValue};
use kyubi_http_common::{
    Error,
    auth::Auth,
    client::{Body, Client, ClientConfig, Method, Request},
    paging::{PageFacts, Paging, parse_link},
    retry::{MonotonicClock, retry_after},
    secret::Secrets,
    settings::HttpSettings,
    template::{FormEscape, Position, Template},
    test_support::{Reply, TestServer},
};
use kyubi_retry::Clock;
use std::{
    collections::BTreeMap,
    num::NonZeroUsize,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

pub const SETTINGS: &str = include_str!("../settings.toml");
const PASSWORD: &str = "s3cr3t-Pa55word";
const TOKEN: &str = "tok-ABCDEF123456";

struct Map(BTreeMap<String, String>);
impl CredentialProvider for Map {
    fn validate(&self, reference: &str) -> Result<(), CredentialError> {
        kyubi_credentials::reference_parts(reference)?;
        if reference.starts_with("env:") {
            Ok(())
        } else {
            Err(CredentialError::Reference)
        }
    }
    fn resolve(
        &self,
        reference: &str,
        limit: NonZeroUsize,
    ) -> Result<SecretValue, CredentialError> {
        let value = self.0.get(reference).ok_or(CredentialError::Unavailable)?;
        SecretValue::new(value.clone(), limit)
    }
}

fn secrets() -> Secrets {
    let map = [
        ("env:USER", "alice"),
        ("env:PASSWORD", PASSWORD),
        ("env:TOKEN", TOKEN),
        ("env:KEY", "key-ZYX987"),
        ("env:CLIENT", "client-1"),
        ("env:CLIENT_SECRET", PASSWORD),
    ]
    .into_iter()
    .map(|(a, b)| (a.to_owned(), b.to_owned()))
    .collect();
    Secrets::new(Arc::new(Map(map)), NonZeroUsize::new(4096).unwrap())
}

fn settings(change: impl FnOnce(&mut HttpSettings)) -> HttpSettings {
    let mut s = HttpSettings::from_toml(SETTINGS).unwrap();
    change(&mut s);
    s
}

fn client_with(
    server: &TestServer,
    auth: &str,
    change: impl FnOnce(&mut HttpSettings),
    clock: Arc<dyn Clock>,
) -> Result<Client, Error> {
    let auth: Auth = toml::from_str(auth).unwrap();
    Client::new(
        ClientConfig {
            base_url: server.url("/api/v1/"),
            allow_loopback_http: true,
            auth,
            headers: vec![("accept".into(), "application/octet-stream".into())],
            ..ClientConfig::default()
        },
        settings(change),
        &secrets(),
        clock,
    )
}

fn client(server: &TestServer) -> Client {
    client_with(
        server,
        "kind = \"none\"",
        |_| {},
        Arc::new(MonotonicClock::default()),
    )
    .unwrap()
}

fn get(path: &[&str]) -> Request {
    Request::new(Method::Get, path.iter().map(|s| s.to_string()).collect())
}

fn no_secret(text: &str) {
    for secret in [
        PASSWORD,
        TOKEN,
        "key-ZYX987",
        "YWxpY2U6czNjcjN0LVBhNTV3b3Jk",
    ] {
        assert!(!text.contains(secret), "secret leaked into: {text}");
    }
}

// ---------- secrets ----------

#[test]
fn an_inline_secret_is_refused_when_settings_are_read() {
    for inline in [
        "kind = \"bearer\"\ntoken = \"tok-ABCDEF123456\"",
        "kind = \"basic\"\nuser = \"env:USER\"\npassword = \"s3cr3t Pa55word\"",
        "kind = \"bearer\"\ntoken = \"\"",
    ] {
        let error = toml::from_str::<Auth>(inline).unwrap_err().to_string();
        no_secret(&error);
    }
}

#[tokio::test]
async fn secrets_never_appear_in_debug_errors_or_display() {
    let server = TestServer::start(|_| Reply::status(401)).await;
    for auth in [
        "kind = \"basic\"\nuser = \"env:USER\"\npassword = \"env:PASSWORD\"",
        "kind = \"bearer\"\ntoken = \"env:TOKEN\"",
        "kind = \"api_key\"\nname = \"key\"\nplace = \"query\"\nvalue = \"env:KEY\"",
    ] {
        let parsed: Auth = toml::from_str(auth).unwrap();
        no_secret(&format!("{parsed:?}"));
        let client =
            client_with(&server, auth, |_| {}, Arc::new(MonotonicClock::default())).unwrap();
        no_secret(&format!("{client:?}"));
        let response = client.send(&get(&["x"])).await.unwrap();
        no_secret(&format!("{response:?}"));
        let error = response.success().unwrap_err();
        no_secret(&format!("{error} {error:?}"));
    }
    // A missing secret names the reference, never a value.
    let error = client_with(
        &server,
        "kind = \"bearer\"\ntoken = \"env:MISSING\"",
        |_| {},
        Arc::new(MonotonicClock::default()),
    )
    .unwrap_err();
    assert_eq!(error, Error::Secret("env:MISSING".into()));
    // An unsupported provider scheme is refused before anything is sent.
    let error = client_with(
        &server,
        "kind = \"bearer\"\ntoken = \"vault:x\"",
        |_| {},
        Arc::new(MonotonicClock::default()),
    )
    .unwrap_err();
    assert_eq!(error, Error::Secret("vault:x".into()));
    assert_eq!(server.count(), 3);
}

// ---------- auth ----------

#[tokio::test]
async fn basic_bearer_and_api_keys_reach_the_far_side() {
    let server = TestServer::start(|_| Reply::ok("text/plain", "ok")).await;
    let clock: Arc<dyn Clock> = Arc::new(MonotonicClock::default());
    let cases = [
        (
            "kind = \"basic\"\nuser = \"env:USER\"\npassword = \"env:PASSWORD\"",
            ("authorization", "Basic YWxpY2U6czNjcjN0LVBhNTV3b3Jk"),
        ),
        (
            "kind = \"bearer\"\ntoken = \"env:TOKEN\"",
            ("authorization", "Bearer tok-ABCDEF123456"),
        ),
        (
            "kind = \"api_key\"\nname = \"x-api-key\"\nplace = \"header\"\nprefix = \"Token\"\nvalue = \"env:KEY\"",
            ("x-api-key", "Token key-ZYX987"),
        ),
    ];
    for (auth, (name, value)) in cases {
        let client = client_with(&server, auth, |_| {}, clock.clone()).unwrap();
        client.send(&get(&["a"])).await.unwrap().success().unwrap();
        assert_eq!(server.seen().last().unwrap().header(name), Some(value));
    }
    let client = client_with(
        &server,
        "kind = \"api_key\"\nname = \"api_key\"\nplace = \"query\"\nvalue = \"env:KEY\"",
        |_| {},
        clock.clone(),
    )
    .unwrap();
    client.send(&get(&["a"])).await.unwrap();
    let seen = server.seen().last().unwrap().clone();
    assert_eq!(seen.query_value("api_key").as_deref(), Some("key-ZYX987"));
    // A caller cannot set or shadow the key parameter.
    let mut request = get(&["a"]);
    request.query.push(("api_key".into(), "mine".into()));
    assert_eq!(client.send(&request).await.unwrap_err(), Error::Target);
    // Nor set the Authorization header when the connection authenticates.
    let bearer = client_with(&server, cases[1].0, |_| {}, clock).unwrap();
    let mut request = get(&["a"]);
    request
        .headers
        .push(("Authorization".into(), "Bearer other".into()));
    assert!(matches!(bearer.send(&request).await, Err(Error::Config(_))));
}

struct FakeClock(AtomicU64);
impl Clock for FakeClock {
    fn now(&self) -> Duration {
        Duration::from_millis(self.0.load(Ordering::SeqCst))
    }
}

fn oauth(server: &TestServer) -> String {
    format!(
        "kind = \"oauth2_client_credentials\"\ntoken_url = \"{}\"\nclient_id = \"env:CLIENT\"\nclient_secret = \"env:CLIENT_SECRET\"\nscope = \"read write\"",
        server.url("/oauth/token")
    )
}

/// A token endpoint and API on one server: tokens are `t1`, `t2`, ...; the API accepts only
/// tokens in `valid`.
fn token_server(
    expires_in: u64,
    valid: Arc<std::sync::Mutex<Vec<String>>>,
) -> impl Fn(&kyubi_http_common::test_support::Seen) -> Reply + Send + Sync {
    let issued = Arc::new(AtomicU64::new(0));
    move |seen| {
        if seen.path() == "/oauth/token" {
            assert_eq!(seen.method, "POST");
            assert!(String::from_utf8_lossy(&seen.body).contains("grant_type=client_credentials"));
            assert_eq!(
                seen.header("authorization"),
                Some("Basic Y2xpZW50LTE6czNjcjN0LVBhNTV3b3Jk")
            );
            let n = issued.fetch_add(1, Ordering::SeqCst) + 1;
            let token = format!("t{n}");
            valid.lock().unwrap().push(token.clone());
            return Reply::ok(
                "application/json",
                format!(
                    "{{\"access_token\":\"{token}\",\"token_type\":\"Bearer\",\"expires_in\":{expires_in}}}"
                ),
            );
        }
        let given = seen
            .header("authorization")
            .and_then(|h| h.strip_prefix("Bearer "))
            .unwrap_or_default();
        if valid.lock().unwrap().iter().any(|t| t == given) {
            Reply::ok("text/plain", given.to_owned())
        } else {
            Reply::status(401)
        }
    }
}

#[tokio::test]
async fn oauth2_token_is_cached_renewed_before_expiry_and_refetched_once_after_401() {
    let valid = Arc::new(std::sync::Mutex::new(Vec::new()));
    let server = TestServer::start(token_server(60, valid.clone())).await;
    let clock = Arc::new(FakeClock(AtomicU64::new(0)));
    let client = client_with(&server, &oauth(&server), |_| {}, clock.clone()).unwrap();
    for _ in 0..20 {
        let body = client
            .send(&get(&["a"]))
            .await
            .unwrap()
            .success()
            .unwrap()
            .body;
        assert_eq!(body, b"t1");
    }
    let tokens = |s: &TestServer| {
        s.seen()
            .iter()
            .filter(|r| r.path() == "/oauth/token")
            .count()
    };
    assert_eq!(tokens(&server), 1, "one token for twenty requests");
    // 59.5 s later the token is inside its renewal margin (1 s): a new one is fetched.
    clock.0.store(59_500, Ordering::SeqCst);
    assert_eq!(client.send(&get(&["a"])).await.unwrap().body, b"t2");
    assert_eq!(tokens(&server), 2);
    // The far side revokes every token: the client fetches once more, then gives the 401.
    valid.lock().unwrap().clear();
    let before = server.count();
    let response = client.send(&get(&["a"])).await.unwrap();
    assert_eq!(response.status, 200, "the fresh token t3 is accepted");
    assert_eq!(server.count() - before, 3, "401, token, retry");
}

#[tokio::test]
async fn an_expired_token_the_far_side_keeps_refusing_ends_as_401_after_one_renewal() {
    let server = TestServer::start(|seen| {
        if seen.path() == "/oauth/token" {
            Reply::ok(
                "application/json",
                "{\"access_token\":\"old\",\"token_type\":\"bearer\",\"expires_in\":3600}",
            )
        } else {
            Reply::status(401)
        }
    })
    .await;
    let client = client_with(
        &server,
        &oauth(&server),
        |_| {},
        Arc::new(MonotonicClock::default()),
    )
    .unwrap();
    let response = client.send(&get(&["a"])).await.unwrap();
    assert_eq!(response.status, 401);
    let paths: Vec<String> = server.seen().iter().map(|s| s.path().to_owned()).collect();
    assert_eq!(
        paths,
        ["/oauth/token", "/api/v1/a", "/oauth/token", "/api/v1/a"]
    );
}

#[tokio::test]
async fn hostile_token_answers_are_refused() {
    for answer in [
        "{\"access_token\":\"x\",\"token_type\":\"mac\"}".to_owned(),
        "{\"access_token\":\"a b\",\"token_type\":\"bearer\"}".to_owned(),
        "{\"access_token\":\"a\\r\\nX-Evil: 1\",\"token_type\":\"bearer\"}".to_owned(),
        "not json".to_owned(),
        format!(
            "{{\"access_token\":\"{}\",\"token_type\":\"bearer\"}}",
            "a".repeat(10_000)
        ),
    ] {
        let server = TestServer::start(move |seen| {
            if seen.path() == "/oauth/token" {
                Reply::ok("application/json", answer.clone())
            } else {
                Reply::ok("text/plain", "should not be reached")
            }
        })
        .await;
        let client = client_with(
            &server,
            &oauth(&server),
            |_| {},
            Arc::new(MonotonicClock::default()),
        )
        .unwrap();
        let error = client.send(&get(&["a"])).await.unwrap_err();
        assert!(matches!(error, Error::Auth(_)), "{error:?}");
        assert_eq!(server.count(), 1, "the API is never called without a token");
    }
}

// ---------- templates ----------

fn vars(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
}

#[test]
fn templates_parse_strictly() {
    for bad in ["{", "{}", "}", "{Name}", "{a b}", "x{a"] {
        assert!(Template::parse(bad).is_err(), "{bad}");
    }
    let t = Template::parse("{{literal}} {a}-{b_2}").unwrap();
    assert_eq!(t.names().collect::<Vec<_>>(), ["a", "b_2"]);
    assert_eq!(
        t.render(&vars(&[("a", "1"), ("b_2", "2")]), Position::Query)
            .unwrap(),
        "{literal} 1-2"
    );
    assert!(t.render(&vars(&[("a", "1")]), Position::Query).is_err());
    assert_eq!(Template::parse("{id}").unwrap().sole_variable(), Some("id"));
}

#[test]
fn hostile_values_cannot_leave_their_position() {
    let segment = Template::parse("{id}").unwrap();
    for bad in ["..", ".", "", "a\nb", "a\0"] {
        assert!(
            segment
                .render(&vars(&[("id", bad)]), Position::PathSegment)
                .is_err(),
            "{bad:?}"
        );
    }
    let header = Template::parse("Token {v}").unwrap();
    for bad in ["a\r\nX-Evil: 1", "a\nb", "é", "a\u{7f}", "x "] {
        assert!(
            header
                .render(&vars(&[("v", bad)]), Position::Header)
                .is_err(),
            "{bad:?}"
        );
    }
    let body = Template::parse("name={v}&fixed=1").unwrap();
    assert_eq!(
        body.render(&vars(&[("v", "a&fixed=2 x")]), Position::Body(&FormEscape))
            .unwrap(),
        "name=a%26fixed%3D2+x&fixed=1"
    );
}

#[tokio::test]
async fn hostile_path_and_query_values_stay_one_segment_and_one_value() {
    let server = TestServer::start(|_| Reply::ok("text/plain", "ok")).await;
    let client = client(&server);
    let segment = Template::parse("{id}")
        .unwrap()
        .render(
            &vars(&[("id", "../../admin?x=1#f%2e")]),
            Position::PathSegment,
        )
        .unwrap();
    let mut request = Request::new(Method::Get, vec!["cards".into(), segment]);
    request.query.push(("q".into(), "a&admin=1=2#x".into()));
    client.send(&request).await.unwrap();
    let seen = server.seen().pop().unwrap();
    assert_eq!(seen.path(), "/api/v1/cards/..%2F..%2Fadmin%3Fx=1%23f%252e");
    assert_eq!(seen.query(), [("q".to_owned(), "a&admin=1=2#x".to_owned())]);
    // Raw segments the caller builds by hand are checked too.
    for bad in ["..", ".", ""] {
        let request = Request::new(Method::Get, vec![bad.into()]);
        assert_eq!(client.send(&request).await.unwrap_err(), Error::Target);
    }
    // Reserved and broken headers are refused before anything is sent.
    let before = server.count();
    for (name, value) in [
        ("Host", "evil"),
        ("Content-Length", "1"),
        ("X-A", "a\r\nX-B: 1"),
        ("Bad Name", "x"),
    ] {
        let mut request = get(&["a"]);
        request.headers.push((name.into(), value.into()));
        assert!(client.send(&request).await.is_err(), "{name}");
    }
    assert_eq!(server.count(), before);
}

// ---------- every verb ----------

#[tokio::test]
async fn every_verb_is_sent_with_its_body() {
    let server = TestServer::start(|seen| {
        Reply::Http(
            200,
            vec![("x-verb".into(), seen.method.clone())],
            seen.body.clone(),
        )
    })
    .await;
    let client = client(&server);
    for method in [
        Method::Get,
        Method::Head,
        Method::Post,
        Method::Put,
        Method::Patch,
        Method::Delete,
    ] {
        let mut request = Request::new(method, vec!["r".into()]);
        if matches!(method, Method::Post | Method::Put | Method::Patch) {
            request.body = Some(Body {
                content_type: "text/plain".into(),
                bytes: b"payload".to_vec(),
            });
        }
        let response = client.send(&request).await.unwrap();
        let seen = server.seen().pop().unwrap();
        assert_eq!(seen.method, format!("{method:?}").to_uppercase());
        if request.body.is_some() {
            assert_eq!(seen.body, b"payload");
            assert_eq!(seen.header("content-type"), Some("text/plain"));
            assert_eq!(response.body, b"payload");
        }
    }
    let mut big = get(&["r"]);
    big.method = Some(Method::Post);
    big.body = Some(Body {
        content_type: "text/plain".into(),
        bytes: vec![b'x'; 70_000],
    });
    assert_eq!(
        client.send(&big).await.unwrap_err(),
        Error::Budget("request body")
    );
}

// ---------- paging ----------

fn counted(response: &kyubi_http_common::client::Response) -> Result<PageFacts, Error> {
    // Test format: "<items> <cursor>".
    let text = String::from_utf8_lossy(&response.body).to_string();
    let mut parts = text.split(' ');
    Ok(PageFacts {
        items: parts.next().unwrap_or("0").parse().unwrap_or(0),
        cursor: parts.next().map(str::to_owned),
    })
}

async fn walk(client: &Client, paging: &Paging) -> Result<usize, Error> {
    let mut pages = client.pages(get(&["list"]), paging, counted);
    let mut n = 0;
    while pages.next().await?.is_some() {
        n += 1;
    }
    Ok(n)
}

#[tokio::test]
async fn cursor_offset_page_and_link_paging_walk_a_thousand_pages() {
    const PAGES: u64 = 1000;
    let server = TestServer::start(|seen| {
        if let Some(c) = seen.query_value("cursor") {
            let n: u64 = c.trim_start_matches('c').parse().unwrap();
            let next = if n + 1 < PAGES {
                format!(" c{}", n + 1)
            } else {
                String::new()
            };
            return Reply::ok("text/plain", format!("10{next}"));
        }
        if let Some(offset) = seen.query_value("offset") {
            let offset: u64 = offset.parse().unwrap();
            let items = if offset / 10 + 1 < PAGES { 10 } else { 3 };
            return Reply::ok("text/plain", items.to_string());
        }
        if let Some(page) = seen.query_value("page") {
            let page: u64 = page.parse().unwrap();
            let items = if page < PAGES { 10 } else { 0 };
            return Reply::ok("text/plain", items.to_string());
        }
        if let Some(n) = seen.query_value("n") {
            let n: u64 = n.parse().unwrap();
            let link = if n + 1 < PAGES {
                vec![(
                    "link".into(),
                    format!(
                        "</api/v1/list?n={}>; rel=\"next\", </api/v1/list?n=0>; rel=first",
                        n + 1
                    ),
                )]
            } else {
                vec![]
            };
            return Reply::Http(200, link, b"10".to_vec());
        }
        if seen.target == "/api/v1/list" {
            // First cursor/link request: no position yet.
            return Reply::Http(
                200,
                vec![("link".into(), "<list?n=1>; rel=\"next\"".into())],
                b"10 c1".to_vec(),
            );
        }
        Reply::status(404)
    })
    .await;
    let client = client(&server);
    let cursor = Paging::Cursor {
        param: "cursor".into(),
    };
    assert_eq!(walk(&client, &cursor).await.unwrap(), PAGES as usize);
    let offset: Paging = toml::from_str(
        "style = \"offset\"\noffset_param = \"offset\"\nlimit_param = \"limit\"\nlimit = 10",
    )
    .unwrap();
    assert_eq!(walk(&client, &offset).await.unwrap(), PAGES as usize);
    let page: Paging = toml::from_str(
        "style = \"page\"\npage_param = \"page\"\nsize_param = \"size\"\nsize = 10\nfirst = 1",
    )
    .unwrap();
    assert_eq!(walk(&client, &page).await.unwrap(), PAGES as usize);
    assert_eq!(walk(&client, &Paging::Link).await.unwrap(), PAGES as usize);
    // The page budget is a setting: one page more than allowed is refused, not dropped.
    let small = client_with(
        &server,
        "kind = \"none\"",
        |s| s.limits.max_pages = NonZeroUsize::new(999).unwrap(),
        Arc::new(MonotonicClock::default()),
    )
    .unwrap();
    assert_eq!(
        walk(&small, &Paging::Link).await.unwrap_err(),
        Error::Budget("pages")
    );
}

#[tokio::test]
async fn hostile_paging_answers_are_refused() {
    let cases: Vec<(&str, Error)> = vec![
        (
            "<https://evil.example/api/v1/list?n=2>; rel=\"next\"",
            Error::Paging("the next link leaves the endpoint"),
        ),
        (
            "</other/list?n=2>; rel=\"next\"",
            Error::Paging("the next link leaves the endpoint"),
        ),
        (
            "<//evil.example/api/v1/x>; rel=next",
            Error::Paging("the next link leaves the endpoint"),
        ),
        (
            "/api/v1/list?n=2; rel=next",
            Error::Paging("malformed Link header"),
        ),
        (
            "</api/v1/list?n=2; rel=\"next",
            Error::Paging("malformed Link header"),
        ),
        (
            "</api/v1/a>; rel=next, </api/v1/b>; rel=next",
            Error::Paging("more than one next link"),
        ),
        (
            "</api/v1/list>; rel=\"next\"",
            Error::Paging("the far side repeated a page position"),
        ),
    ];
    for (link, expected) in cases {
        let link = link.to_owned();
        let server = TestServer::start(move |seen| {
            if seen.target == "/api/v1/list" && seen.query().is_empty() {
                Reply::Http(200, vec![("link".into(), link.clone())], b"1".to_vec())
            } else {
                Reply::Http(
                    200,
                    vec![("link".into(), "</api/v1/list>; rel=\"next\"".into())],
                    b"1".to_vec(),
                )
            }
        })
        .await;
        let error = walk(&client(&server), &Paging::Link).await.unwrap_err();
        assert_eq!(error, expected);
        assert!(server.count() <= 2);
    }
    // A cursor that repeats would loop for ever: refused.
    let server = TestServer::start(|_| Reply::ok("text/plain", "5 same")).await;
    let cursor = Paging::Cursor {
        param: "cursor".into(),
    };
    assert_eq!(
        walk(&client(&server), &cursor).await.unwrap_err(),
        Error::Paging("the far side repeated a page position")
    );
    assert!(parse_link("<a>; rel=\"next\"; title=\"x, y\"").is_ok());
    assert!(parse_link("<a> garbage").is_err());
    assert!(parse_link("<a>; =x").is_err());
}

// ---------- retry ----------

#[test]
fn retry_after_reads_seconds_and_dates() {
    let now = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    assert_eq!(retry_after(b"3", now), Some(Duration::from_secs(3)));
    assert_eq!(
        retry_after(b"Sun, 09 Sep 2001 01:46:50 GMT", now),
        Some(Duration::from_secs(10))
    );
    assert_eq!(retry_after(b"-1", now), None);
    assert_eq!(retry_after(b"soon", now), None);
    assert_eq!(retry_after(b"99999999999999999999999", now), None);
}

#[tokio::test]
async fn only_429_and_503_with_retry_after_are_retried_and_only_within_settings() {
    // 429 then 200: retried once.
    let calls = Arc::new(AtomicU64::new(0));
    let c = calls.clone();
    let server = TestServer::start(move |_| {
        if c.fetch_add(1, Ordering::SeqCst) == 0 {
            Reply::Http(429, vec![("retry-after".into(), "0".into())], vec![])
        } else {
            Reply::ok("text/plain", "ok")
        }
    })
    .await;
    assert_eq!(
        client(&server).send(&get(&["a"])).await.unwrap().status,
        200
    );
    assert_eq!(server.count(), 2);
    // Always 503 with Retry-After: bounded by max_attempts (3).
    let server =
        TestServer::start(|_| Reply::Http(503, vec![("retry-after".into(), "0".into())], vec![]))
            .await;
    assert_eq!(
        client(&server).send(&get(&["a"])).await.unwrap().status,
        503
    );
    assert_eq!(server.count(), 3);
    // Not retried: 429 without Retry-After, a wait over the limit, 500, 502, 409.
    for reply in [
        (429, None),
        (503, Some("3600")),
        (500, Some("0")),
        (502, Some("0")),
        (409, None),
    ] {
        let server = TestServer::start(move |_| {
            Reply::Http(
                reply.0,
                reply
                    .1
                    .map(|v| vec![("retry-after".to_owned(), v.to_owned())])
                    .unwrap_or_default(),
                vec![],
            )
        })
        .await;
        assert_eq!(
            client(&server).send(&get(&["a"])).await.unwrap().status,
            reply.0
        );
        assert_eq!(server.count(), 1, "{reply:?}");
    }
}

#[tokio::test]
async fn a_refused_connection_is_retried_with_backoff_then_reported() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let client = Client::new(
        ClientConfig {
            base_url: format!("http://127.0.0.1:{port}/"),
            allow_loopback_http: true,
            ..ClientConfig::default()
        },
        settings(|_| {}),
        &secrets(),
        Arc::new(MonotonicClock::default()),
    )
    .unwrap();
    let started = Instant::now();
    assert_eq!(client.send(&get(&["a"])).await.unwrap_err(), Error::Connect);
    // Waits of 20 then 40 ms between three attempts.
    assert!(started.elapsed() >= Duration::from_millis(60));
}

#[tokio::test]
async fn a_silent_far_side_times_out_once_and_is_not_retried() {
    let server = TestServer::start(|_| Reply::Silent(Duration::from_secs(5))).await;
    let started = Instant::now();
    assert_eq!(
        client(&server).send(&get(&["a"])).await.unwrap_err(),
        Error::Timeout
    );
    assert!(started.elapsed() < Duration::from_secs(3));
    assert_eq!(
        server.count(),
        1,
        "a request that may have been processed is not resent"
    );
}

// ---------- hostile answers ----------

#[tokio::test]
async fn hostile_answers_are_refused_with_their_cause() {
    let huge_header = format!(
        "HTTP/1.1 200 OK\r\nx-big: {}\r\ncontent-length: 0\r\n\r\n",
        "h".repeat(9000)
    );
    let many_headers = format!(
        "HTTP/1.1 200 OK\r\n{}content-length: 0\r\n\r\n",
        (0..300)
            .map(|i| format!("x-{i}: {}\r\n", "v".repeat(20)))
            .collect::<String>()
    );
    let chunked = format!(
        "HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n{}",
        format!("8000\r\n{}\r\n", "x".repeat(0x8000)).repeat(3) + "0\r\n\r\n"
    );
    let cases: Vec<(Reply, Error)> = vec![
        (
            Reply::Http(200, vec![], vec![b'x'; 70_000]),
            Error::Budget("response body"),
        ),
        (
            Reply::Raw(chunked.into_bytes()),
            Error::Budget("response body"),
        ),
        (
            Reply::Raw(huge_header.into_bytes()),
            Error::Budget("response headers"),
        ),
        (
            Reply::Raw(many_headers.into_bytes()),
            Error::Budget("response headers"),
        ),
        (
            Reply::Http(
                200,
                vec![("content-encoding".into(), "gzip".into())],
                vec![1, 2],
            ),
            Error::Encoding,
        ),
        (Reply::Raw(b"garbage\r\n\r\n".to_vec()), Error::Transport),
        (Reply::Close, Error::Transport),
        (
            Reply::Raw(b"HTTP/1.1 200 OK\r\ncontent-length: 100\r\n\r\nshort".to_vec()),
            Error::Transport,
        ),
    ];
    for (reply, expected) in cases {
        let reply = std::sync::Mutex::new(Some(reply));
        let server =
            TestServer::start(move |_| reply.lock().unwrap().take().unwrap_or(Reply::Close)).await;
        let error = client(&server).send(&get(&["a"])).await.unwrap_err();
        // hyper may stop an oversized head itself; either way it is refused, never kept.
        if expected == Error::Budget("response headers") {
            assert!(
                matches!(error, Error::Budget(_) | Error::Transport),
                "{error:?}"
            );
        } else {
            assert_eq!(error, expected);
        }
    }
}

#[tokio::test]
async fn a_redirect_to_another_host_or_directory_is_refused_and_same_origin_is_followed() {
    let other = TestServer::start(|_| Reply::ok("text/plain", "stolen")).await;
    let target = other.url("/api/v1/a");
    let server = TestServer::start(move |seen| match seen.path() {
        "/api/v1/away" => Reply::Http(302, vec![("location".into(), target.clone())], vec![]),
        "/api/v1/out" => Reply::Http(302, vec![("location".into(), "/admin".into())], vec![]),
        "/api/v1/loop" => Reply::Http(
            302,
            vec![("location".into(), "/api/v1/loop".into())],
            vec![],
        ),
        "/api/v1/moved" => Reply::Http(
            301,
            vec![("location".into(), "/api/v1/here".into())],
            vec![],
        ),
        _ => Reply::ok("text/plain", "here"),
    })
    .await;
    let bearer = client_with(
        &server,
        "kind = \"bearer\"\ntoken = \"env:TOKEN\"",
        |_| {},
        Arc::new(MonotonicClock::default()),
    )
    .unwrap();
    assert_eq!(
        bearer.send(&get(&["away"])).await.unwrap_err(),
        Error::Redirect
    );
    assert_eq!(other.count(), 0, "the other host is never contacted");
    assert_eq!(
        bearer.send(&get(&["out"])).await.unwrap_err(),
        Error::Redirect
    );
    assert_eq!(
        bearer.send(&get(&["loop"])).await.unwrap_err(),
        Error::Redirect
    );
    assert_eq!(bearer.send(&get(&["moved"])).await.unwrap().body, b"here");
    // With no redirects allowed the 3xx itself is the answer.
    let none = client_with(
        &server,
        "kind = \"none\"",
        |s| s.limits.max_redirects = 0,
        Arc::new(MonotonicClock::default()),
    )
    .unwrap();
    assert_eq!(none.send(&get(&["away"])).await.unwrap().status, 302);
    assert_eq!(other.count(), 0);
}

// ---------- load and rate ----------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn many_concurrent_requests_respect_max_in_flight_and_all_complete() {
    let server = TestServer::start(|seen| {
        std::thread::sleep(Duration::from_millis(2));
        Reply::ok("text/plain", seen.target.clone())
    })
    .await;
    let client = Arc::new(client(&server));
    let mut tasks = Vec::new();
    for i in 0..400 {
        let client = client.clone();
        tasks.push(tokio::spawn(async move {
            let response = client.send(&get(&["n", &i.to_string()])).await.unwrap();
            assert_eq!(response.body, format!("/api/v1/n/{i}").into_bytes());
        }));
    }
    for task in tasks {
        task.await.unwrap();
    }
    assert_eq!(server.count(), 400, "nothing lost, nothing doubled");
    assert!(
        server.peak.load(Ordering::SeqCst) <= 4,
        "max_in_flight holds"
    );
}

#[tokio::test]
async fn the_rate_limit_slows_requests_down_and_refuses_past_its_wait() {
    let server = TestServer::start(|_| Reply::ok("text/plain", "ok")).await;
    let slow = client_with(
        &server,
        "kind = \"none\"",
        |s| {
            s.rate.requests = NonZeroUsize::new(5).unwrap();
            s.rate.window_ms = std::num::NonZeroU64::new(200).unwrap();
        },
        Arc::new(MonotonicClock::default()),
    )
    .unwrap();
    let started = Instant::now();
    for _ in 0..15 {
        slow.send(&get(&["a"])).await.unwrap();
    }
    assert!(
        started.elapsed() >= Duration::from_millis(400),
        "{:?}",
        started.elapsed()
    );
    let strict = client_with(
        &server,
        "kind = \"none\"",
        |s| {
            s.rate.requests = NonZeroUsize::new(1).unwrap();
            s.rate.window_ms = std::num::NonZeroU64::new(60_000).unwrap();
            s.rate.max_wait_ms = 50;
        },
        Arc::new(MonotonicClock::default()),
    )
    .unwrap();
    strict.send(&get(&["a"])).await.unwrap();
    assert_eq!(
        strict.send(&get(&["a"])).await.unwrap_err(),
        Error::RateLimited
    );
}

// ---------- configuration ----------

#[test]
fn settings_are_checked() {
    assert!(HttpSettings::from_toml(&SETTINGS.replace("[rate]", "[rate]\nextra = 1")).is_err());
    assert!(
        HttpSettings::from_toml(
            &SETTINGS.replace("connect_timeout_ms = 500", "connect_timeout_ms = 5000")
        )
        .is_err()
    );
    assert!(
        HttpSettings::from_toml(&SETTINGS.replace("max_attempts = 3", "max_attempts = 0")).is_err()
    );
    assert!(
        HttpSettings::from_toml(&SETTINGS.replace("jitter_percent = 0", "jitter_percent = 101"))
            .is_err()
    );
}

#[test]
fn endpoints_are_checked() {
    for base in [
        "http://example.com/api/",
        "https://u:p@example.com/api/",
        "https://example.com/api/?a=1",
        "https://example.com/api",
        "https://example.com/a/../b/",
        "ftp://example.com/",
        "http://10.0.0.1/api/",
    ] {
        let result = Client::new(
            ClientConfig {
                base_url: base.into(),
                allow_loopback_http: true,
                ..ClientConfig::default()
            },
            settings(|_| {}),
            &secrets(),
            Arc::new(MonotonicClock::default()),
        );
        assert!(result.is_err(), "{base}");
    }
    let without_consent = Client::new(
        ClientConfig {
            base_url: "http://127.0.0.1:1/".into(),
            ..ClientConfig::default()
        },
        settings(|_| {}),
        &secrets(),
        Arc::new(MonotonicClock::default()),
    );
    assert!(without_consent.is_err());
}

// ---------- polling ----------

#[test]
fn polling_passes_on_only_changes_with_bounded_state() {
    use kyubi_http_common::poll::{Changes, Delta};
    let rec = |k: &str, v: &str| (k.to_owned(), v.as_bytes().to_vec());
    let mut changes = Changes::new(NonZeroUsize::new(3).unwrap());
    let first = [rec("a", "1"), rec("b", "1")];
    assert_eq!(changes.snapshot(&first).unwrap().changed, [0, 1]);
    assert_eq!(changes.snapshot(&first).unwrap(), Delta::default());
    let second = [rec("b", "2"), rec("c", "1")];
    let delta = changes.snapshot(&second).unwrap();
    assert_eq!(delta.changed, [0, 1]);
    assert_eq!(delta.gone, ["a"]);
    // Over the key budget or a duplicate key: refused whole, state unchanged.
    let big = [rec("1", ""), rec("2", ""), rec("3", ""), rec("4", "")];
    assert_eq!(
        changes.snapshot(&big).unwrap_err(),
        Error::Budget("poll keys")
    );
    assert!(changes.snapshot(&[rec("x", "1"), rec("x", "2")]).is_err());
    assert_eq!(changes.snapshot(&second).unwrap(), Delta::default());
    // A month of rounds over a changing set keeps at most the last snapshot.
    for round in 0..10_000 {
        let snap = [rec(&format!("k{}", round % 7), &round.to_string())];
        changes.snapshot(&snap).unwrap();
        assert!(changes.len() <= 1);
    }
}

#[tokio::test]
async fn the_poll_schedule_reads_at_its_interval_and_reports_failures_once_per_round() {
    use kyubi_http_common::poll::{Changes, PollSettings, run};
    let server = TestServer::start(|_| Reply::ok("text/plain", "ok")).await;
    let client = client(&server);
    let settings = PollSettings {
        interval_ms: std::num::NonZeroU64::new(30).unwrap(),
        max_keys: NonZeroUsize::new(10).unwrap(),
    };
    let mut changes = Changes::new(settings.max_keys);
    let mut delivered = Vec::new();
    let mut failures = 0;
    let mut round = 0;
    let started = Instant::now();
    let rounds = run(
        &settings,
        &mut changes,
        || {
            round += 1;
            let this = round;
            let client = &client;
            async move {
                if this == 3 {
                    return Err(Error::Connect);
                }
                let body = client.send(&get(&["poll"])).await?.success()?.body;
                Ok(vec![(
                    "one".to_owned(),
                    [body, (this / 4).to_string().into_bytes()].concat(),
                )])
            }
        },
        |_, delta| delivered.push(delta.changed.len()),
        |_| failures += 1,
        {
            let mut n = 0;
            move || {
                n += 1;
                n > 6
            }
        },
    )
    .await;
    assert_eq!(rounds, 6);
    assert_eq!(failures, 1);
    // Rounds 1,2,4,5,6: new, same, changed (4/4=1), same, same.
    assert_eq!(delivered, [1, 0, 1, 0, 0]);
    assert!(started.elapsed() >= Duration::from_millis(150));
}
