use crate::error::{AppError, AppResult, ErrorCode};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub const FORMAT_VERSION: u32 = 1;
pub const MARKER_DIR: &str = ".wop";
pub const MARKER_FILE: &str = "library.json";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Marker {
    pub library_id: Uuid,
    pub format_version: u32,
    pub created: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LibraryInfo {
    pub library_id: Uuid,
    pub path: PathBuf,
    pub name: String,
}

/// What the picker should offer for a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum FolderState {
    Missing,
    Empty,
    HasFiles,
    Library,
}

pub const APP_LOCK: &str = "app.lock";

/// Held while the app has the library open, so a second running copy can't
/// open it too (Phase 4 spec §7). Waits `wait` for a copy that's closing.
pub fn lock(root: &Path, wait: std::time::Duration) -> AppResult<std::fs::File> {
    std::fs::create_dir_all(root.join(MARKER_DIR))?;
    crate::backup::run::lock_file(&root.join(MARKER_DIR).join(APP_LOCK), wait)?.ok_or_else(|| {
        AppError::new(
            ErrorCode::LibraryInUse,
            "This library is already open in another Write of Passage window.",
        )
    })
}

pub fn marker_path(root: &Path) -> PathBuf {
    root.join(MARKER_DIR).join(MARKER_FILE)
}

/// `~/WriteOfPassage`.
pub fn default_path() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join("WriteOfPassage"))
}

pub fn open(root: &Path) -> AppResult<LibraryInfo> {
    let bytes = match std::fs::read(marker_path(root)) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(AppError::new(
                ErrorCode::LibraryNotFound,
                "This folder isn't a Write of Passage library.",
            ));
        }
        Err(e) => return Err(e.into()),
    };
    let marker: Marker = serde_json::from_slice(&bytes).map_err(|e| {
        tracing::warn!(error = %e, "library marker couldn't be parsed");
        AppError::new(
            ErrorCode::LibraryInvalid,
            "This library's marker file is damaged.",
        )
    })?;
    if marker.format_version > FORMAT_VERSION {
        return Err(AppError::new(
            ErrorCode::LibraryFormatTooNew,
            "This library was made by a newer version of Write of Passage. Update the app to open it.",
        )
        .with_detail(serde_json::json!({ "format_version": marker.format_version })));
    }
    Ok(info(root, marker.library_id))
}

pub fn create(root: &Path) -> AppResult<LibraryInfo> {
    if marker_path(root).exists() {
        return Err(AppError::new(
            ErrorCode::LibraryExists,
            "This folder is already a library.",
        ));
    }
    std::fs::create_dir_all(root.join(MARKER_DIR))?;
    let marker = Marker {
        library_id: Uuid::new_v4(),
        format_version: FORMAT_VERSION,
        created: chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false),
    };
    let mut bytes = serde_json::to_vec_pretty(&marker).expect("marker always serializes");
    bytes.push(b'\n');
    crate::storage::safe_write(&marker_path(root), &bytes)?;
    Ok(info(root, marker.library_id))
}

pub fn inspect(path: &Path) -> AppResult<FolderState> {
    if marker_path(path).is_file() {
        return Ok(FolderState::Library);
    }
    match std::fs::read_dir(path) {
        Ok(mut entries) => Ok(if entries.next().is_some() {
            FolderState::HasFiles
        } else {
            FolderState::Empty
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(FolderState::Missing),
        Err(e) => Err(e.into()),
    }
}

fn info(root: &Path, library_id: Uuid) -> LibraryInfo {
    let name = root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| root.display().to_string());
    LibraryInfo {
        library_id,
        path: root.to_path_buf(),
        name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    fn write_marker(root: &Path, value: serde_json::Value) {
        fs::create_dir_all(root.join(MARKER_DIR)).unwrap();
        fs::write(marker_path(root), value.to_string()).unwrap();
    }

    #[test]
    fn a_second_lock_on_an_open_library_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let wait = std::time::Duration::from_millis(50);
        let first = lock(dir.path(), wait).unwrap();
        assert_eq!(
            lock(dir.path(), wait).unwrap_err().code,
            ErrorCode::LibraryInUse
        );
        drop(first);
        assert!(lock(dir.path(), wait).is_ok());
    }

    #[test]
    fn create_writes_a_marker_that_open_reads_back() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("WriteOfPassage");
        let created = create(&root).unwrap();
        let marker: Marker =
            serde_json::from_slice(&fs::read(marker_path(&root)).unwrap()).unwrap();
        assert_eq!(marker.library_id, created.library_id);
        assert_eq!(marker.format_version, FORMAT_VERSION);
        assert!(chrono::DateTime::parse_from_rfc3339(&marker.created).is_ok());
        assert_eq!(open(&root).unwrap(), created);
        assert_eq!(created.name, "WriteOfPassage");
    }

    #[test]
    fn create_refuses_an_existing_library() {
        let dir = tempfile::tempdir().unwrap();
        create(dir.path()).unwrap();
        assert_eq!(
            create(dir.path()).unwrap_err().code,
            ErrorCode::LibraryExists
        );
    }

    #[test]
    fn create_keeps_files_already_in_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("notes.md"), "hi").unwrap();
        create(dir.path()).unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join("notes.md")).unwrap(),
            "hi"
        );
    }

    #[test]
    fn open_reports_a_folder_without_a_marker() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            open(dir.path()).unwrap_err().code,
            ErrorCode::LibraryNotFound
        );
        let missing = dir.path().join("nope");
        assert_eq!(open(&missing).unwrap_err().code, ErrorCode::LibraryNotFound);
    }

    #[test]
    fn open_refuses_a_newer_format() {
        let dir = tempfile::tempdir().unwrap();
        write_marker(
            dir.path(),
            json!({ "library_id": Uuid::new_v4(), "format_version": 2, "created": "2026-11-27T16:40:00-06:00" }),
        );
        assert_eq!(
            open(dir.path()).unwrap_err().code,
            ErrorCode::LibraryFormatTooNew
        );
    }

    #[test]
    fn open_reports_a_damaged_marker() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join(MARKER_DIR)).unwrap();
        fs::write(marker_path(dir.path()), "{ nope").unwrap();
        assert_eq!(
            open(dir.path()).unwrap_err().code,
            ErrorCode::LibraryInvalid
        );
    }

    #[test]
    fn inspect_tells_the_picker_what_a_folder_holds() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert_eq!(inspect(&root.join("nope")).unwrap(), FolderState::Missing);
        let empty = root.join("empty");
        fs::create_dir(&empty).unwrap();
        assert_eq!(inspect(&empty).unwrap(), FolderState::Empty);
        let full = root.join("full");
        fs::create_dir(&full).unwrap();
        fs::write(full.join("a.txt"), "x").unwrap();
        assert_eq!(inspect(&full).unwrap(), FolderState::HasFiles);
        let lib = root.join("lib");
        create(&lib).unwrap();
        assert_eq!(inspect(&lib).unwrap(), FolderState::Library);
    }
}
