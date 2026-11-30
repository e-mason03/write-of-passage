//! Checking snapshots (Phase 3 spec §4).

use super::files;
use super::manifest::{self, INDEX_FILE, Manifest};
use std::path::Path;

/// Problems with a snapshot folder; empty means it's good. Every file in the
/// manifest is re-read and hashed, and the index gets `PRAGMA integrity_check`.
pub fn verify(dir: &Path) -> Vec<String> {
    let m = match Manifest::read(dir) {
        Ok(m) => m,
        Err(e) => return vec![format!("manifest unreadable: {e}")],
    };
    let mut problems = Vec::new();
    for f in &m.files {
        match files::sha256_file(&dir.join(&f.path)) {
            Ok(sha) if sha == f.sha256 => {}
            Ok(_) => problems.push(format!("checksum mismatch: {}", f.path)),
            Err(e) => problems.push(format!("unreadable: {} ({e})", f.path)),
        }
        std::thread::yield_now();
    }
    if m.files.iter().any(|f| f.path == INDEX_FILE) {
        problems.extend(check_index(&dir.join(INDEX_FILE), m.index_documents));
    }
    problems
}

fn check_index(db: &Path, expected_docs: Option<u32>) -> Vec<String> {
    let conn =
        match rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        {
            Ok(c) => c,
            Err(e) => return vec![format!("index unreadable: {e}")],
        };
    let ok: rusqlite::Result<String> = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0));
    if ok.as_deref() != Ok("ok") {
        return vec![format!("index integrity check failed: {ok:?}")];
    }
    drop(conn);
    match (super::snapshot::index_documents(db), expected_docs) {
        (Ok(n), Some(want)) if n != want => {
            vec![format!("index has {n} documents, manifest says {want}")]
        }
        (Err(e), _) => vec![format!("index unreadable: {e}")],
        _ => Vec::new(),
    }
}

/// The weekly test restore: copy the snapshot to a scratch folder, verify it,
/// parse every document, and check the index's document count (spec §4).
pub fn test_restore(dir: &Path, scratch_parent: &Path) -> Vec<String> {
    let scratch = match tempfile::Builder::new()
        .prefix(".wop-test-restore-")
        .tempdir_in(scratch_parent)
    {
        Ok(t) => t,
        Err(e) => return vec![format!("no scratch folder: {e}")],
    };
    let copy = scratch.path().join("snapshot");
    if let Err(e) = files::copy_tree(dir, &copy) {
        return vec![format!("copy failed: {e}")];
    }
    let mut problems = verify(&copy);
    let m = match Manifest::read(&copy) {
        Ok(m) => m,
        Err(_) => return problems,
    };
    for f in &m.files {
        let Some(rel) = Manifest::library_rel(&f.path) else {
            continue;
        };
        if !rel.ends_with(".md") {
            continue;
        }
        match std::fs::read_to_string(copy.join(&f.path)) {
            Ok(text) => {
                if std::panic::catch_unwind(|| crate::storage::parse::parse(&text)).is_err() {
                    problems.push(format!("document doesn't parse: {rel}"));
                }
            }
            Err(e) => problems.push(format!("document unreadable: {rel} ({e})")),
        }
    }
    let docs = m
        .files
        .iter()
        .filter(|f| Manifest::library_rel(&f.path).is_some_and(manifest::is_document))
        .count() as u32;
    if docs != m.documents {
        problems.push(format!(
            "{docs} documents in the files, manifest says {}",
            m.documents
        ));
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::super::manifest::Kind;
    use super::super::snapshot::{self, Plan};
    use super::*;
    use std::fs;

    fn snap() -> (tempfile::TempDir, tempfile::TempDir, std::path::PathBuf) {
        let lib = snapshot::tests::library();
        let dest = tempfile::tempdir().unwrap();
        let plan = Plan {
            root: lib.path(),
            library_id: "L",
            kind: Kind::Daily,
            now: chrono::Utc::now(),
            link_from: None,
        };
        let (dir, _) = snapshot::write(&plan, dest.path()).unwrap();
        (lib, dest, dir)
    }

    fn flip_byte(path: &Path) {
        let mut b = fs::read(path).unwrap();
        b[0] ^= 0x01;
        fs::write(path, b).unwrap();
    }

    #[test]
    fn a_good_snapshot_verifies_and_test_restores() {
        let (_lib, dest, dir) = snap();
        assert!(verify(&dir).is_empty());
        assert!(test_restore(&dir, dest.path()).is_empty());
        let left: Vec<_> = fs::read_dir(dest.path())
            .unwrap()
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with(".wop-test-restore-")
            })
            .collect();
        assert!(left.is_empty(), "the scratch copy is deleted");
    }

    #[test]
    fn a_flipped_byte_is_caught_by_verify_and_the_test_restore() {
        let (_lib, dest, dir) = snap();
        flip_byte(&dir.join("library/Essays/On Walking.md"));
        let problems = verify(&dir);
        assert_eq!(
            problems,
            vec!["checksum mismatch: library/Essays/On Walking.md"]
        );
        assert!(!test_restore(&dir, dest.path()).is_empty());
    }

    #[test]
    fn a_damaged_index_is_caught() {
        let (_lib, _dest, dir) = snap();
        let db = dir.join(INDEX_FILE);
        let mut b = fs::read(&db).unwrap();
        let mid = b.len() / 2;
        b[mid..mid + 64].fill(0xAB);
        fs::write(&db, b).unwrap();
        let problems = verify(&dir);
        assert!(
            problems.iter().any(|p| p.contains("index.sqlite")),
            "{problems:?}"
        );
    }

    #[test]
    fn a_missing_file_is_caught() {
        let (_lib, _dest, dir) = snap();
        fs::remove_file(dir.join("library/loose.md")).unwrap();
        assert!(verify(&dir)[0].starts_with("unreadable: library/loose.md"));
    }
}
