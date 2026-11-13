//! Package entry point; collection uses shared host transport/durability.
use kyubi_core::credentials::CredentialProvider;
use kyubi_ingest_json::{
    business_reader::{self, Limits},
    delivery::IngressSender,
    http_read::{HttpReadConfig, HttpReadTransport, TrustRoots},
    mapping::JsonMapping,
    outbox::Outbox,
    plugin::read::{DecodedPage, PageBinding},
    plugin_host::{PluginHost, ProcessSpec},
    traversal::{RetainedPage, TraversalError, traverse},
};
use native_openmaint::cmdbuild::{BASE_SUFFIX, Profile, SESSION_HEADER};
use serde_json::{Value, json};
use std::{cell::Cell, io::Read, num::NonZeroUsize, path::Path};

const SESSION_BYTES: usize = 4096;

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

/// Installed artifact, endpoint and settings shared by preview and collect.
struct Source {
    host: PluginHost,
    transport: HttpReadTransport,
    settings: Value,
    profile: Profile,
    binding: PageBinding,
    /// Last non-success HTTP status, kept to explain a failed traversal.
    status: Cell<Option<u16>>,
}
impl Source {
    fn open(
        runtime: &tokio::runtime::Runtime,
        limits: &Limits,
        artifact: &str,
        endpoint: &str,
        settings: &str,
    ) -> Result<Self, String> {
        // Explicit executable is the reviewed installed artifact, not an adapter id.
        let host = PluginHost::new(
            ProcessSpec {
                executable: std::fs::canonicalize(artifact).map_err(|e| e.to_string())?,
                arguments: vec![],
                environment: Default::default(),
            },
            limits.process,
        )
        .map_err(|e| e.to_string())?;
        let settings: Value = serde_json::from_slice(&read(
            Path::new(settings),
            limits.mapping.document_bytes.get(),
        )?)
        .map_err(|_| "Invalid settings")?;
        let profile = Profile::load(&settings)?;
        let binding = native_openmaint::binding(&settings)?;
        if !endpoint.ends_with(BASE_SUFFIX) {
            return Err(format!("Endpoint must end in {BASE_SUFFIX} (REST v3 only)"));
        }
        let session = kyubi_security::credentials::Resolver::environment()
            .resolve(
                &profile.session,
                NonZeroUsize::new(SESSION_BYTES).ok_or("Invalid session budget")?,
            )
            .map_err(|_| {
                format!(
                    "Missing openMAINT session: provision one in {} before collecting",
                    profile.session
                )
            })?;
        if session.expose().is_empty() || !session.expose().bytes().all(|b| (33..=126).contains(&b))
        {
            return Err(format!("Invalid openMAINT session in {}", profile.session));
        }
        let _guard = runtime.enter();
        let transport = HttpReadTransport::new(
            HttpReadConfig {
                base_url: endpoint.into(),
                headers: vec![
                    ("Accept".into(), "application/json".into()),
                    (SESSION_HEADER.into(), session.expose().into()),
                ],
                allow_loopback_http: true,
                trust: TrustRoots::System,
            },
            limits.http,
        )
        .map_err(|e| e.to_string())?;
        runtime
            .block_on(business_reader::check(&host))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            host,
            transport,
            settings,
            profile,
            binding,
            status: Cell::new(None),
        })
    }
    /// One page: plan, one GET (never retried), decode with its cursor.
    fn page(
        &self,
        runtime: &tokio::runtime::Runtime,
        limits: &Limits,
        cursor: Option<&str>,
    ) -> Result<DecodedPage, TraversalError> {
        runtime.block_on(async {
            let request = json!({"settings":self.settings,"cursor":cursor});
            let plan = self
                .host
                .plan_read("plan", &request, limits.plan)
                .await
                .map_err(|_| TraversalError::Source)?;
            let response = self
                .transport
                .get(&plan)
                .await
                .map_err(|_| TraversalError::Source)?;
            if response.ensure_success().is_err() {
                self.status.set(Some(response.status));
                return Err(TraversalError::Source);
            }
            let body = std::str::from_utf8(&response.body).map_err(|_| TraversalError::Source)?;
            let request = json!({"settings":self.settings,"cursor":cursor,"body":body});
            self.host
                .decode_page("decode", &request, &self.binding, limits.page)
                .await
                .map_err(|_| TraversalError::Source)
        })
    }
    /// Visible cause; an expired session is never retried or renewed here.
    fn explain(&self, error: impl std::fmt::Display) -> String {
        match self.status.get() {
            Some(401) => format!(
                "openMAINT rejected the session (HTTP 401): the session in {} is expired or invalid. Provision a new session and run again; nothing was retried and no unconfirmed page was accepted",
                self.profile.session
            ),
            Some(403) => format!(
                "openMAINT denied reading {} (HTTP 403): grant read permission to the session's user",
                self.profile.class_name
            ),
            Some(status) => format!("openMAINT returned HTTP {status}; {error}"),
            None => error.to_string(),
        }
    }
}

fn run(args: &[String]) -> Result<(), String> {
    let limits = native_openmaint::policy()?;
    if args.first().is_some_and(|s| s == "--package-manifest") && args.len() == 4 {
        let manifest = native_openmaint::manifest(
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
            native_openmaint::dispatch,
        )
        .map_err(|e| e.to_string());
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(limits.runtime_threads.get())
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    if args.first().is_some_and(|s| s == "--simulate") && args.len() == 4 {
        return runtime.block_on(native_openmaint::simulator::simulate(
            &args[1],
            Path::new(&args[2]),
            &args[3],
        ));
    }
    if args.first().is_some_and(|s| s == "--preview") && args.len() == 4 {
        let source = Source::open(&runtime, &limits, &args[1], &args[2], &args[3])?;
        let page = source
            .page(&runtime, &limits, None)
            .map_err(|e| source.explain(e))?;
        println!(
            "{}",
            json!({
                "scope":source.binding.scope.as_str(),"instance":source.binding.instance.as_str(),
                "resource":source.profile.class_name,"entity_kind":source.binding.entity_kind.as_str(),
                "page_records":page.submissions.len(),"has_more":page.next_token.is_some(),
            })
        );
        return Ok(());
    }
    if args.first().is_some_and(|s| s == "--collect") && args.len() == 6 {
        let source = Source::open(&runtime, &limits, &args[1], &args[2], &args[3])?;
        let token = kyubi_security::credentials::Resolver::environment()
            .resolve(&args[5], limits.outbox.receipt_bytes)
            .map_err(|e| e.to_string())?;
        let address = source.settings["ingress"]
            .as_str()
            .ok_or("Missing ingress address")?
            .parse()
            .map_err(|_| "Invalid ingress address")?;
        let _guard = runtime.enter();
        let sender = IngressSender::new(address, token.expose().into(), limits.http)
            .map_err(|e| e.to_string())?;
        let mapping = JsonMapping::compile(native_openmaint::MAPPING, limits.mapping)
            .map_err(|e| e.to_string())?;
        let mut outbox = Outbox::open(
            Path::new(&args[4]),
            source.binding.scope.as_str(),
            source.binding.instance.as_str(),
            limits.outbox,
        )
        .map_err(|e| e.to_string())?;
        let stop = tokio_util::sync::CancellationToken::new();
        // The shared traversal recovers any retained page first, then pages
        // by cursor. The cursor goes to decode_page because CMDBuild pages
        // carry no offset of their own.
        let result = traverse(
            &mut outbox,
            limits.traversal,
            |cursor| {
                let page = source.page(&runtime, &limits, cursor)?;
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
        .map_err(|e| source.explain(e))?;
        println!(
            "Durably acknowledged: {}; snapshot only, not complete change history",
            result.acknowledged
        );
        return Ok(());
    }
    Err("Use --simulate host:port records.json fixture-session; --preview installed-artifact endpoint settings.json; --collect installed-artifact endpoint settings.json outbox.db env:NAME; or --package-manifest artifact hash bytes".into())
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
