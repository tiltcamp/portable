use crate::Memory;
use serde_json::{Value, json};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Invalid(String),
    #[error("{0} not found")]
    NotFound(String),
    #[error("this client is not allowed to do that (needs {0})")]
    Forbidden(&'static str),
    /// The caller edited an outdated copy. Carries the current one to merge with.
    #[error(
        "the memory changed since you read it; merge with `current` and retry using its revision"
    )]
    Conflict(Box<Memory>),
    #[error("could not unlock the database: wrong key, or the file is damaged")]
    Locked,
    #[error("this database was created by a newer version of Portable")]
    TooNew,
    #[error("storage error: {0}")]
    Storage(#[from] rusqlite::Error),
    #[error("random number generator unavailable")]
    Random,
}

impl Error {
    pub fn code(&self) -> &'static str {
        match self {
            Error::Invalid(_) => "invalid",
            Error::NotFound(_) => "not_found",
            Error::Forbidden(_) => "forbidden",
            Error::Conflict(_) => "conflict",
            Error::Locked | Error::TooNew | Error::Storage(_) | Error::Random => "internal",
        }
    }

    /// The error as every surface reports it.
    pub fn to_json(&self) -> Value {
        let mut error = json!({ "code": self.code(), "message": self.to_string() });
        if let Error::Conflict(current) = self {
            error["current"] = json!(current);
        }
        json!({ "error": error })
    }
}
