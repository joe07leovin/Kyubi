//! Only the new local management boundary; no devices or shared user data.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_web::{
    Application, Launch, Request,
    policy::{DEFAULTS, FilePolicy, Policy},
};
use serde_json::{Value, json};
use std::num::NonZeroUsize;

struct Echo;
impl Application for Echo {
    fn handle(&mut self, request: Request) -> Result<Value, String> {
        if request.operation == "oversized-error" {
            return Err("fixture".repeat(1024 * 1024));
        }
        Ok(json!({"operation":request.operation}))
    }
}

#[tokio::test]
async fn local_session_rejects_cross_origin_unpaired_and_replayed_bootstrap() {
    let policy = Policy::parse(DEFAULTS).unwrap();
    let launch = Launch::bind(&policy).await.unwrap();
    let address = launch.address().unwrap();
    let code = launch.bootstrap.clone();
    let server = tokio::spawn(kyubi_web::serve(launch, policy, Echo));
    let client = reqwest::Client::new();
    let base = format!("http://{address}");
    let denied = client
        .post(format!("{base}/api/v1/workspace"))
        .header("X-Kyubi-Request", "local")
        .json(&json!({"operation":"status"}))
        .send()
        .await
        .unwrap();
    assert_eq!(denied.status(), 401);
    let wrong_origin = client
        .post(format!("{base}/api/v1/session"))
        .header("Origin", "https://attacker.invalid")
        .header("X-Kyubi-Request", "local")
        .json(&json!({"code":code}))
        .send()
        .await
        .unwrap();
    assert_eq!(wrong_origin.status(), 403);
    let host = client
        .get(&base)
        .header("Host", "attacker.invalid")
        .send()
        .await
        .unwrap();
    assert_eq!(host.status(), 403);
    let paired = client
        .post(format!("{base}/api/v1/session"))
        .header("Origin", &base)
        .header("X-Kyubi-Request", "local")
        .json(&json!({"code":code}))
        .send()
        .await
        .unwrap();
    assert_eq!(paired.status(), 200);
    let cookie = paired.headers()["set-cookie"].to_str().unwrap().to_owned();
    assert!(cookie.contains("HttpOnly"));
    assert!(cookie.contains("SameSite=Strict"));
    let cookie = cookie.split(';').next().unwrap();
    let proof = paired.json::<Value>().await.unwrap()["proof"]
        .as_str()
        .unwrap()
        .to_owned();
    let cookie_alone = client
        .post(format!("{base}/api/v1/workspace"))
        .header("Origin", &base)
        .header("Cookie", cookie)
        .header("X-Kyubi-Request", "local")
        .json(&json!({"operation":"status"}))
        .send()
        .await
        .unwrap();
    assert_eq!(
        cookie_alone.status(),
        401,
        "A cookie alone must not authorize a different local origin or native caller"
    );
    let replay = client
        .post(format!("{base}/api/v1/session"))
        .header("X-Kyubi-Request", "local")
        .json(&json!({"code":code}))
        .send()
        .await
        .unwrap();
    assert_eq!(replay.status(), 401);
    let no_csrf = client
        .post(format!("{base}/api/v1/workspace"))
        .header("Cookie", cookie)
        .header("X-Kyubi-Proof", &proof)
        .json(&json!({"operation":"status"}))
        .send()
        .await
        .unwrap();
    assert_eq!(no_csrf.status(), 403);
    let allowed = client
        .post(format!("{base}/api/v1/workspace"))
        .header("Origin", &base)
        .header("Cookie", cookie)
        .header("X-Kyubi-Request", "local")
        .header("X-Kyubi-Proof", &proof)
        .json(&json!({"operation":"status"}))
        .send()
        .await
        .unwrap();
    assert_eq!(allowed.status(), 200);
    assert!(
        !allowed.headers()["content-security-policy"]
            .to_str()
            .unwrap()
            .contains("unsafe-inline")
    );
    assert_eq!(allowed.headers()["cache-control"], "no-store");
    assert_eq!(
        allowed.json::<Value>().await.unwrap()["data"]["operation"],
        "status"
    );
    let large = client
        .post(format!("{base}/api/v1/workspace"))
        .header("Cookie", cookie)
        .header("X-Kyubi-Request", "local")
        .header("X-Kyubi-Proof", &proof)
        .json(&json!({"operation":"oversized-error"}))
        .send()
        .await
        .unwrap();
    assert_eq!(large.status(), 413);
    assert!(large.bytes().await.unwrap().is_empty());
    server.abort();
    let _ = server.await;
}

#[test]
fn policy_file_preserves_old_values_on_stale_review_and_corrupt_input() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("web.toml");
    let settings = FilePolicy::new(&path, NonZeroUsize::new(DEFAULTS.len() * 8).unwrap());
    let initial = settings.view().unwrap();
    assert_eq!(initial["base"], "none");
    let mut candidate = initial["policy"].clone();
    candidate["theme"] = json!("ink");
    candidate["page_records"] = json!(17);
    let review = settings.review(&candidate, "none").unwrap();
    settings
        .confirm(&candidate, "none", review["digest"].as_str().unwrap())
        .unwrap();
    let current = settings.view().unwrap();
    assert_eq!(current["policy"]["theme"], "ink");
    assert_eq!(current["policy"]["page_records"], 17);
    let before = std::fs::read(&path).unwrap();
    assert!(
        settings
            .confirm(&candidate, "none", review["digest"].as_str().unwrap())
            .is_err()
    );
    assert_eq!(before, std::fs::read(&path).unwrap());
    let mut invalid = candidate.clone();
    invalid["page_records"] = json!(0);
    assert!(
        settings
            .review(&invalid, current["base"].as_str().unwrap())
            .is_err()
    );
    assert_eq!(before, std::fs::read(&path).unwrap());
    std::fs::write(&path, "corrupt").unwrap();
    assert!(settings.view().is_err());
    assert!(Policy::load(&path, NonZeroUsize::new(DEFAULTS.len() * 8).unwrap()).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "corrupt");
}
