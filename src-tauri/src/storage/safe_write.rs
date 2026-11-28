use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Marker in temporary file names; the scanner and cleanup look for it.
pub const TEMP_MARKER: &str = ".wop-tmp-";

/// Writes `bytes` to `path` so a crash leaves either the old or the new content
/// (Phase 1 spec §6).
pub fn safe_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no parent"))?;
    let tmp = temp_path(path)?;

    let result = write_temp(&tmp, path, bytes).and_then(|()| {
        fail::fail_point!("safe_write::before-rename");
        fs::rename(&tmp, path)
    });
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
        return result;
    }
    fail::fail_point!("safe_write::before-dir-sync");
    File::open(dir)?.sync_all()
}

/// Deletes temporary files left by a crash, if they're older than `min_age` (spec §6).
pub fn remove_stale_temp_files(root: &Path, min_age: std::time::Duration) -> io::Result<usize> {
    let mut removed = 0;
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                dirs.push(entry.path());
            } else if kind.is_file() && is_temp_name(&entry.file_name().to_string_lossy()) {
                let old = entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.elapsed().ok())
                    .is_some_and(|age| age >= min_age);
                if old && fs::remove_file(entry.path()).is_ok() {
                    removed += 1;
                }
            }
        }
    }
    Ok(removed)
}

pub fn is_temp_name(name: &str) -> bool {
    name.starts_with('.') && name.contains(TEMP_MARKER)
}

fn temp_path(path: &Path) -> io::Result<PathBuf> {
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no file name"))?;
    let tmp = format!(
        ".{}{}{}",
        name.to_string_lossy(),
        TEMP_MARKER,
        uuid::Uuid::new_v4().simple()
    );
    Ok(path.with_file_name(tmp))
}

fn write_temp(tmp: &Path, target: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(tmp)?;
    fail::fail_point!("safe_write::created");
    let (first, second) = bytes.split_at(bytes.len() / 2);
    file.write_all(first)?;
    fail::fail_point!("safe_write::half-written");
    file.write_all(second)?;
    if let Ok(meta) = fs::metadata(target) {
        file.set_permissions(meta.permissions())?;
    }
    fail::fail_point!("safe_write::before-sync");
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    fn entries(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn creates_a_new_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.json");
        safe_write(&path, b"hello").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"hello");
    }

    #[test]
    fn replaces_an_existing_file_and_leaves_no_temp_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.json");
        fs::write(&path, b"old").unwrap();
        safe_write(&path, b"new").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new");
        assert_eq!(entries(dir.path()), vec!["a.json"]);
    }

    #[test]
    fn keeps_the_original_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.json");
        fs::write(&path, b"old").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        safe_write(&path, b"new").unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[test]
    fn removes_only_stale_temp_files() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("Project");
        fs::create_dir(&nested).unwrap();
        let stale = nested.join(".a.md.wop-tmp-1");
        fs::write(&stale, b"x").unwrap();
        fs::write(nested.join("a.md"), b"keep").unwrap();
        fs::write(nested.join(".hidden"), b"keep").unwrap();
        assert_eq!(
            remove_stale_temp_files(dir.path(), std::time::Duration::from_secs(60)).unwrap(),
            0
        );
        assert_eq!(
            remove_stale_temp_files(dir.path(), std::time::Duration::ZERO).unwrap(),
            1
        );
        assert!(!stale.exists());
        assert_eq!(entries(&nested), vec![".hidden", "a.md"]);
    }

    /// Kills a child process at each step of `safe_write` (spec §10). After any kill,
    /// the target holds the complete old or the complete new content.
    #[cfg(feature = "failpoints")]
    #[test]
    fn a_crash_at_any_step_leaves_old_or_new_content() {
        const POINTS: [&str; 6] = [
            "safe_write::created",
            "safe_write::half-written",
            "safe_write::before-sync",
            "safe_write::before-rename",
            "safe_write::before-dir-sync",
            "none",
        ];
        let old = b"old content ".repeat(1000);
        let new = b"NEW CONTENT ".repeat(1500);
        for point in POINTS {
            let dir = tempfile::tempdir().unwrap();
            let target = dir.path().join("doc.md");
            fs::write(&target, &old).unwrap();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "storage::safe_write::tests::crash_child",
                    "--ignored",
                    "--nocapture",
                ])
                .env("WOP_FAULT_POINT", point)
                .env("WOP_FAULT_TARGET", &target)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .unwrap();
            assert_eq!(status.success(), point == "none", "{point}");
            let got = fs::read(&target).unwrap();
            assert!(
                got == old || got == new,
                "{point}: torn file ({} bytes)",
                got.len()
            );
            let after_rename = matches!(point, "safe_write::before-dir-sync" | "none");
            assert_eq!(got == new, after_rename, "{point}");
        }
    }

    /// Runs in a child process for the test above.
    #[cfg(feature = "failpoints")]
    #[test]
    #[ignore]
    fn crash_child() {
        let Ok(point) = std::env::var("WOP_FAULT_POINT") else {
            return;
        };
        let target = std::env::var("WOP_FAULT_TARGET").unwrap();
        let scenario = fail::FailScenario::setup();
        if point != "none" {
            fail::cfg_callback(point, || std::process::abort()).unwrap();
        }
        safe_write(Path::new(&target), &b"NEW CONTENT ".repeat(1500)).unwrap();
        scenario.teardown();
    }

    #[test]
    fn fails_without_touching_anything_when_the_folder_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("missing").join("a.json");
        assert!(safe_write(&path, b"x").is_err());
        assert_eq!(entries(dir.path()), Vec::<String>::new());
    }
}
