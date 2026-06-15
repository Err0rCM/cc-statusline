use thiserror::Error;

#[derive(Debug, Error)]
pub enum AppError {
    #[error("missing env var: {0}")]
    MissingEnv(String),

    #[error("http request failed: {0}")]
    Http(String),

    #[error("upstream api error: {0}")]
    Api(String),

    #[error("parse failed: {0}")]
    Parse(String),

    #[error("{0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, AppError>;
