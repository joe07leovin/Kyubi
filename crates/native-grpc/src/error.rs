/// Protocol failures contain reviewed descriptions or a bounded status code.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Shared authentication or admission failed.
    #[error(transparent)]
    Http(#[from] kyubi_http_common::Error),
    /// Invalid message, configuration, or session state.
    #[error("{0}")]
    Invalid(&'static str),
    /// Invalid JSON message.
    #[error("Invalid JSON message")]
    Json(#[from] serde_json::Error),
    /// Invalid local protobuf schema.
    #[error("Invalid local protobuf schema")]
    Schema(#[from] protox::Error),
    /// Invalid protobuf descriptor.
    #[error("Invalid protobuf descriptor")]
    Descriptor(#[from] prost_reflect::DescriptorError),
    /// Invalid protobuf bytes.
    #[error("Invalid protobuf bytes")]
    Protobuf(#[from] prost::DecodeError),
    /// Profile mapping failed.
    #[error("Profile mapping failed")]
    Mapping(#[from] kyubi_clr::Error),
    /// Schema I/O failed.
    #[error("Schema I/O failed")]
    Io(#[from] std::io::Error),
    /// Invalid method URI.
    #[error("Invalid method URI")]
    Uri(#[from] tonic::codegen::http::uri::InvalidUri),
    /// gRPC connection failed.
    #[error("gRPC connection failed")]
    Connection(#[from] tonic::transport::Error),
    /// gRPC deadline exceeded.
    #[error("gRPC deadline exceeded")]
    Timeout(#[from] tokio::time::error::Elapsed),
    /// Peer-supplied status text and metadata are excluded.
    #[error("gRPC request failed with {0}")]
    Rpc(tonic::Code),
}
/// Result of an adapter operation.
pub type Result<T, E = Error> = std::result::Result<T, E>;

pub(crate) fn require(condition: bool, message: &'static str) -> Result<()> {
    if condition {
        Ok(())
    } else {
        Err(Error::Invalid(message))
    }
}
impl From<tonic::Status> for Error {
    fn from(status: tonic::Status) -> Self {
        Self::Rpc(status.code())
    }
}
