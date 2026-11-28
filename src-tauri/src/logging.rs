use std::fmt;
use std::path::{Path, PathBuf};
use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{Builder, Rotation};
use tracing_subscriber::EnvFilter;

const KEEP_DAYS: usize = 14;
const MAX_FRONTEND_MESSAGE: usize = 2000;

/// Wraps a value that must never reach a log line (document text, secrets, tokens).
#[derive(Clone, PartialEq, Eq)]
pub struct Redacted<T>(pub T);

impl<T> Redacted<T> {
    pub fn expose(&self) -> &T {
        &self.0
    }
}

impl<T> fmt::Debug for Redacted<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}

impl<T> fmt::Display for Redacted<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}

/// `$XDG_STATE_HOME/write-of-passage/logs`.
pub fn default_dir() -> Option<PathBuf> {
    dirs::state_dir().map(|d| d.join("write-of-passage").join("logs"))
}

/// Starts daily-rotated file logging. Keep the guard alive until exit.
pub fn init(dir: &Path) -> Result<WorkerGuard, Box<dyn std::error::Error + Send + Sync>> {
    std::fs::create_dir_all(dir)?;
    let appender = Builder::new()
        .rotation(Rotation::DAILY)
        .filename_prefix("write-of-passage")
        .filename_suffix("log")
        .max_log_files(KEEP_DAYS)
        .build(dir)?;
    let (writer, guard) = tracing_appender::non_blocking(appender);
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .with_writer(writer)
        .with_ansi(false)
        .try_init()?;
    Ok(guard)
}

/// Cuts a frontend message to a bounded length on a character boundary.
pub fn clip(message: &str) -> &str {
    match message.char_indices().nth(MAX_FRONTEND_MESSAGE) {
        Some((i, _)) => &message[..i],
        None => message,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacted_values_never_print() {
        let secret = Redacted("hunter2".to_string());
        assert_eq!(format!("{secret}"), "[redacted]");
        assert_eq!(format!("{secret:?}"), "[redacted]");
        assert_eq!(format!("{:?}", Some(&secret)), "Some([redacted])");
        assert_eq!(secret.expose(), "hunter2");
    }

    #[test]
    fn clip_bounds_long_messages_on_a_char_boundary() {
        assert_eq!(clip("short"), "short");
        let long = "é".repeat(MAX_FRONTEND_MESSAGE + 10);
        assert_eq!(clip(&long).chars().count(), MAX_FRONTEND_MESSAGE);
    }

    #[test]
    fn init_creates_the_log_folder() {
        let dir = tempfile::tempdir().unwrap();
        let logs = dir.path().join("state").join("logs");
        // A global subscriber may already be set by another test; the folder still appears.
        let _ = init(&logs);
        assert!(logs.is_dir());
    }
}
