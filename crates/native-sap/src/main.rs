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
/// Fixed request headers: JSON responses, and an optional credential resolved
/// from `env:` references only (`basic env:USER env:PASSWORD` or `bearer env:TOKEN`).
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
        [kind, user, password] if kind == "basic" => headers.push((
            "authorization".into(),
            native_sap::basic_authorization(&secret(user)?, &secret(password)?)?,
        )),
        [kind, token] if kind == "bearer" => headers.push((
            "authorization".into(),
            native_sap::bearer_authorization(&secret(token)?)?,
        )),
        _ => return Err("Use basic env:USER env:PASSWORD or bearer env:TOKEN".into()),
    }
    Ok(headers)
}
fn parse_files(args: &[String]) -> Result<native_sap::SimulatorFiles, String> {
    let mut files = native_sap::SimulatorFiles::default();
    for arg in args {
        let (kind, path) = arg
            .split_once('=')
            .ok_or("Use equipment=FILE, orders=FILE or costs=FILE")?;
        let slot = match kind {
            "equipment" => &mut files.equipment,
            "orders" => &mut files.orders,
            "costs" => &mut files.costs,
            _ => return Err("Use equipment=FILE, orders=FILE or costs=FILE".into()),
        };
        *slot = Some(path.into());
    }
    Ok(files)
}
fn run(args: &[String]) -> Result<(), String> {
    let limits = native_sap::policy()?;
    if args.first().is_some_and(|s| s == "--package-manifest") && args.len() == 4 {
        let manifest = native_sap::manifest(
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
            native_sap::dispatch,
        )
        .map_err(|e| e.to_string());
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(limits.runtime_threads.get())
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    if args.first().is_some_and(|s| s == "--simulate") && args.len() >= 3 {
        return runtime.block_on(native_sap::simulate(&args[1], parse_files(&args[2..])?));
    }
    if args.first().is_some_and(|s| s == "--collect") && args.len() >= 6 {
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
        let mut settings: serde_json::Value = serde_json::from_slice(&read(
            Path::new(&args[3]),
            limits.mapping.document_bytes.get(),
        )?)
        .map_err(|_| "Invalid settings")?;
        // The endpoint is part of the reviewed profile and bounds `__next` links.
        settings["endpoint"] = args[2].clone().into();
        let binding = native_sap::binding(&settings)?;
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
        let mapping = JsonMapping::compile(native_sap::mapping_for(&settings)?, limits.mapping)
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
    Err("Use --simulate host:port equipment=FILE [orders=FILE] [costs=FILE]; --collect installed-artifact endpoint settings.json outbox.db env:INGRESS [basic env:USER env:PASSWORD | bearer env:TOKEN]; or --package-manifest artifact hash bytes".into())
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
