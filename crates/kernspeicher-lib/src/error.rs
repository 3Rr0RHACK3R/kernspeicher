use thiserror::Error;

#[derive(Debug, Error)]
pub enum KernError {
    #[error("process not found: {0}")]
    ProcessNotFound(String),
    #[error("platform error: {0}")]
    Platform(String),
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("no such field: {0}")]
    NoSuchField(String),
    #[error("no such struct: {0}")]
    NoSuchStruct(String),
    #[error("no such root: {0}")]
    NoSuchRoot(String),
    #[error("bad signature pattern: {0}")]
    BadSignature(String),
    #[error("signature matched {0} times, expected exactly 1")]
    SignatureAmbiguous(usize),
    #[error("signature not found")]
    SignatureNotFound,
    #[error("buffer size mismatch: expected {expected}, got {got}")]
    SizeMismatch { expected: usize, got: usize },
    #[error("attempted write on a read-only handle")]
    ReadOnly,
    #[error("pointer arithmetic overflowed")]
    AddressOverflow,
    #[error("unsupported resolve kind: {0}")]
    UnsupportedResolve(String),
    #[error("invalid value scan: {0}")]
    InvalidScan(String),
}

pub type Result<T> = std::result::Result<T, KernError>;
