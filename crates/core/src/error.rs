use serde::{Deserialize, Serialize};

pub type Result<T> = std::result::Result<T, Error>;

/// What went wrong, in words for the user, plus technical details for a bug report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Error {
    pub message: String,
    pub detail: String,
}

impl Error {
    pub fn new(message: impl Into<String>) -> Self {
        Self { message: message.into(), detail: String::new() }
    }

    pub fn detail(mut self, detail: impl ToString) -> Self {
        self.detail = detail.to_string();
        self
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        let message = match e.kind() {
            std::io::ErrorKind::NotFound => "The file could not be found. It may have been moved or deleted.",
            std::io::ErrorKind::PermissionDenied => {
                "Windows denied access to the file. It may be open in another app, or the folder may be protected."
            }
            std::io::ErrorKind::StorageFull => "The disk is full. Free up some space and try again.",
            _ => "Windows could not read or write a file.",
        };
        Self::new(message).detail(e)
    }
}

/// Shorthand to turn any library error into a message for the user.
pub trait OrFail<T> {
    fn or_fail(self, message: &str) -> Result<T>;
}

impl<T, E: std::fmt::Display> OrFail<T> for std::result::Result<T, E> {
    fn or_fail(self, message: &str) -> Result<T> {
        self.map_err(|e| Error::new(message).detail(e))
    }
}

impl<T> OrFail<T> for Option<T> {
    fn or_fail(self, message: &str) -> Result<T> {
        self.ok_or_else(|| Error::new(message))
    }
}
