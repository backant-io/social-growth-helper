use serde::{Serialize, Serializer};

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("storage error: {0}")]
    Storage(#[from] rusqlite::Error),
    #[error("{0}")]
    Migration(String),
    #[error("{0}")]
    Validation(String),
    #[error("[ask:repeat] {0}")]
    AskBeforeRepeat(String),
    #[error("Finish the setup first. The app reads and posts on X only after you confirm the rules.")]
    RulesNotAcknowledged,
    #[error(transparent)]
    Secret(#[from] crate::secrets::SecretError),
    #[error(transparent)]
    Browser(#[from] crate::browser::BrowserError),
    #[error("[llm:{code}] {msg}", code = .0.error_code(), msg = .0)]
    Llm(#[from] crate::llm::LlmError),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Other(String),
}

impl Serialize for AppError {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

pub type AppResult<T> = Result<T, AppError>;
