use crate::memory::Memory;
use axum::http::StatusCode;
use serde_json::{Value, json};

pub type Result<T> = std::result::Result<T, Error>;

/// What went wrong with an operation, as every surface reports it. Starting
/// and stopping Portable, where someone reads the message, uses `anyhow`.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Invalid(String),
    #[error("{0} not found")]
    NotFound(String),
    #[error("this app is not allowed to do that (needs {0})")]
    Forbidden(&'static str),
    /// The caller edited an outdated copy. Carries the current one to merge with.
    #[error(
        "the memory changed since you read it; merge with `current` and retry using its revision"
    )]
    Conflict(Box<Memory>),
    /// Something Portable relies on didn't work, such as another program.
    #[error("{0}")]
    Failed(String),
    #[error("could not unlock the database: wrong key, or the file is damaged")]
    Locked,
    #[error("this database was created by a newer version of Portable")]
    TooNew,
    #[error("storage error: {0}")]
    Storage(#[from] rusqlite::Error),
}

impl Error {
    fn code(&self) -> &'static str {
        match self {
            Error::Invalid(_) => "invalid",
            Error::NotFound(_) => "not_found",
            Error::Forbidden(_) => "forbidden",
            Error::Conflict(_) => "conflict",
            Error::Failed(_) => "failed",
            Error::Locked | Error::TooNew | Error::Storage(_) => "internal",
        }
    }

    pub fn status(&self) -> StatusCode {
        match self {
            Error::Invalid(_) => StatusCode::BAD_REQUEST,
            Error::NotFound(_) => StatusCode::NOT_FOUND,
            Error::Forbidden(_) => StatusCode::FORBIDDEN,
            Error::Conflict(_) => StatusCode::CONFLICT,
            Error::Failed(_) => StatusCode::BAD_GATEWAY,
            Error::Locked | Error::TooNew | Error::Storage(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    pub fn to_json(&self) -> Value {
        let mut error = json!({ "code": self.code(), "message": self.to_string() });
        if let Error::Conflict(current) = self {
            error["current"] = json!(current);
        }
        json!({ "error": error })
    }
}

impl From<anyhow::Error> for Error {
    fn from(e: anyhow::Error) -> Self {
        e.downcast()
            .unwrap_or_else(|e| Error::Failed(format!("{e:#}")))
    }
}
