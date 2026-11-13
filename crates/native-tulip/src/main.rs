//! Package entry point; collection uses shared host transport/durability.
//! Read-only: the only request sent to Tulip is the planned GET.
use kyubi_core::credentials::CredentialProvider;
use kyubi_ingest_json::{
    business_reader,
    delivery::IngressSender,
    http_read::{HttpReadConfig, HttpReadTransport, TrustRoots},
    mapping::JsonMapping,
    outbox::Outbox,
    plugin_host::{PluginHost, ProcessSpec},
};
use std::{io::Read, path::Path};
fn read(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|e| e.to_string())?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > limit {
        return Err("Input exceeds package byte budget".into());
    }
    Ok(bytes)
}
/// Fixed request headers: JSON responses and, when both references are given,
/// HTTP Basic from the API key and secret, resolved from references only.
fn headers(
    auth: &[String],
    limit: std::num::NonZeroUsize,
) -> Result<Vec<(String, String)>, String> {
    let resolver = kyubi_security::credentials::Resolver::environment();
    let secret = |reference: &String| {
        resolver
            .resolve(reference, limit)
            .map(|value| value.expose().to_owned())
            .map_err(|e| e.to_string())
    };
    let mut headers = vec![("accept".to_owned(), "application/json".to_owned())];
    match auth {
        [] => {}
        [key, value] => headers.push((
            "authorization".into(),
            native_tulip::basic_authorization(&secret(key)?, &secret(value)?)?,
        )),
        _ => return Err("Give the API key and the API secret as two references".into()),
    }
    Ok(headers)
}
fn run(args: &[String]) -> Result<(), String> {
    let limits = native_tulip::policy()?;
    if args.first().is_some_and(|s| s == "--package-manifest") && args.len() == 4 {
        let manifest = native_tulip::manifest(
            args[1].clone(),
            args[2].clone(),
            args[3].parse().map_err(|_| "Invalid artifact length")?,
        )?;
        print!("{}", toml::to_string(&manifest).map_err(|e| e.to_string())?);
        return Ok(());
    }
    if args.is_empty() {
        return kyubi_ingest_json::plugin::serve_one(
            std::io::stdin().lock(),
            std::io::stdout().lock(),
            limits.process.request_bytes,
            limits.process.response_bytes,
            native_tulip::dispatch,
        )
        .map_err(|e| e.to_string());
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(limits.runtime_threads.get())
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    if args.first().is_some_and(|s| s == "--simulate") && args.len() >= 3 {
        let mut files = native_tulip::Simulated {
            records: args[2].clone().into(),
            ..Default::default()
        };
        let mut rest = &args[3..];
        if let Some(path) = rest.first().and_then(|a| a.strip_prefix("tables=")) {
            files.tables = Some(path.into());
            rest = &rest[1..];
        }
        files.authorization = headers(rest, limits.outbox.receipt_bytes)?
            .into_iter()
            .find(|(name, _)| name == "authorization")
            .map(|(_, value)| value);
        return runtime.block_on(native_tulip::simulate(&args[1], files));
    }
    if args.first().is_some_and(|s| s == "--collect") && matches!(args.len(), 6 | 8) {
        // Explicit executable is the reviewed installed artifact, not an adapter id.
        let host = PluginHost::new(
            ProcessSpec {
                executable: std::fs::canonicalize(&args[1]).map_err(|e| e.to_string())?,
                arguments: vec![],
                environment: Default::default(),
            },
            limits.process,
        )
        .map_err(|e| e.to_string())?;
        let settings: serde_json::Value = serde_json::from_slice(&read(
            Path::new(&args[3]),
            limits.mapping.document_bytes.get(),
        )?)
        .map_err(|_| "Invalid settings")?;
        let binding = native_tulip::binding(&settings)?;
        let _guard = runtime.enter();
        let transport = HttpReadTransport::new(
            HttpReadConfig {
                base_url: args[2].clone(),
                headers: headers(&args[6..], limits.outbox.receipt_bytes)?,
                allow_loopback_http: true,
                trust: TrustRoots::System,
            },
            limits.http,
        )
        .map_err(|e| e.to_string())?;
        let token = kyubi_security::credentials::Resolver::environment()
            .resolve(&args[5], limits.outbox.receipt_bytes)
            .map_err(|e| e.to_string())?;
        let address = settings["ingress"]
            .as_str()
            .ok_or("Missing ingress address")?
            .parse()
            .map_err(|_| "Invalid ingress address")?;
        let sender = IngressSender::new(address, token.expose().into(), limits.http)
            .map_err(|e| e.to_string())?;
        runtime
            .block_on(business_reader::check(&host))
            .map_err(|e| e.to_string())?;
        let mapping = JsonMapping::compile(
            native_tulip::mapping_for(settings["entity_kind"].as_str().unwrap_or_default())?,
            limits.mapping,
        )
        .map_err(|e| e.to_string())?;
        let mut outbox = Outbox::open(
            Path::new(&args[4]),
            binding.scope.as_str(),
            binding.instance.as_str(),
            limits.outbox,
        )
        .map_err(|e| e.to_string())?;
        let stop = tokio_util::sync::CancellationToken::new();
        let result = business_reader::collect(
            &runtime,
            &host,
            &transport,
            &binding,
            &settings,
            &mapping,
            &limits,
            &mut outbox,
            |entry| runtime.block_on(sender.send(entry, &stop)),
            |entry, view| {
                println!(
                    "{}: snapshot inspected (delivery not yet confirmed)",
                    entry.identity.external_id.as_str()
                );
                for field in view.proposals {
                    println!(
                        "Proposal {}: {:?}; raw field retained; mapping unchanged",
                        field.path.escape_debug(),
                        field.cause
                    );
                }
            },
            || stop.is_cancelled(),
        )
        .map_err(|e| e.to_string())?;
        println!(
            "Durably acknowledged: {}; snapshot only, not complete change history",
            result.acknowledged
        );
        return Ok(());
    }
    Err("Use --simulate host:port records.json [tables=FILE] [env:KEY env:SECRET]; --collect installed-artifact endpoint settings.json outbox.db env:INGRESS_TOKEN [env:KEY env:SECRET]; or --package-manifest artifact hash bytes".into())
}
fn main() -> std::process::ExitCode {
    match run(&std::env::args().skip(1).collect::<Vec<_>>()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            std::process::ExitCode::FAILURE
        }
    }
}
