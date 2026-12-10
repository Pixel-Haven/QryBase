use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Stable machine-readable error codes shared across `qrybase-core`, FFI, and UI shells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    InvalidArgument,
    InvalidOrigin,
    UnsupportedFeature,
    SafeModeBlocked,
    TransportFailed,
    TlsVerificationFailed,
    AuthenticationFailed,
    PermissionDenied,
    NotFound,
    Conflict,
    CursorExpired,
    RateLimited,
    CryptoFailed,
    StorageFailed,
    Internal,
}

/// Typed core error carrying a stable [`ErrorCode`] without exposing secrets.
#[derive(Debug, Error)]
#[error("{code:?}: {message}")]
pub struct QbError {
    code: ErrorCode,
    message: String,
}

impl QbError {
    #[must_use]
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    #[must_use]
    pub const fn code(&self) -> ErrorCode {
        self.code
    }

    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

pub type QbResult<T> = Result<T, QbError>;
