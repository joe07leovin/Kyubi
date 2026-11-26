//! Runtime protobuf schemas and transport for a profile-selected gRPC method.
mod error;
use error::require;
/// Protocol-specific result and errors.
pub use error::{Error, Result};
use prost::Message;
use prost_reflect::{DescriptorPool, DynamicMessage, MessageDescriptor, MethodDescriptor};
use serde_json::Value;
use std::path::Path;
use tonic::codec::{Codec, DecodeBuf, Decoder, EncodeBuf, Encoder};
use tonic::{Request, Status, Streaming, client::Grpc, transport::Channel};

/// Select a service and method from a local schema or a reflected descriptor pool.
pub fn method(pool: &DescriptorPool, service: &str, name: &str) -> Result<MethodDescriptor> {
    let method = pool
        .get_service_by_name(service)
        .and_then(|service| service.methods().find(|method| method.name() == name))
        .ok_or(Error::Invalid("gRPC service or method missing from schema"))?;
    require(
        !method.is_client_streaming(),
        "client streaming is unsupported",
    )?;
    Ok(method)
}

/// Compile a site's schema with imports resolved relative to the supplied include roots.
pub fn load_schema(file: &Path, includes: &[std::path::PathBuf]) -> Result<DescriptorPool> {
    Ok(DescriptorPool::from_file_descriptor_set(protox::compile(
        [file],
        includes,
    )?)?)
}

struct DynamicCodec(MessageDescriptor);
struct EncodeMessage;
struct DecodeMessage(MessageDescriptor);

impl Codec for DynamicCodec {
    type Encode = DynamicMessage;
    type Decode = DynamicMessage;
    type Encoder = EncodeMessage;
    type Decoder = DecodeMessage;
    fn encoder(&mut self) -> Self::Encoder {
        EncodeMessage
    }
    fn decoder(&mut self) -> Self::Decoder {
        DecodeMessage(self.0.clone())
    }
}

impl Encoder for EncodeMessage {
    type Item = DynamicMessage;
    type Error = Status;
    fn encode(&mut self, msg: DynamicMessage, dst: &mut EncodeBuf<'_>) -> Result<(), Status> {
        msg.encode(dst)
            .map_err(|_| Status::invalid_argument("invalid outbound protobuf"))
    }
}
impl Decoder for DecodeMessage {
    type Item = DynamicMessage;
    type Error = Status;
    fn decode(&mut self, src: &mut DecodeBuf<'_>) -> Result<Option<Self::Item>, Status> {
        DynamicMessage::decode(self.0.clone(), src)
            .map(Some)
            .map_err(|_| Status::data_loss("invalid inbound protobuf"))
    }
}

/// A method bound to an authenticated channel with package-specified bounds.
pub struct Transport {
    client: Grpc<Channel>,
    method: MethodDescriptor,
    path: tonic::codegen::http::uri::PathAndQuery,
    timeout: std::time::Duration,
}

impl Transport {
    /// Bind the method. The caller supplies the channel, deadline and message budgets.
    pub fn new(
        channel: Channel,
        method: MethodDescriptor,
        incoming: usize,
        outgoing: usize,
        timeout: std::time::Duration,
    ) -> Result<Self> {
        require(
            incoming > 0 && outgoing > 0 && !timeout.is_zero(),
            "invalid gRPC transport limits",
        )?;
        let path = format!("/{}/{}", method.parent_service().full_name(), method.name()).parse()?;
        let client = Grpc::new(channel)
            .max_decoding_message_size(incoming)
            .max_encoding_message_size(outgoing);
        Ok(Self {
            client,
            method,
            path,
            timeout,
        })
    }

    fn request(&self, input: Request<Value>) -> Result<Request<DynamicMessage>> {
        let (metadata, extensions, value) = input.into_parts();
        let msg = DynamicMessage::deserialize(self.method.input(), value)?;
        let mut request = Request::from_parts(metadata, extensions, msg);
        request.set_timeout(self.timeout);
        Ok(request)
    }

    /// Execute one unary operation. An ambiguous outcome is returned to the caller.
    pub async fn unary(&mut self, input: Request<Value>) -> Result<DynamicMessage> {
        require(!self.method.is_server_streaming(), "unary method required")?;
        let request = self.request(input)?;
        self.client.ready().await?;
        let reply = self
            .client
            .unary(
                request,
                self.path.clone(),
                DynamicCodec(self.method.output()),
            )
            .await?;
        Ok(reply.into_inner())
    }

    /// Start a pull-driven stream. Consumers can await each delivery before polling again.
    pub async fn subscribe(&mut self, input: Request<Value>) -> Result<Streaming<DynamicMessage>> {
        require(
            self.method.is_server_streaming(),
            "server-streaming method required",
        )?;
        let request = self.request(input)?;
        self.client.ready().await?;
        Ok(self
            .client
            .server_streaming(
                request,
                self.path.clone(),
                DynamicCodec(self.method.output()),
            )
            .await?
            .into_inner())
    }
}

pub mod reflection;

pub mod profile;

pub mod mapping;

pub mod write;

pub mod remote;

pub mod source;
