use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),

    #[error("serialization error: {0}")]
    Serde(#[from] serde_json::Error),

    #[error("ssh error: {0}")]
    Ssh(String),

    #[error("remote command failed (exit {exit_code}): {stderr}")]
    Command { exit_code: u32, stderr: String },

    #[error("authentication failed for {0}@{1}")]
    Auth(String, String),

    #[error("http error: {0}")]
    Http(String),

    #[error("not found: {0}")]
    NotFound(String),

    #[error("invalid input: {0}")]
    Invalid(String),

    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, Error>;
