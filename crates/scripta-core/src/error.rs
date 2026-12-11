use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("io error at {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("parse error: {0}")]
    Parse(String),
    #[error("serialize error: {0}")]
    Serialize(String),
    #[error("invalid name: {0}")]
    InvalidName(String),
    #[error("name conflict: {0}")]
    NameConflict(String),
    #[error("folder not found: {0}")]
    FolderNotFound(u64),
    #[error("snippet not found: {0}")]
    SnippetNotFound(u64),
    #[error("note not found: {0}")]
    NoteNotFound(u64),
    #[error("fragment not found: {0}")]
    FragmentNotFound(u64),
    #[error("tag not found: {0}")]
    TagNotFound(u64),
    #[error("invalid input: {0}")]
    InvalidInput(&'static str),
}

impl CoreError {
    pub(crate) fn io(path: impl AsRef<std::path::Path>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.as_ref().display().to_string(),
            source,
        }
    }
}

pub type Result<T> = std::result::Result<T, CoreError>;
