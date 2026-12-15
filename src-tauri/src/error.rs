use serde::Serialize;
use std::fmt;

/// Stable error codes the UI matches on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ErrorCode {
    LibraryNotFound,
    LibraryFormatTooNew,
    LibraryInvalid,
    LibraryExists,
    SettingsInvalid,
    LibraryNotOpen,
    DocNotFound,
    DocConflict,
    NameInvalid,
    /// A tree operation that can't be done, such as moving a folder inside itself.
    NotAllowed,
    LinkInvalid,
    /// The chosen backup folder can't be used (inside the library, not writable…).
    BackupLocationInvalid,
    /// A backup or restore couldn't be done.
    BackupFailed,
    /// An encrypted backup needs the recovery key.
    BackupNeedsKey,
    /// The secrets file needs its passphrase first.
    SecretsLocked,
    SecretsUnavailable,
    /// Another running copy of the app has this library open.
    LibraryInUse,
    /// A goal or goal entry with values that can't be used.
    GoalInvalid,
    Io,
    Internal,
}

/// The only error type that crosses the IPC boundary (Phase 0 §3.1).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AppError {
    pub code: ErrorCode,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<serde_json::Value>,
}

impl AppError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            detail: None,
        }
    }

    pub fn with_detail(mut self, detail: serde_json::Value) -> Self {
        self.detail = Some(detail);
        self
    }
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.code, self.message)
    }
}

impl std::error::Error for AppError {}

impl From<std::io::Error> for AppError {
    // The raw OS message goes to the log, never to the UI.
    fn from(err: std::io::Error) -> Self {
        tracing::error!(error = %err, kind = ?err.kind(), "file operation failed");
        Self::new(
            ErrorCode::Io,
            "A file operation failed. See the log for details.",
        )
    }
}

impl From<rusqlite::Error> for AppError {
    fn from(err: rusqlite::Error) -> Self {
        tracing::error!(error = %err, "index operation failed");
        Self::new(
            ErrorCode::Internal,
            "The library index failed. See the log for details.",
        )
    }
}

pub type AppResult<T> = Result<T, AppError>;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn serializes_with_a_kebab_case_code() {
        let err = AppError::new(ErrorCode::LibraryFormatTooNew, "Too new");
        assert_eq!(
            serde_json::to_value(&err).unwrap(),
            json!({ "code": "library-format-too-new", "message": "Too new" })
        );
    }

    #[test]
    fn includes_detail_only_when_set() {
        let err = AppError::new(ErrorCode::SettingsInvalid, "Bad").with_detail(json!({"key": "x"}));
        assert_eq!(
            serde_json::to_value(&err).unwrap()["detail"],
            json!({"key": "x"})
        );
    }

    #[test]
    fn new_codes_are_kebab_case() {
        let v = serde_json::to_value(AppError::new(ErrorCode::NotAllowed, "x")).unwrap();
        assert_eq!(v["code"], "not-allowed");
        let v = serde_json::to_value(AppError::new(ErrorCode::LinkInvalid, "x")).unwrap();
        assert_eq!(v["code"], "link-invalid");
    }

    #[test]
    fn hides_raw_io_messages() {
        let raw = std::io::Error::other("secret path /home/me/private");
        let err = AppError::from(raw);
        assert_eq!(err.code, ErrorCode::Io);
        assert!(!err.message.contains("/home/me"));
    }
}
