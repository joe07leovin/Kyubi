//! Package entry point; collection uses shared host transport/durability.
use kyubi_credentials::CredentialProvider;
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
fn run(args: &[String]) -> Result<(), String> {
    let limits = template_business::policy()?;
    if args.first().is_some_and(|s| s == "--package-manifest") && args.len() == 4 {
        let manifest = template_business::manifest(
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
            template_business::dispatch,
        )
        .map_err(|e| e.to_string());
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(limits.runtime_threads.get())
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    if args.first().is_some_and(|s| s == "--simulate") && args.len() == 3 {
        return runtime.block_on(template_business::simulate(&args[1], Path::new(&args[2])));
    }
    if args.first().is_some_and(|s| s == "--collect") && args.len() == 6 {
        // Explicit executable is the reviewed installed artifact, not an adapter id.
        let host = PluginHost::new(
            ProcessSpec {
                executable: std::fs::canonicalize(&args[1]).map_err(|e| e.to_string())?,
                arguments: vec![],
                environment: kyubi_process::data::environment(),
                // A person runs this command naming an artifact path; it is given no reviewed
                // digest to pin against. Kyubi's own starts of installed packages resolve them
                // and check every file at each start.
                checked: Vec::new(),
            },
            limits.process,
        )
        .map_err(|e| e.to_string())?;
        let settings: serde_json::Value = serde_json::from_slice(&read(
            Path::new(&args[3]),
            limits.mapping.document_bytes.get(),
        )?)
        .map_err(|_| "Invalid settings")?;
        let binding = template_business::binding(&settings)?;
        let _guard = runtime.enter();
        let transport = HttpReadTransport::new(
            HttpReadConfig {
                base_url: args[2].clone(),
                headers: vec![],
                allow_loopback_http: true,
                trust: TrustRoots::System,
                read_body: None,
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
        let mapping =
            JsonMapping::compile(template_business::mapping()?.as_bytes(), limits.mapping)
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
    Err("Use --simulate host:port record.json; --collect installed-artifact endpoint settings.json outbox.db env:NAME; or --package-manifest artifact hash bytes".into())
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
