//! Package entry point; collection uses shared host transport/durability.
use kyubi_core::credentials::CredentialProvider;
use kyubi_ingest_json::{
    business_reader,
    delivery::IngressSender,
    http_read::{HttpReadConfig, HttpReadTransport, TrustRoots},
    mapping::JsonMapping,
    outbox::Outbox,
    plugin_host::{PluginHost, ProcessSpec},
};
use native_rest_business::{RestSettings, Simulator};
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
fn simulator(args: &[String]) -> Result<Simulator, String> {
    let mut simulator = Simulator {
        record: args.first().ok_or("Missing record file")?.into(),
        also: None,
        paging: args.get(1).ok_or("Missing paging style")?.parse()?,
        token: None,
    };
    let mut rest = args[2..].iter();
    while let Some(flag) = rest.next() {
        let value = rest.next().ok_or("Missing option value")?;
        match flag.as_str() {
            "--also" => simulator.also = Some(value.into()),
            "--token" => {
                let limit = native_rest_business::policy()?.http.response_header_bytes;
                let secret = kyubi_security::credentials::Resolver::environment()
                    .resolve(value, limit)
                    .map_err(|e| e.to_string())?;
                simulator.token = Some(secret.expose().into());
            }
            _ => return Err("Unknown simulator option".into()),
        }
    }
    Ok(simulator)
}
fn run(args: &[String]) -> Result<(), String> {
    let limits = native_rest_business::policy()?;
    if args.first().is_some_and(|s| s == "--package-manifest") && args.len() == 4 {
        let manifest = native_rest_business::manifest(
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
            native_rest_business::dispatch,
        )
        .map_err(|e| e.to_string());
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(limits.runtime_threads.get())
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    if args.first().is_some_and(|s| s == "--simulate") && args.len() >= 4 {
        let simulator = simulator(&args[2..])?;
        return runtime.block_on(native_rest_business::simulate(&args[1], simulator));
    }
    if args.first().is_some_and(|s| s == "--collect") && args.len() == 6 {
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
        let parsed = RestSettings::parse(&settings, &limits)?;
        let binding = native_rest_business::binding(&settings)?;
        let resolver = kyubi_security::credentials::Resolver::environment();
        let mut headers = vec![];
        if let Some(auth) = &parsed.auth {
            let secret = resolver
                .resolve(&auth.token, limits.http.response_header_bytes)
                .map_err(|e| e.to_string())?;
            let value = match &auth.prefix {
                Some(prefix) => format!("{prefix} {}", secret.expose()),
                None => secret.expose().to_owned(),
            };
            headers.push((auth.header.clone(), value));
        }
        let _guard = runtime.enter();
        let transport = HttpReadTransport::new(
            HttpReadConfig {
                base_url: args[2].clone(),
                headers,
                allow_loopback_http: true,
                trust: TrustRoots::System,
            },
            limits.http,
        )
        .map_err(|e| e.to_string())?;
        let token = resolver
            .resolve(&args[5], limits.outbox.receipt_bytes)
            .map_err(|e| e.to_string())?;
        let address = parsed
            .ingress
            .as_deref()
            .ok_or("Missing ingress address")?
            .parse()
            .map_err(|_| "Invalid ingress address")?;
        let sender = IngressSender::new(address, token.expose().into(), limits.http)
            .map_err(|e| e.to_string())?;
        runtime
            .block_on(business_reader::check(&host))
            .map_err(|e| e.to_string())?;
        let mapping = JsonMapping::compile(native_rest_business::MAPPING, limits.mapping)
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
            "Durably acknowledged: {} in {} pages; snapshot only, not complete change history",
            result.acknowledged, result.pages
        );
        return Ok(());
    }
    Err("Use --simulate host:port record.json none|next_link|page|offset [--also records.json] [--token env:NAME]; --collect installed-artifact endpoint settings.json outbox.db env:NAME; or --package-manifest artifact hash bytes".into())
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
