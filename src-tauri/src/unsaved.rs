//! Copies of editor content that couldn't be saved, so a crash during an
//! outage loses nothing (Phase 2 spec §2.6). Offered for recovery on launch.

use crate::error::{AppError, AppResult, ErrorCode};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// `$XDG_STATE_HOME/write-of-passage/unsaved/`.
pub fn default_dir() -> Option<PathBuf> {
    dirs::state_dir().map(|d| d.join("write-of-passage").join("unsaved"))
}

fn file(dir: &Path, id: &str) -> AppResult<PathBuf> {
    // Only ids name files here, so nothing can point outside the folder.
    if uuid::Uuid::parse_str(id).is_err() {
        return Err(AppError::new(
            ErrorCode::DocNotFound,
            "That isn't a document id.",
        ));
    }
    Ok(dir.join(format!("{id}.json")))
}

pub fn write(dir: &Path, id: &str, content: &Value) -> AppResult<()> {
    let path = file(dir, id)?;
    std::fs::create_dir_all(dir)?;
    let bytes = serde_json::to_vec(content).expect("json always serializes");
    Ok(crate::storage::safe_write(&path, &bytes)?)
}

/// Every mirror that can be read, oldest first by file name.
pub fn list(dir: &Path) -> Vec<Value> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension().is_some_and(|e| e == "json")
                && p.file_stem()
                    .is_some_and(|s| uuid::Uuid::parse_str(&s.to_string_lossy()).is_ok())
        })
        .collect();
    paths.sort();
    paths
        .iter()
        .filter_map(|p| std::fs::read(p).ok())
        .filter_map(|b| serde_json::from_slice(&b).ok())
        .collect()
}

pub fn discard(dir: &Path, id: &str) -> AppResult<()> {
    match std::fs::remove_file(file(dir, id)?) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ID: &str = "7c1e9a52-5a2f-4b8e-9c1d-3f0b2a4e6d81";

    #[test]
    fn writes_lists_and_discards() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path().join("unsaved");
        assert!(list(&d).is_empty());
        write(&d, ID, &json!({ "id": ID, "title": "Draft" })).unwrap();
        write(&d, ID, &json!({ "id": ID, "title": "Draft 2" })).unwrap();
        assert_eq!(list(&d), vec![json!({ "id": ID, "title": "Draft 2" })]);
        discard(&d, ID).unwrap();
        assert!(list(&d).is_empty());
        discard(&d, ID).unwrap();
    }

    #[test]
    fn refuses_ids_that_arent_uuids() {
        let dir = tempfile::tempdir().unwrap();
        for bad in ["../x", "a/b", "", "x"] {
            assert!(write(dir.path(), bad, &json!({})).is_err(), "{bad}");
            assert!(discard(dir.path(), bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn skips_unreadable_and_foreign_files() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(format!("{ID}.json")), "{ nope").unwrap();
        std::fs::write(dir.path().join("notes.json"), "{}").unwrap();
        assert!(list(dir.path()).is_empty());
    }
}
