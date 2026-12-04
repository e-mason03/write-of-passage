//! `state.json` in the backup location, and the app's own status file
//! (Phase 3 spec §3.2, §3.3, §4).

use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

pub const STATE_FILE: &str = "state.json";
pub const VERSION: u32 = 1;

/// The result of a verification or test restore.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    pub at: String,
    pub snapshot: String,
    pub ok: bool,
    #[serde(default)]
    pub problems: Vec<String>,
}

/// Kept next to the snapshots, so it travels with the backup drive.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LocationState {
    pub version: u32,
    pub last_hourly: Option<String>,
    pub last_daily: Option<String>,
    pub last_success: Option<String>,
    /// Fingerprint of the library at the last snapshot (spec §3.3).
    pub fingerprint: Option<String>,
    pub last_verify: Option<Check>,
    pub last_test_restore: Option<Check>,
    /// When a backup last failed its check twice; the next try waits an hour.
    pub last_failed: Option<String>,
}

/// A problem the UI keeps showing until it's resolved (spec §4: never only a log line).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Problem {
    pub at: String,
    pub message: String,
    #[serde(default)]
    pub details: Vec<String>,
}

/// Kept on this computer: what the status bar needs even when the backup
/// drive is unplugged.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalStatus {
    /// When backups were first attempted; "overdue" counts from here until
    /// the first success.
    pub since: Option<String>,
    pub last_success: Option<String>,
    /// The backup folder that success went to. Only there does a missing
    /// base folder mean the wrong drive rather than a new folder.
    pub success_location: Option<std::path::PathBuf>,
    /// When a run last found the newest snapshot already matching the
    /// library. The overdue badge counts from this too.
    pub current_at: Option<String>,
    pub last_attempt: Option<String>,
    pub last_kind: Option<String>,
    pub unavailable_since: Option<String>,
    pub hardlinks: Option<bool>,
    pub fallback_last: Option<String>,
    pub run_error: Option<Problem>,
    pub verify_error: Option<Problem>,
    pub test_restore_error: Option<Problem>,
    /// Encrypted snapshots checked only against their checksum so far.
    #[serde(default)]
    pub unchecked_encrypted: Vec<String>,
}

fn read_json<T: Default + for<'de> Deserialize<'de>>(path: &Path) -> T {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut b = serde_json::to_vec_pretty(value).expect("state serializes");
    b.push(b'\n');
    crate::storage::safe_write(path, &b)
}

impl LocationState {
    pub fn read(base: &Path) -> Self {
        read_json(&base.join(STATE_FILE))
    }

    pub fn write(&mut self, base: &Path) -> io::Result<()> {
        self.version = VERSION;
        write_json(&base.join(STATE_FILE), self)
    }
}

impl LocalStatus {
    pub fn path(dir: &Path, library_id: &str) -> PathBuf {
        dir.join(format!("backup-status-{library_id}.json"))
    }

    pub fn read(dir: &Path, library_id: &str) -> Self {
        read_json(&Self::path(dir, library_id))
    }

    pub fn write(&self, dir: &Path, library_id: &str) -> io::Result<()> {
        write_json(&Self::path(dir, library_id), self)
    }
}

/// `$XDG_STATE_HOME/write-of-passage/`.
pub fn default_status_dir() -> Option<PathBuf> {
    dirs::state_dir().map(|d| d.join("write-of-passage"))
}

/// `$XDG_DATA_HOME/write-of-passage/fallback-backups/` (spec §3.4).
pub fn default_fallback_dir() -> Option<PathBuf> {
    dirs::data_dir().map(|d| d.join("write-of-passage").join("fallback-backups"))
}
