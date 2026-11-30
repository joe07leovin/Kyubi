//! Composition of the central role; no source or command gateway is constructed here.
use kyubi_credentials::CredentialProvider;
use kyubi_engine_api::Look;
use kyubi_nexo::settings::Clock;
use serde::Deserialize;
use std::{
    num::NonZeroUsize,
    path::{Path, PathBuf},
    sync::Arc,
};
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Role {
    Central,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Authority {
    certificate: PathBuf,
    sha256: String,
    #[serde(deserialize_with = "kyubi_credentials::deserialize_reference")]
    private_key_reference: String,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    role: Role,
    runtime_threads: NonZeroUsize,
    authority: Authority,
    engine: kyubi_nexo::settings::Settings,
    door: kyubi_front_door::settings::Settings,
}
#[derive(Debug, thiserror::Error)]
pub(crate) enum Error {
    #[error("Plant configuration failed: {0}")]
    Existing(#[from] anyhow::Error),
    #[error("Plant evidence read failed: {0}")]
    Read(#[from] kyubi_core::ReadError),
    #[error("Site observation failed: {0}")]
    Api(#[from] kyubi_engine_api::Error),
    #[error("Site output failed: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Central configuration I/O failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("Central settings are not UTF-8: {0}")]
    Utf8(#[from] std::str::Utf8Error),
    #[error("Central settings are invalid: {0}")]
    Settings(#[from] toml::de::Error),
    #[error("Central credential is unavailable: {0}")]
    Credential(#[from] kyubi_credentials::CredentialError),
    #[error("Central certificate preparation failed: {0}")]
    Certificate(#[from] kyubi_security::Error),
    #[error("Central owner failed: {0}")]
    Owner(#[from] kyubi_nexo::error::Error),
    #[error("Central front door failed: {0}")]
    Door(#[from] kyubi_front_door::settings::StartError),
}
/// Wall time is captured at the composition boundary; central logic only sees the injected clock.
#[derive(Debug)]
struct SystemClock;
impl Clock for SystemClock {
    fn now_ms(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
    }
}
/// Start only the configured central role.
///
/// # Errors
/// Returns configuration, identity, storage-safety, listener or shutdown failures with their causes.
pub(crate) fn run(
    path: &Path,
    credentials: Arc<dyn CredentialProvider>,
    owners: &kyubi_core::KindOwners,
) -> Result<(), Error> {
    let bytes = kyubi_fs::read_bounded(
        path,
        kyubi_collector::settings::bootstrap()
            .runtime
            .runtime_input_max_bytes,
    )?;
    let settings: Settings = toml::from_str(std::str::from_utf8(&bytes)?)?;
    let Role::Central = settings.role;
    let material = kyubi_security::Material::read_pinned(
        &settings.authority.certificate,
        &settings.authority.sha256,
        settings.engine.certificate_bytes,
    )?;
    let secret = credentials.resolve(
        &settings.authority.private_key_reference,
        settings.engine.certificate_bytes,
    )?;
    let authority = kyubi_security::issue::Identity::from_pem(material.bytes(), secret.expose())?;
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let copies = kyubi_nexo::WalCopies::new(
        settings.engine.clone(),
        clock.clone(),
        Arc::new(crate::replica::ImportAlarms),
    )
    .with_owners(owners.clone());
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(settings.runtime_threads.get())
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let stop = tokio_util::sync::CancellationToken::new();
        let signal = tokio::spawn(kyubi_base::launch::stop_on_signal(stop.clone()));
        let policy = kyubi_process::health::Settings::configured()?;
        let reserve = policy
            .as_ref()
            .map(|policy| policy.storage_reserve_bytes.get());
        let supervision = match policy {
            Some(policy) => Some(kyubi_process::health::Supervisor::start(policy).await?),
            None => None,
        };
        if let Some(supervisor) = &supervision {
            supervisor.storage(settings.engine.directory.clone())?;
        }
        let service =
            match kyubi_nexo::Service::start(settings.engine, clock, authority, Box::new(copies))
                .await
            {
                Ok(service) => service,
                Err(error) => {
                    if let Some(supervisor) = supervision {
                        supervisor.watch().blocked();
                        tracing::error!(
                            "Central storage is blocked; restore it before restarting: {error}"
                        );
                        stop.cancelled().await;
                        supervisor.close().await?;
                    }
                    signal.abort();
                    return Err(error.into());
                }
            };
        let engine = kyubi_front_door::Engine {
            link: Some(service.clone()),
            link_admin: Some(service.clone()),
            look: service.clone(),
            audit: service.clone(),
            jobs: None,
            run: None,
            setup: None,
            context: None,
            act: None,
            move_data: None,
            schemas: None,
            ask_schemas: None,
            ask_setup: None,
            ask_uploads: None,
            ask_field: None,
            data: None,
            ask_data: None,
            uploads: None,
            rules: None,
            learning: None,
            writes: None,
            ask: None,
        };
        let server = kyubi_front_door::Server::bind(settings.door, engine, credentials).await?;
        println!(
            "READY {} (central verified copies; no sources)",
            server.local_addr()?
        );
        if let (Some(supervisor), Some(reserve)) = (&supervision, reserve) {
            let current = service.clone();
            supervisor.using(Arc::new(move || {
                let service = current.clone();
                Box::pin(async move { service.health(reserve).await })
            }))?;
            supervisor.watch().running();
        }
        let served = server.serve(stop.cancelled()).await;
        if let Some(supervisor) = supervision {
            supervisor.close().await?;
        }
        let closed = service.shutdown().await;
        signal.abort();
        served?;
        closed?;
        Ok(())
    })
}
#[derive(Debug)]
struct PlantLook(kyubi_engine_api::sites::Site);
#[async_trait::async_trait]
impl kyubi_engine_api::Look for PlantLook {
    async fn look(
        &self,
        _: &kyubi_engine_api::Caller,
        query: kyubi_engine_api::LookQuery,
        budget: kyubi_engine_api::ReadBudget,
    ) -> Result<kyubi_engine_api::LookReply, kyubi_engine_api::Error> {
        let kyubi_engine_api::LookQuery::Sites { after, limit } = query else {
            return Err(kyubi_engine_api::Error::Unsupported);
        };
        if limit > budget.items {
            return Err(kyubi_engine_api::Error::Budget);
        }
        let items = if after
            .as_ref()
            .is_none_or(|after| self.0.log.0.edge.as_str() > after.as_str())
        {
            vec![self.0.clone()]
        } else {
            vec![]
        };
        let page = kyubi_engine_api::Page { items, next: None };
        if let Err(cause) = kyubi_process::encode_bounded(&page, budget.bytes.get()) {
            tracing::debug!(%cause, "site response exceeded its captured budget");
            return Err(kyubi_engine_api::Error::Budget);
        }
        Ok(kyubi_engine_api::LookReply::Sites(page))
    }
}
/// Read this plant's verified status without opening any listener.
///
/// # Errors
/// Returns settings, storage safety, evidence verification or output errors.
pub(crate) fn plant_sites(config: &Path, owners: &kyubi_core::KindOwners) -> Result<(), Error> {
    use kyubi_core::LogReplay;
    // The applied site (base file plus reviewed settings), the one `run` seals with.
    let channels = kyubi_collector::workspace::load(config)?;
    let reader = kyubi_collector::log_view::open(&channels.log_dir(), owners)?;
    let log = reader.log().clone();
    let head = reader.head();
    let clock = SystemClock;
    let now = clock.now_ms();
    let policy = kyubi_collector::settings::bootstrap().inspection;
    let since = head.and_then(|h| {
        kyubi_core::SeqId::new(
            h.id()
                .get()
                .saturating_sub(policy.scan_records.get() as u64),
        )
        .ok()
    });
    let mut last_time = None;
    let captured_site = channels.site;
    let mut site = log.edge.clone();
    reader.visit_since_blocking(since, |row| {
        // A row whose site is unknown says nothing about the site; the last known one stands.
        if let Ok(known) = row.site(&log) {
            site = known.clone();
        }
        if let kyubi_core::Record::RawPayload(reading) = row.record() {
            last_time = Some(reading.t_wall.get());
        }
        true
    })?;
    let site = captured_site.unwrap_or(site);
    let look = PlantLook(kyubi_engine_api::sites::Site {
        site: kyubi_engine_api::Name::new(site.as_str())?,
        log: kyubi_engine_api::LogName(log),
        head: head.map(|h| kyubi_engine_api::sites::Head {
            sequence: h.id().get(),
            hash: h.hash().to_string(),
        }),
        last_contact: None,
        last_record_time: last_time,
        delay_ms: last_time.map(|t| now.saturating_sub(t).max(0) as u64),
        refusals: 0,
        last_refusal: None,
        revoked: false,
    });
    let runtime = tokio::runtime::Builder::new_current_thread().build()?;
    let reply = runtime.block_on(
        look.look(
            &kyubi_engine_api::Caller::anonymous(),
            kyubi_engine_api::LookQuery::Sites {
                after: None,
                limit: NonZeroUsize::MIN,
            },
            kyubi_engine_api::ReadBudget {
                calls: NonZeroUsize::MIN,
                items: NonZeroUsize::MIN,
                bytes: kyubi_collector::settings::bootstrap()
                    .runtime
                    .runtime_input_max_bytes,
            },
        ),
    )?;
    if let kyubi_engine_api::LookReply::Sites(page) = reply {
        println!("{}", serde_json::to_string(&page)?);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn central_role_rejects_sources_and_an_unknown_role() {
        let seed = include_str!("../../../config/nexo.toml");
        assert!(toml::from_str::<Settings>(seed).is_ok());
        assert!(toml::from_str::<Settings>(&format!("sources = []\n{seed}")).is_err());
        assert!(
            toml::from_str::<Settings>(&seed.replace("role = \"central\"", "role = \"plant\""))
                .is_err()
        );
    }
    #[tokio::test]
    async fn plant_sites_uses_the_central_page_shape_and_respects_read_budget()
    -> Result<(), kyubi_engine_api::Error> {
        let look = PlantLook(kyubi_engine_api::sites::Site {
            site: kyubi_engine_api::Name::new("plant-one")?,
            log: kyubi_engine_api::LogName::try_from("box-one/raw".to_owned())?,
            head: None,
            last_contact: None,
            last_record_time: None,
            delay_ms: None,
            refusals: 0,
            last_refusal: None,
            revoked: false,
        });
        let budget = kyubi_engine_api::ReadBudget {
            calls: NonZeroUsize::MIN,
            items: NonZeroUsize::MIN,
            bytes: NonZeroUsize::MAX,
        };
        let caller = kyubi_engine_api::Caller::anonymous();
        let page = look
            .look(
                &caller,
                kyubi_engine_api::LookQuery::Sites {
                    after: None,
                    limit: NonZeroUsize::MIN,
                },
                budget,
            )
            .await?;
        assert!(
            matches!(page, kyubi_engine_api::LookReply::Sites(page) if page.items.len() == 1 && page.next.is_none())
        );
        assert_eq!(
            look.look(
                &caller,
                kyubi_engine_api::LookQuery::Sites {
                    after: None,
                    limit: NonZeroUsize::MAX
                },
                budget
            )
            .await
            .err(),
            Some(kyubi_engine_api::Error::Budget)
        );
        let before = look
            .look(
                &caller,
                kyubi_engine_api::LookQuery::Sites {
                    after: Some(kyubi_engine_api::Name::new("aaa")?),
                    limit: NonZeroUsize::MIN,
                },
                budget,
            )
            .await?;
        assert!(
            matches!(before, kyubi_engine_api::LookReply::Sites(page) if page.items.len() == 1)
        );
        let after = look
            .look(
                &caller,
                kyubi_engine_api::LookQuery::Sites {
                    after: Some(kyubi_engine_api::Name::new("box-one")?),
                    limit: NonZeroUsize::MIN,
                },
                budget,
            )
            .await?;
        assert!(matches!(after, kyubi_engine_api::LookReply::Sites(page) if page.items.is_empty()));
        let small = kyubi_engine_api::ReadBudget {
            bytes: NonZeroUsize::MIN,
            ..budget
        };
        assert_eq!(
            look.look(
                &caller,
                kyubi_engine_api::LookQuery::Sites {
                    after: None,
                    limit: NonZeroUsize::MIN
                },
                small
            )
            .await
            .err(),
            Some(kyubi_engine_api::Error::Budget)
        );
        Ok(())
    }
}
