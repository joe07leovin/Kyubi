//! Gateway composition root: the one place that chooses the intake transport.
//! The library it composes knows no transport or device protocol.
use clap::Parser;
use kyubi_core::BoxFuture;
use kyubi_gateway::intake::{Delivery, Intake, IntakeError, Results, Unavailable};
use std::sync::Arc;
#[derive(Parser)]
struct Args {
    #[arg(long)]
    config: std::path::PathBuf,
    /// Print policy, approved writers and targets without opening the write log or any device.
    #[arg(long)]
    describe: bool,
    /// Existing workspace settings.db, edited by Kyubi F1 or reviewed settings files.
    #[arg(long)]
    settings_database: Option<std::path::PathBuf>,
    /// Base collector configuration bound by the reviewed collection revision.
    #[arg(long, requires = "workspace_store")]
    workspace_config: Option<std::path::PathBuf>,
    /// Explicit existing mapping store; no location guessing or automatic recovery.
    #[arg(long, requires = "workspace_config")]
    workspace_store: Option<std::path::PathBuf>,
}
/// Broker intake: the actor comes from the ACL-bound topic, never the payload.
struct BrokerIntake {
    inner: kyubi_command_mqtt::CommandMqtt,
    topics: kyubi_command_mqtt::TopicLayout,
    edge: String,
}
impl Intake for BrokerIntake {
    fn next(&mut self) -> BoxFuture<'_, Result<Option<Delivery>, IntakeError>> {
        Box::pin(async move {
            let Some(delivery) = self
                .inner
                .next()
                .await
                .map_err(|_| IntakeError::Unavailable)?
            else {
                return Ok(None);
            };
            let (actor, action) = self
                .topics
                .request_parts(&delivery.topic, &self.edge)
                .ok_or(IntakeError::Contract)?;
            Ok(Some(Delivery {
                actor: actor.to_owned(),
                action: action.to_owned(),
                retained: delivery.retained,
                payload: delivery.payload,
            }))
        })
    }
}
struct BrokerResults {
    sender: kyubi_command_mqtt::ResultSender,
    edge: String,
}
impl Results for BrokerResults {
    fn send<'a>(&'a self, actor: &'a str, body: Vec<u8>) -> BoxFuture<'a, Result<(), Unavailable>> {
        Box::pin(async move {
            self.sender
                .send(&self.edge, actor, body)
                .await
                .map_err(|_| Unavailable)
        })
    }
}
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Args::parse();
    let policy = match args.settings_database {
        Some(path) => {
            use kyubi_core::configuration::ConfigurationRepository as _;
            kyubi_config::Database::read(&path)?.snapshot()?.policy
        }
        None => kyubi_config::bootstrap_policy()?,
    };
    let credentials = kyubi_security::credentials::Resolver::environment();
    let mut config = kyubi_gateway::config::Config::load(&args.config, &policy).await?;
    use kyubi_core::credentials::CredentialProvider as _;
    credentials.validate(&config.username)?;
    credentials.validate(&config.password)?;
    if let (Some(configuration), Some(store)) = (
        args.workspace_config.as_deref(),
        args.workspace_store.as_deref(),
    ) {
        config
            .select_workspace(configuration, store, &policy)
            .await?;
    }
    // The intake's own address layout; the gateway binds it into its digest unread.
    let topics: kyubi_command_mqtt::TopicLayout = match config.topics.clone() {
        Some(table) => toml::Value::Table(table).try_into()?,
        None => Default::default(),
    };
    topics.validate()?;
    if args.describe {
        println!("{}", config.describe()?);
        return Ok(());
    }
    policy.validate()?;
    let (username, password) = config.credentials(
        &credentials,
        policy
            .runtime
            .runtime_input_max_bytes
            .min(std::num::NonZeroUsize::from(std::num::NonZeroU16::MAX)),
    )?;
    let layout = config.layout()?.clone();
    let mqtt = kyubi_command_mqtt::CommandMqtt::local(
        &config.broker_host,
        config.broker_port,
        &format!("{}{}", config.edge, layout.intake.client_suffix),
        username.expose(),
        password.expose(),
        &config.edge,
    )
    .await?
    .with_topics(topics.clone(), &config.edge)?;
    let results = Arc::new(BrokerResults {
        sender: mqtt.sender(),
        edge: config.edge.clone(),
    });
    let intake = Box::new(BrokerIntake {
        inner: mqtt,
        topics,
        edge: config.edge.clone(),
    });
    let drivers = Arc::new(kyubi_gateway::runtime::PackageDrivers::new(&config)?);
    Ok(kyubi_gateway::runtime::run(
        config,
        policy,
        intake,
        results,
        drivers,
        Box::pin(kyubi_gateway::runtime::shutdown_signal()),
    )
    .await?)
}
