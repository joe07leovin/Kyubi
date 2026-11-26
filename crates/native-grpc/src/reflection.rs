//! Discover a service and its transitive imports in a single v1 reflection exchange.
use crate::{Error, Result, error::require};
use prost::Message;
use prost_reflect::DescriptorPool;
use std::{num::NonZeroUsize, time::Duration};
use tonic::{Request, transport::Channel};
use tonic_reflection::pb::v1::{
    ServerReflectionRequest, ServerReflectionResponse, server_reflection_request::MessageRequest,
    server_reflection_response::MessageResponse,
};

/// Load descriptors for the requested service, preserving connection authentication metadata.
pub async fn discover(
    channel: Channel,
    request: Request<String>,
    byte_limit: NonZeroUsize,
    file_limit: NonZeroUsize,
    deadline: Duration,
) -> Result<DescriptorPool> {
    at(
        channel,
        request,
        byte_limit,
        file_limit,
        deadline,
        tonic::codegen::http::uri::PathAndQuery::from_static(
            "/grpc.reflection.v1.ServerReflection/ServerReflectionInfo",
        ),
    )
    .await
}

pub(crate) async fn at(
    channel: Channel,
    request: Request<String>,
    byte_limit: NonZeroUsize,
    file_limit: NonZeroUsize,
    deadline: Duration,
    path: tonic::codegen::http::uri::PathAndQuery,
) -> Result<DescriptorPool> {
    let mut client = tonic::client::Grpc::new(channel)
        .max_encoding_message_size(byte_limit.get())
        .max_decoding_message_size(byte_limit.get());
    let (metadata, extensions, service) = request.into_parts();
    let query = ServerReflectionRequest {
        host: String::new(),
        message_request: Some(MessageRequest::FileContainingSymbol(service.clone())),
    };
    let mut request =
        Request::from_parts(metadata, extensions, futures_util::stream::iter([query]));
    request.set_timeout(deadline);
    tokio::time::timeout(deadline, async {
        client.ready().await?;
        let codec =
            tonic_prost::ProstCodec::<ServerReflectionRequest, ServerReflectionResponse>::default();
        let mut stream = client.streaming(request, path, codec).await?.into_inner();
        let response = stream
            .message()
            .await?
            .ok_or(Error::Invalid("missing reflection response"))?;
        let Some(MessageResponse::FileDescriptorResponse(files)) = response.message_response else {
            return Err(Error::Invalid(
                "reflection did not return the requested schema",
            ));
        };
        require(
            files.file_descriptor_proto.len() <= file_limit.get(),
            "reflection file limit exceeded",
        )?;
        let files = files
            .file_descriptor_proto
            .iter()
            .map(|bytes| prost_types::FileDescriptorProto::decode(bytes.as_slice()))
            .collect::<Result<Vec<_>, _>>()?;
        let pool = DescriptorPool::from_file_descriptor_set(prost_types::FileDescriptorSet {
            file: files,
        })?;
        require(
            pool.get_service_by_name(&service).is_some(),
            "reflected service is missing",
        )?;
        Ok(pool)
    })
    .await?
}
