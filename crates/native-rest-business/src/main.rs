//! Package entry point; collection uses shared host transport/durability.
//! Every profile runs through this one installed package: the profile is the
//! settings and mapping files handed to `--collect`.
use kyubi_core::credentials::CredentialProvider;
use kyubi_ingest_json::{
    delivery::IngressSender,
    mapping::JsonMapping,
    outbox::Outbox,
    plugin::read::DecodedPage,
    plugin_host::{PluginHost, ProcessSpec},
    traversal::{RetainedPage, TraversalError, traverse},
};
use native_rest_business::{
    Method, Profile, RestSettings, host,
    simulator::{Simulator, simulate},
};
use serde_json::{Value, json};
use std::{cell::RefCell, io::Read, path::Path};

const USAGE: &str = "Use --simulate host:port profile-folder record.json [--settings file] [--also records.json] [--require header env:NAME] [--require-basic env:USER env:PASSWORD] [--login-require header env:NAME]; --plan settings.json [cursor]; --sendable settings.json; --collect installed-artifact endpoint settings.json mapping.json outbox.db env:NAME; or --package-manifest artifact hash bytes";

fn read(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > limit {
        return Err("Input exceeds package byte budget".into());
    }
    Ok(bytes)
}

fn secret(reference: &str) -> Result<String, String> {
    let limit = native_rest_business::policy()?.http.response_header_bytes;
    kyubi_security::credentials::Resolver::environment()
        .resolve(reference, limit)
        .map(|s| s.expose().to_owned())
        .map_err(|e| e.to_string())
}

fn settings_file(path: &Path) -> Result<(Value, RestSettings), String> {
    let limits = native_rest_business::policy()?;
    let value: Value = serde_json::from_slice(&read(path, limits.mapping.document_bytes.get())?)
        .map_err(|_| "Invalid settings")?;
    let parsed = RestSettings::parse(&value, &limits)?;
    Ok((value, parsed))
}

fn simulator(args: &[String]) -> Result<Simulator, String> {
    let dir = Path::new(args.first().ok_or("Missing profile folder")?);
    let profile = Profile::load(dir)?;
    let mut settings = dir.join(&profile.settings);
    let mut also = profile.also.as_ref().map(|f| dir.join(f));
    let mut headers = vec![];
    let mut login = vec![];
    let mut options = args[2..].iter().cloned();
    while let Some(flag) = options.next() {
        let mut next = || options.next().ok_or("Missing option value");
        match flag.as_str() {
            "--settings" => settings = dir.join(next()?),
            "--also" => also = Some(next()?.into()),
            "--require" => {
                let name = next()?;
                headers.push((name, secret(&next()?)?));
            }
            "--require-basic" => {
                let user = secret(&next()?)?;
                let password = secret(&next()?)?;
                headers.push((
                    "authorization".into(),
                    kyubi_http_authorization::basic(&user, &password)?,
                ));
            }
            "--login-require" => {
                let name = next()?;
                login.push((name, secret(&next()?)?));
            }
            _ => return Err(USAGE.into()),
        }
    }
    Ok(Simulator {
        settings: settings_file(&settings)?.1,
        shape: profile.simulator,
        record: args.get(1).ok_or("Missing record file")?.into(),
        also,
        headers,
        login,
    })
}

/// Last refusal, kept to explain a failed traversal.
struct Explain(RefCell<Option<String>>);
impl Explain {
    fn note(&self, text: String) -> TraversalError {
        *self.0.borrow_mut() = Some(text);
        TraversalError::Source
    }
    fn finish(&self, error: TraversalError) -> String {
        match self.0.borrow_mut().take() {
            Some(text) => format!("{text} ({error})"),
            None => error.to_string(),
        }
    }
}

fn collect(runtime: &tokio::runtime::Runtime, args: &[String]) -> Result<(), String> {
    let limits = native_rest_business::policy()?;
    // Explicit executable is the reviewed installed artifact, not an adapter id.
    let plugin = PluginHost::new(
        ProcessSpec {
            executable: std::fs::canonicalize(&args[1]).map_err(|e| e.to_string())?,
            arguments: vec![],
            environment: Default::default(),
        },
        limits.process,
    )
    .map_err(|e| e.to_string())?;
    let (operator, parsed) = settings_file(Path::new(&args[3]))?;
    if parsed.mapping_sha256.is_some() {
        return Err("mapping_sha256 is set by the collecting host, not in settings".into());
    }
    if parsed.method == Method::Post {
        return Err(host::POST_GAP.into());
    }
    let mapping_bytes = read(Path::new(&args[4]), limits.mapping.document_bytes.get())?;
    let mapping =
        JsonMapping::compile(&mapping_bytes, limits.mapping).map_err(|e| e.to_string())?;
    let settings = native_rest_business::with_mapping(&operator, &mapping_bytes)?;
    let binding = native_rest_business::binding(&settings)?;
    let session = host::connect(runtime, &parsed, &args[2], &limits, &mut |r| secret(r))?;
    let _guard = runtime.enter();
    let token = kyubi_security::credentials::Resolver::environment()
        .resolve(&args[6], limits.outbox.receipt_bytes)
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
        .block_on(kyubi_ingest_json::business_reader::check(&plugin))
        .map_err(|e| e.to_string())?;
    let mut outbox = Outbox::open(
        Path::new(&args[5]),
        binding.scope.as_str(),
        binding.instance.as_str(),
        limits.outbox,
    )
    .map_err(|e| e.to_string())?;
    let explain = Explain(RefCell::new(None));
    let stop = tokio_util::sync::CancellationToken::new();
    let mut pages = 0usize;
    // The shared traversal recovers any retained page first, then pages by
    // cursor. The cursor also goes to decode_page, so a page that does not
    // state its own position can still be followed.
    let result = traverse(
        &mut outbox,
        limits.traversal,
        |cursor| {
            let page: DecodedPage = runtime.block_on(async {
                let request = json!({"settings":settings,"cursor":cursor});
                let plan = plugin
                    .plan_read("plan", &request, limits.plan)
                    .await
                    .map_err(|e| explain.note(format!("Plan refused: {e}")))?;
                let body = host::fetch(&session, &parsed, &plan)
                    .await
                    .map_err(|e| explain.note(e))?;
                let body = std::str::from_utf8(&body)
                    .map_err(|_| explain.note("The far side answered no UTF-8 text".into()))?;
                let request = json!({"settings":settings,"cursor":cursor,"body":body});
                plugin
                    .decode_page("decode", &request, &binding, limits.page)
                    .await
                    .map_err(|e| {
                        explain.note(format!(
                            "Page refused by the profile's selectors or paging: {e}"
                        ))
                    })
            })?;
            pages += 1;
            for entry in &page.submissions {
                let view = mapping
                    .inspect(&entry.payload)
                    .map_err(|_| TraversalError::Source)?;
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
            }
            RetainedPage::from_decoded(page, limits.outbox.bytes)
        },
        |entry| runtime.block_on(sender.send(entry, &stop)),
        || stop.is_cancelled(),
    )
    .map_err(|e| explain.finish(e))?;
    println!(
        "Durably acknowledged: {} in {} pages; snapshot only, not complete change history",
        result.acknowledged, pages
    );
    Ok(())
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
    if args.first().is_some_and(|s| s == "--plan") && matches!(args.len(), 2 | 3) {
        let (_, parsed) = settings_file(Path::new(&args[1]))?;
        let cursor = args.get(2).map(String::as_str);
        let plan = native_rest_business::plan(&parsed, cursor)?;
        let method = match parsed.method {
            Method::Get => "GET",
            Method::Post => "POST",
        };
        println!(
            "{}",
            json!({"method":method,"login":parsed.login.as_ref().map(|l| &l.path),"path":plan["path"],"query":plan["query"],"body":native_rest_business::plan_body(&parsed, cursor)?})
        );
        return Ok(());
    }
    if args.first().is_some_and(|s| s == "--sendable") && args.len() == 2 {
        let (_, parsed) = settings_file(Path::new(&args[1]))?;
        if parsed.method == Method::Post {
            return Err(host::POST_GAP.into());
        }
        println!("Sendable with the shared GET transport");
        return Ok(());
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(limits.runtime_threads.get())
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    if args.first().is_some_and(|s| s == "--simulate") && args.len() >= 4 {
        let simulator = simulator(&args[2..])?;
        return runtime.block_on(simulate(&args[1], simulator));
    }
    if args.first().is_some_and(|s| s == "--collect") && args.len() == 7 {
        return collect(&runtime, args);
    }
    Err(USAGE.into())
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
