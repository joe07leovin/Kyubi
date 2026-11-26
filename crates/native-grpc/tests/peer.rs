//! Discover a real loopback service, read unary and streamed values, then cut the wire.
use anyhow::{Context, Result};
use native_grpc::{Transport, method, reflection::discover};
use std::{num::NonZeroUsize, time::Duration};
use tokio::{
    io::copy_bidirectional,
    net::{TcpListener, TcpStream},
};
use tokio_stream::wrappers::TcpListenerStream;
use tonic::{
    Request,
    transport::{Endpoint, Server},
};

#[tokio::test]
async fn reflected_method_and_dropped_stream() -> Result<()> {
    let upstream = TcpListener::bind("127.0.0.1:0").await?;
    let addr = upstream.local_addr()?;
    let (_reporter, health) = tonic_health::server::health_reporter();
    let health =
        tonic::service::interceptor::InterceptedService::new(health, |request: Request<()>| {
            if request.metadata().contains_key("authorization") {
                Ok(request)
            } else {
                Err(tonic::Status::unauthenticated("missing credential"))
            }
        });
    let reflection = tonic_reflection::server::Builder::configure()
        .register_encoded_file_descriptor_set(tonic_health::pb::FILE_DESCRIPTOR_SET)
        .build_v1()?;
    let server = tokio::spawn(
        Server::builder()
            .add_service(health)
            .add_service(reflection)
            .serve_with_incoming(TcpListenerStream::new(upstream)),
    );
    let proxy = TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}", proxy.local_addr()?);
    let wire = tokio::spawn(async move {
        let (mut downstream, _) = proxy.accept().await?;
        let mut peer = TcpStream::connect(addr).await?;
        copy_bidirectional(&mut downstream, &mut peer).await
    });
    let deadline = Duration::from_secs(5);
    let channel = Endpoint::from_shared(url)?
        .timeout(deadline)
        .connect()
        .await?;
    let service = "grpc.health.v1.Health";
    let budget = NonZeroUsize::new(65536).context("budget")?;
    let pool = discover(
        channel.clone(),
        Request::new(service.to_owned()),
        budget,
        budget,
        deadline,
    )
    .await?;
    let bind = |name| {
        Transport::new(
            channel.clone(),
            method(&pool, service, name)?,
            budget.get(),
            budget.get(),
            deadline,
        )
    };
    let body = || serde_json::json!({"service":""});
    assert!(bind("Check")?.unary(Request::new(body())).await.is_err());
    let input = || {
        let mut request = Request::new(body());
        request.metadata_mut().insert(
            "authorization",
            tonic::metadata::MetadataValue::from_static("test-only"),
        );
        request
    };
    let reply = bind("Check")?.unary(input()).await?;
    assert_eq!(serde_json::to_value(reply)?["status"], "SERVING");
    let profile: native_grpc::profile::Profile = serde_json::from_value(serde_json::json!({
        "service":service, "read":"List", "subscribe":"Watch", "approved_write":"Check",
        "request":{}, "incoming_bytes":budget, "outgoing_bytes":budget, "timeout_ms":5000
    }))?;
    use kyubi_command_contract::{
        command::CommandId,
        write::{NativeWrite, NotSentReason, WriteDriver, WriteOutcome, WriteTimeout},
    };
    use kyubi_core::{ChannelAddress, DeviceId, PayloadEncoding, SourceChannel};
    let target = SourceChannel {
        device: DeviceId::new("loopback")?,
        adapter: "grpc".into(),
        address: ChannelAddress::new("check")?,
        encoding: PayloadEncoding::Json,
    };
    let timeout = WriteTimeout::from_millis(1000).context("bad timeout")?;
    let command = NativeWrite::new(CommandId::new("write")?, target.clone(), 0, timeout)
        .with_parameters(serde_json::to_vec(&body())?);
    let mut driver = native_grpc::write::Driver::open(
        target.clone(),
        &profile,
        &pool,
        channel.clone(),
        input().metadata().clone(),
    )?;
    assert!(matches!(
        driver.write(&command).await,
        WriteOutcome::Accepted(_)
    ));
    let invalid =
        NativeWrite::new(CommandId::new("invalid")?, target, 0, timeout).with_parameters(vec![255]);
    assert_eq!(
        driver.write(&invalid).await,
        WriteOutcome::NotSent(NotSentReason::InvalidValue)
    );
    let mut updates = bind("Watch")?.subscribe(input()).await?;
    assert!(updates.message().await?.is_some());
    wire.abort();
    assert!(
        tokio::time::timeout(deadline, updates.message())
            .await?
            .is_err()
    );
    server.abort();
    Ok(())
}
