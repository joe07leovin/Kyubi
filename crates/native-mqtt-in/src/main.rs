#![deny(
    missing_debug_implementations,
    clippy::allow_attributes_without_reason,
    clippy::missing_errors_doc,
    clippy::missing_panics_doc
)]
//! Read-only MQTT source package, plus the real-plant tools: `record` (read only),
//! `replay` and `plant` (into a loopback broker only), `shape` and a loopback `broker`.
use native_mqtt_in::{
    broker::{Broker, Options},
    package::{self, DOCUMENTS},
    recording::{self, Speed},
    session::Endpoint,
};
use std::{path::PathBuf, time::Duration};

/// A command-line failure: a usage message or a package error, with its cause.
type Failure = Box<dyn std::error::Error + Send + Sync>;

fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}
fn all<'a>(args: &'a [String], name: &str) -> Vec<&'a str> {
    args.windows(2)
        .filter(|w| w[0] == name)
        .map(|w| w[1].as_str())
        .collect()
}
fn need<'a>(args: &'a [String], name: &str) -> Result<&'a str, Failure> {
    flag(args, name).ok_or_else(|| format!("Missing {name}").into())
}
fn speed(args: &[String]) -> Result<Speed, Failure> {
    match flag(args, "--speed").unwrap_or("max") {
        "max" => Ok(Speed::Max),
        n => n
            .parse::<f64>()
            .ok()
            .filter(|f| f.is_finite() && *f > 0.0)
            .map(Speed::Times)
            .ok_or_else(|| "--speed is max or a positive factor".into()),
    }
}
fn secret(variable: Option<&str>) -> Result<Option<kyubi_core::credentials::SecretValue>, Failure> {
    let Some(variable) = variable else {
        return Ok(None);
    };
    let value = std::env::var(variable).map_err(|_| format!("{variable} is not set"))?;
    let limit = std::num::NonZeroUsize::new(value.len().max(1)).ok_or("empty secret")?;
    kyubi_core::credentials::SecretValue::new(value, limit)
        .map(Some)
        .map_err(|_| "Invalid secret".into())
}

async fn record(args: &[String]) -> Result<(), Failure> {
    let policy = DOCUMENTS.policy()?;
    let host = need(args, "--host")?.to_owned();
    let port: u16 = need(args, "--port")?
        .parse()
        .map_err(|_| "Invalid --port")?;
    let tls = match flag(args, "--ca") {
        Some(ca) => Some(
            kyubi_mqtt::TlsOptions::from_files(
                std::path::Path::new(ca),
                None,
                std::num::NonZeroUsize::new(policy.limits.message_bytes).ok_or("bound")?,
            )
            .map_err(|_| "The CA file is not usable")?,
        ),
        None => None,
    };
    if tls.is_none() && !package::loopback(&host) && flag(args, "--plain-text-reason").is_none() {
        return Err("TLS is required off loopback (or give --plain-text-reason)".into());
    }
    let login = match (
        secret(flag(args, "--user-env"))?,
        secret(flag(args, "--password-env"))?,
    ) {
        (Some(user), Some(password)) => {
            let user = match flag(args, "--vhost") {
                Some(vhost) => {
                    let text = format!("{vhost}:{}", user.expose());
                    let limit = std::num::NonZeroUsize::new(text.len()).ok_or("empty")?;
                    kyubi_core::credentials::SecretValue::new(text, limit)
                        .map_err(|_| "Invalid user")?
                }
                None => user,
            };
            Some(kyubi_mqtt::Credentials::new(user, password))
        }
        (None, None) => None,
        _ => return Err("Give both --user-env and --password-env".into()),
    };
    let filters = all(args, "--topic")
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    if filters.is_empty() || filters.iter().any(|f| f == "#" || f.starts_with('$')) {
        return Err("Give --topic filters; # and $SYS are refused".into());
    }
    let endpoint = Endpoint {
        host,
        port,
        tls,
        client_id: package::client_id(
            flag(args, "--client-prefix").unwrap_or(&policy.tools.record_client_prefix),
        ),
        keep_alive: Duration::from_millis(policy.keep_alive_ms.get()),
        login,
        max_packet_bytes: policy.max_packet_bytes.get(),
        connect_timeout: Duration::from_millis(policy.connect_timeout_ms.get()),
        qos: if flag(args, "--qos") == Some("0") {
            rumqttc::QoS::AtMostOnce
        } else {
            rumqttc::QoS::AtLeastOnce
        },
        clean_session: true,
        inflight: policy.inflight.get(),
    };
    let seal = recording::record(
        &endpoint,
        &filters,
        &PathBuf::from(need(args, "--out")?),
        recording::Bounds {
            bytes: need(args, "--max-bytes")?
                .parse()
                .map_err(|_| "Invalid --max-bytes")?,
            duration: Duration::from_secs(
                need(args, "--max-seconds")?
                    .parse()
                    .map_err(|_| "Invalid --max-seconds")?,
            ),
            queue: policy.tools.record_queue.get(),
            close: Duration::from_millis(policy.close_ms.get()),
        },
    )
    .await?;
    println!(
        "RECORDED messages={} bytes={} head={}",
        seal.messages, seal.bytes, seal.head
    );
    Ok(())
}

async fn run(args: Vec<String>) -> Result<(), Failure> {
    let policy = DOCUMENTS.policy()?;
    let read_bound = policy.tools.recording_read_bytes.get();
    let publishing = recording::Publishing::from(&policy);
    let fixture = |factor: usize| {
        Options::new(
            policy.max_packet_bytes.get().saturating_mul(factor),
            policy.tools.fixture_queue.get(),
        )
    };
    match args.first().map(String::as_str) {
        Some("--package-manifest") => {
            if args.len() != 4 {
                return Err("Expected artifact, fingerprint and length".into());
            }
            let manifest = DOCUMENTS.manifest(
                args[1].clone(),
                args[2].clone(),
                args[3].parse().map_err(|_| "Invalid length")?,
            )?;
            print!("{}", toml::to_string(&manifest).map_err(|e| e.to_string())?);
            Ok(())
        }
        Some("broker") => {
            let listen = need(&args, "--listen")?
                .parse()
                .map_err(|_| "Invalid --listen")?;
            let broker =
                Broker::start(listen, fixture(policy.tools.fixture_packet_factor.get())).await?;
            println!("READY {}", broker.address());
            std::future::pending::<()>().await;
            Ok(())
        }
        Some("simulate") => {
            // Loopback broker plus one value per topic, for the shared installed suite:
            // `simulate --listen 127.0.0.1:PORT`, or `simulate PORT`.
            let listen: std::net::SocketAddr = match flag(&args, "--listen") {
                Some(at) => at.parse().map_err(|_| "Invalid --listen")?,
                None => format!(
                    "127.0.0.1:{}",
                    args.last()
                        .and_then(|p| p.parse::<u16>().ok())
                        .ok_or("simulate needs --listen or a port")?
                )
                .parse()
                .map_err(|_| "Invalid port")?,
            };
            let broker = Broker::start(listen, fixture(1)).await?;
            println!("READY {}", broker.address());
            let period = match flag(&args, "--period-ms") {
                Some(ms) => Duration::from_millis(ms.parse().map_err(|_| "Invalid --period-ms")?),
                None => Duration::from_millis(policy.tools.simulate_period_ms.get()),
            };
            let mut n = 0u64;
            loop {
                n += 1;
                let message = vec![(
                    policy.tools.simulate_topic.clone(),
                    n.to_string().into_bytes(),
                    0,
                )];
                recording::publish(
                    broker.address(),
                    &package::client_id(&policy.tools.simulate_client_prefix),
                    &message,
                    Speed::Max,
                    &publishing,
                )
                .await?;
                tokio::time::sleep(period).await;
            }
        }
        Some("record") => record(&args).await,
        Some("replay") => {
            let recording = read(need(&args, "--recording")?, read_bound).await?;
            let sent = recording::publish(
                need(&args, "--broker")?
                    .parse()
                    .map_err(|_| "Invalid --broker")?,
                &package::client_id(&policy.tools.replay_client_prefix),
                &recording.messages,
                speed(&args)?,
                &publishing,
            )
            .await?;
            println!("REPLAYED messages={sent}");
            Ok(())
        }
        Some("shape") => {
            let recording = read(need(&args, "--recording")?, read_bound).await?;
            let seed = need(&args, "--seed")?
                .parse()
                .map_err(|_| "Invalid --seed")?;
            let plan = recording::shape(&recording, seed);
            let out = PathBuf::from(need(&args, "--out")?);
            let text = serde_json::to_string_pretty(&plan)?;
            tokio::task::spawn_blocking(move || {
                std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&out)
                    .and_then(|mut f| std::io::Write::write_all(&mut f, text.as_bytes()))
            })
            .await?
            .map_err(|e| format!("Cannot write the plan: {}", e.kind()))?;
            println!(
                "SHAPED groups={} other={} duration_ms={}",
                plan.groups.len(),
                plan.other_messages,
                plan.duration_ms
            );
            Ok(())
        }
        Some("plant") => {
            let text = tokio::fs::read_to_string(need(&args, "--plan")?)
                .await
                .map_err(|e| format!("Cannot read the plan: {}", e.kind()))?;
            let plan: recording::Plan = serde_json::from_str(&text).map_err(|_| "Invalid plan")?;
            let messages = recording::plant(&plan);
            let sent = recording::publish(
                need(&args, "--broker")?
                    .parse()
                    .map_err(|_| "Invalid --broker")?,
                &package::client_id(&policy.tools.plant_client_prefix),
                &messages,
                speed(&args)?,
                &publishing,
            )
            .await?;
            println!("PLANTED messages={sent}");
            Ok(())
        }
        _ => Ok(package::serve(&args).await?),
    }
}

/// Read and verify a recording on the blocking pool: it can be large.
async fn read(path: &str, bound: u64) -> Result<recording::Recording, Failure> {
    let path = PathBuf::from(path);
    Ok(tokio::task::spawn_blocking(move || recording::read(&path, bound)).await??)
}

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = (|| -> Result<(), Failure> {
        let policy = DOCUMENTS.policy()?;
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(policy.runtime_threads.get())
            .enable_all()
            .build()?
            .block_on(run(args))
    })();
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(cause) => {
            eprintln!("MQTT source stopped: {cause}");
            std::process::ExitCode::FAILURE
        }
    }
}
