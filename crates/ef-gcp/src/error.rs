//! What can go wrong talking to Firestore, in terms the UI can act on.

use crate::ConvertError;
use core::fmt;

/// The server's refusal, by kind. Each kind has a different remedy in the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The principal may not do this (`PERMISSION_DENIED`).
    PermissionDenied,
    /// The credential is missing, expired or revoked (`UNAUTHENTICATED`).
    Unauthenticated,
    /// The document or database does not exist (`NOT_FOUND`).
    NotFound,
    /// A create found the document already there (`ALREADY_EXISTS`).
    AlreadyExists,
    /// A precondition failed, or the query needs an index (`FAILED_PRECONDITION`).
    FailedPrecondition,
    /// The request is malformed (`INVALID_ARGUMENT`).
    InvalidArgument,
    /// A transaction lost a race (`ABORTED`).
    Aborted,
    /// Quota or rate limit (`RESOURCE_EXHAUSTED`).
    ResourceExhausted,
    /// The request was cancelled (`CANCELLED`).
    Cancelled,
    /// No answer in time: for a write the outcome is unknown (`DEADLINE_EXCEEDED`).
    DeadlineExceeded,
    /// The service could not be reached: for a write the outcome is unknown (`UNAVAILABLE`).
    Unavailable,
    /// Any other status.
    Other,
}

impl Failure {
    /// Whether a write that failed this way may still have been applied. Every kind that is not
    /// the server refusing the write: that includes [`Self::Other`], which is what a connection
    /// that breaks mid-call is reported as.
    #[must_use]
    pub const fn outcome_unknown(self) -> bool {
        matches!(
            self,
            Self::DeadlineExceeded | Self::Unavailable | Self::Cancelled | Self::Other
        )
    }

    pub(crate) fn from_code(code: tonic::Code) -> Self {
        match code {
            tonic::Code::PermissionDenied => Self::PermissionDenied,
            tonic::Code::Unauthenticated => Self::Unauthenticated,
            tonic::Code::NotFound => Self::NotFound,
            tonic::Code::AlreadyExists => Self::AlreadyExists,
            tonic::Code::FailedPrecondition => Self::FailedPrecondition,
            tonic::Code::InvalidArgument => Self::InvalidArgument,
            tonic::Code::Aborted => Self::Aborted,
            tonic::Code::ResourceExhausted => Self::ResourceExhausted,
            tonic::Code::Cancelled => Self::Cancelled,
            tonic::Code::DeadlineExceeded => Self::DeadlineExceeded,
            tonic::Code::Unavailable => Self::Unavailable,
            _ => Self::Other,
        }
    }
}

/// An error from this crate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The endpoint is not a usable address.
    Endpoint(String),
    /// The connection could not be made.
    Connect(String),
    /// The server answered with a status.
    Status {
        /// The kind of refusal.
        failure: Failure,
        /// The server's message, verbatim.
        message: String,
    },
    /// The server sent a value this build cannot represent.
    Convert(ConvertError),
    /// A credential could not be read or used. The message never holds a secret.
    Credential(String),
    /// What was asked for is not something this build sends yet. Nothing went to the server.
    Unsupported(String),
}

impl Error {
    pub(crate) fn credential(message: impl Into<String>) -> Self {
        Self::Credential(message.into())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Endpoint(message) => write!(f, "bad endpoint: {message}"),
            Self::Connect(message) => write!(f, "could not connect: {message}"),
            Self::Status { failure, message } => write!(f, "{failure:?}: {message}"),
            Self::Convert(error) => write!(f, "{error}"),
            Self::Credential(message) | Self::Unsupported(message) => write!(f, "{message}"),
        }
    }
}

impl core::error::Error for Error {}

impl From<tonic::Status> for Error {
    fn from(status: tonic::Status) -> Self {
        Self::Status {
            failure: Failure::from_code(status.code()),
            message: status.message().to_owned(),
        }
    }
}

impl From<ConvertError> for Error {
    fn from(error: ConvertError) -> Self {
        Self::Convert(error)
    }
}
