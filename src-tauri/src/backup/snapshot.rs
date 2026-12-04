//! Writing and listing library snapshots (Phase 3 spec §3.2).

use super::files::{self, LibFile};
use super::manifest::{self, FileEntry, INDEX_FILE, Kind, LIBRARY_DIR, Manifest};
use crate::storage::{parse, wordcount};
use chrono::{DateTime, NaiveDateTime, Utc};
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const BASE_PREFIX: &str = "wop-backup-";
pub const PARTIAL: &str = ".partial";
pub const FAILED: &str = "_FAILED";
pub const ENCRYPTED_EXT: &str = ".tar.zst.age";
const NAME_TIME: &str = "%Y-%m-%dT%H-%M-%SZ";

/// `<location>/wop-backup-<library_id>/`.
pub fn base_dir(location: &Path, library_id: &str) -> PathBuf {
    location.join(format!("{BASE_PREFIX}{library_id}"))
}

/// Every library's base folder in `location`, for when no library is open.
pub fn bases(location: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(location) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = entries
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(BASE_PREFIX))
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    out.sort();
    out
}

/// A snapshot's folder (or archive) name, parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Name {
    pub at: DateTime<Utc>,
    pub kind: Kind,
    pub failed: bool,
    pub encrypted: bool,
}

pub fn name(at: DateTime<Utc>, kind: Kind) -> String {
    format!("{}_{}", at.format(NAME_TIME), kind.as_str())
}

pub fn parse_name(s: &str) -> Option<Name> {
    let (s, encrypted) = match s.strip_suffix(ENCRYPTED_EXT) {
        Some(rest) => (rest, true),
        None => (s, false),
    };
    let (s, failed) = match s.strip_suffix(FAILED) {
        Some(rest) => (rest, true),
        None => (s, false),
    };
    let (time, kind) = s.split_once('_')?;
    let at = NaiveDateTime::parse_from_str(time, NAME_TIME)
        .ok()?
        .and_utc();
    Some(Name {
        at,
        kind: Kind::parse(kind)?,
        failed,
        encrypted,
    })
}

/// Every complete snapshot in `base`, oldest first. `.partial` folders and
/// stray files aren't listed.
pub fn list(base: &Path) -> Vec<(PathBuf, Name)> {
    let Ok(entries) = fs::read_dir(base) else {
        return Vec::new();
    };
    let mut out: Vec<(PathBuf, Name)> = entries
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            let parsed = parse_name(&n)?;
            let ok = if parsed.encrypted {
                e.path().is_file()
            } else {
                e.path().is_dir()
            };
            ok.then(|| (e.path(), parsed))
        })
        .collect();
    out.sort_by(|a, b| a.1.at.cmp(&b.1.at).then(a.0.cmp(&b.0)));
    out
}

/// The first second from `at` with no snapshot of this kind in `base` (a
/// failed one included), so two runs in one second don't collide.
pub fn free_time(base: &Path, at: DateTime<Utc>, kind: Kind, ext: &str) -> DateTime<Utc> {
    let mut t = at;
    while [String::new(), FAILED.to_string()]
        .iter()
        .any(|f| base.join(format!("{}{f}{ext}", name(t, kind))).exists())
    {
        t += chrono::Duration::seconds(1);
    }
    t
}

/// Deletes `.partial` snapshots a crash left behind. Returns how many.
pub fn clean_partials(base: &Path) -> usize {
    let Ok(entries) = fs::read_dir(base) else {
        return 0;
    };
    let mut n = 0;
    for e in entries.flatten() {
        if e.file_name().to_string_lossy().ends_with(PARTIAL) {
            let p = e.path();
            let gone = if p.is_dir() {
                fs::remove_dir_all(&p)
            } else {
                fs::remove_file(&p)
            };
            if gone.is_ok() {
                n += 1;
            }
        }
    }
    n
}

/// Deletes a snapshot (folder or archive and its checksum file).
pub fn remove(path: &Path) -> io::Result<()> {
    if path.is_dir() {
        fs::remove_dir_all(path)
    } else {
        let mut sum = path.as_os_str().to_owned();
        sum.push(".sha256");
        let _ = fs::remove_file(PathBuf::from(sum));
        fs::remove_file(path)
    }
}

/// Can `base` hold hard links? exFAT, FAT32 and some network or FUSE mounts can't.
pub fn hardlinks_supported(base: &Path) -> bool {
    let id = uuid::Uuid::new_v4().simple().to_string();
    let a = base.join(format!(".link-probe-{id}"));
    let b = base.join(format!(".link-probe-{id}-2"));
    let ok = fs::write(&a, b"probe").is_ok() && fs::hard_link(&a, &b).is_ok();
    let _ = fs::remove_file(&b);
    let _ = fs::remove_file(&a);
    ok
}

/// What `write` needs to know.
pub struct Plan<'a> {
    pub root: &'a Path,
    pub library_id: &'a str,
    pub kind: Kind,
    pub now: DateTime<Utc>,
    /// For an incremental snapshot: the previous one, whose unchanged files are
    /// hard-linked instead of copied.
    pub link_from: Option<(&'a Path, &'a Manifest)>,
}

/// Copies the index with `VACUUM INTO`, never the live file. Returns the
/// number of documents in it, or `None` if the library has no index.
pub fn snapshot_index(root: &Path, dest: &Path) -> io::Result<Option<u32>> {
    let db = crate::storage::index::path(root);
    if !db.exists() {
        return Ok(None);
    }
    let conn = rusqlite::Connection::open_with_flags(
        &db,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(io::Error::other)?;
    conn.busy_timeout(std::time::Duration::from_secs(10))
        .map_err(io::Error::other)?;
    let tmp = dest.with_extension("tmp");
    let _ = fs::remove_file(&tmp);
    conn.execute("VACUUM INTO ?1", [tmp.to_string_lossy()])
        .map_err(io::Error::other)?;
    drop(conn);
    let docs = index_documents(&tmp)?;
    fs::rename(&tmp, dest)?;
    Ok(Some(docs))
}

/// Live documents in an index file.
pub fn index_documents(db: &Path) -> io::Result<u32> {
    let conn =
        rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(io::Error::other)?;
    conn.query_row(
        "SELECT count(*) FROM nodes WHERE kind = 'document' AND trashed_at IS NULL",
        [],
        |r| r.get(0),
    )
    .map_err(io::Error::other)
}

fn count_words(path: &Path) -> u32 {
    fs::read_to_string(path)
        .map(|s| wordcount::count_document(&parse::parse(&s)).words)
        .unwrap_or(0)
}

/// Writes one snapshot folder (spec §3.2): into `<name>.partial/`, manifest
/// last, synced, then renamed. On an error the `.partial` folder stays for
/// the next run to delete, as it would after a crash.
pub fn write(plan: &Plan, base: &Path) -> io::Result<(PathBuf, Manifest)> {
    let library = files::walk(plan.root)?;
    write_files(plan, base, &library)
}

fn write_files(plan: &Plan, base: &Path, library: &[LibFile]) -> io::Result<(PathBuf, Manifest)> {
    fs::create_dir_all(base)?;
    let now = free_time(base, plan.now, plan.kind, "");
    let final_name = name(now, plan.kind);
    let final_dir = base.join(&final_name);
    let partial = base.join(format!("{final_name}{PARTIAL}"));
    if partial.exists() {
        fs::remove_dir_all(&partial)?;
    }
    let lib_dir = partial.join(LIBRARY_DIR);
    fs::create_dir_all(&lib_dir)?;

    let previous: HashMap<&str, &FileEntry> = plan
        .link_from
        .map(|(_, m)| m.files.iter().map(|f| (f.path.as_str(), f)).collect())
        .unwrap_or_default();
    let mut entries = Vec::with_capacity(library.len() + 1);
    let (mut documents, mut words) = (0u32, 0u64);
    for f in library {
        fail::fail_point!("backup::copy-file", |_| Err(io::Error::other("failpoint")));
        let path = format!("{LIBRARY_DIR}/{}", f.rel);
        let dst = partial.join(&path);
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        let prev = previous
            .get(path.as_str())
            .filter(|p| p.size == f.size && p.mtime_ns == f.mtime_ns);
        let (sha, linked) = match (prev, plan.link_from) {
            (Some(p), Some((dir, _))) => {
                let sha = files::sha256_file(&f.abs)?;
                if sha == p.sha256 && fs::hard_link(dir.join(&path), &dst).is_ok() {
                    (sha, Some(*p))
                } else {
                    (files::copy_hashing(&f.abs, &dst)?, None)
                }
            }
            _ => (files::copy_hashing(&f.abs, &dst)?, None),
        };
        let is_doc = manifest::is_document(&f.rel);
        let doc_words = is_doc.then(|| {
            linked
                .and_then(|p| p.words)
                .unwrap_or_else(|| count_words(&dst))
        });
        if let Some(w) = doc_words {
            documents += 1;
            words += u64::from(w);
        }
        entries.push(FileEntry {
            path,
            size: f.size,
            sha256: sha,
            mtime_ns: f.mtime_ns,
            words: doc_words,
        });
        // Low priority: let the writer's threads in between files.
        std::thread::yield_now();
    }

    let index_documents = snapshot_index(plan.root, &partial.join(INDEX_FILE))?;
    if index_documents.is_some() {
        let p = partial.join(INDEX_FILE);
        entries.push(FileEntry {
            path: INDEX_FILE.into(),
            size: fs::metadata(&p)?.len(),
            sha256: files::sha256_file(&p)?,
            mtime_ns: 0,
            words: None,
        });
        fs::File::open(&p)?.sync_all()?;
    }

    let manifest = Manifest {
        format: manifest::FORMAT,
        app_version: env!("CARGO_PKG_VERSION").into(),
        library_id: plan.library_id.into(),
        kind: plan.kind,
        created: now.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        schema_version: crate::storage::index::SCHEMA_VERSION,
        files: entries,
        documents,
        words,
        index_documents,
        fingerprint: Some(files::fingerprint(library)),
    };
    fail::fail_point!("backup::before-manifest", |_| Err(io::Error::other(
        "failpoint"
    )));
    let mpath = partial.join(manifest::FILE_NAME);
    fs::write(&mpath, manifest.to_bytes())?;
    fs::File::open(&mpath)?.sync_all()?;
    sync_tree(&partial)?;
    fail::fail_point!("backup::before-rename", |_| Err(io::Error::other(
        "failpoint"
    )));
    fs::rename(&partial, &final_dir)?;
    files::sync_dir(base)?;
    Ok((final_dir, manifest))
}

/// Syncs every directory under `dir`, so new entries survive a power cut.
fn sync_tree(dir: &Path) -> io::Result<()> {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d)?.flatten() {
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                stack.push(e.path());
            }
        }
        files::sync_dir(&d)?;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;

    #[test]
    fn bases_lists_each_librarys_folder() {
        let loc = tempfile::tempdir().unwrap();
        fs::create_dir_all(base_dir(loc.path(), "A")).unwrap();
        fs::create_dir_all(base_dir(loc.path(), "B")).unwrap();
        fs::create_dir_all(loc.path().join("Photos")).unwrap();
        fs::write(loc.path().join("wop-backup-file"), "").unwrap();
        assert_eq!(
            bases(loc.path()),
            vec![base_dir(loc.path(), "A"), base_dir(loc.path(), "B")]
        );
    }

    pub fn library() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let r = dir.path();
        crate::library::create(r).unwrap();
        fs::create_dir_all(r.join("Essays")).unwrap();
        fs::write(
            r.join("Essays/On Walking.md"),
            "---\nid: 7c1e9a52-5a2f-4b8e-9c1d-3f0b2a4e6d81\n---\n\nOne two three\n",
        )
        .unwrap();
        fs::write(r.join("loose.md"), "Four five\n").unwrap();
        let lib =
            crate::storage::service::Library::open(r, "dev", std::sync::Arc::new(|_| {})).unwrap();
        lib.refresh().unwrap();
        dir
    }

    fn t(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    #[test]
    fn names_round_trip() {
        let at = t("2026-11-27T22:00:00Z");
        let n = name(at, Kind::Hourly);
        assert_eq!(n, "2026-11-27T22-00-00Z_hourly");
        assert_eq!(parse_name(&n).unwrap().kind, Kind::Hourly);
        let f = parse_name("2026-11-27T22-00-00Z_daily_FAILED").unwrap();
        assert!(f.failed && f.kind == Kind::Daily);
        let e = parse_name("2026-11-27T22-00-00Z_pre-restore.tar.zst.age").unwrap();
        assert!(e.encrypted && e.kind == Kind::PreRestore);
        assert!(parse_name("2026-11-27T22-00-00Z_hourly.partial").is_none());
        assert!(parse_name("state.json").is_none());
    }

    #[test]
    fn a_snapshot_holds_the_library_the_index_and_a_manifest() {
        let lib = library();
        let dest = tempfile::tempdir().unwrap();
        let base = base_dir(dest.path(), "L");
        let plan = Plan {
            root: lib.path(),
            library_id: "L",
            kind: Kind::Daily,
            now: t("2026-11-28T09:00:00Z"),
            link_from: None,
        };
        let (dir, m) = write(&plan, &base).unwrap();
        assert!(dir.ends_with("2026-11-28T09-00-00Z_daily"));
        assert_eq!(Manifest::read(&dir).unwrap(), m);
        assert_eq!(m.documents, 2);
        assert_eq!(m.words, 5);
        assert_eq!(m.index_documents, Some(2));
        assert!(dir.join("library/Essays/On Walking.md").is_file());
        assert!(dir.join("library/.wop/library.json").is_file());
        assert!(!dir.join("library/.wop/index.sqlite").exists());
        assert!(dir.join("index.sqlite").is_file());
        assert!(m.files.iter().any(|f| f.path == "index.sqlite"));
        assert_eq!(list(&base).len(), 1);
    }

    #[test]
    fn hourly_snapshots_hard_link_unchanged_files() {
        let lib = library();
        let dest = tempfile::tempdir().unwrap();
        let base = base_dir(dest.path(), "L");
        assert!(hardlinks_supported(dest.path()));
        let first = Plan {
            root: lib.path(),
            library_id: "L",
            kind: Kind::Hourly,
            now: t("2026-11-28T09:00:00Z"),
            link_from: None,
        };
        let (d1, m1) = write(&first, &base).unwrap();
        fs::write(lib.path().join("loose.md"), "Four five six\n").unwrap();
        let second = Plan {
            now: t("2026-11-28T10:00:00Z"),
            link_from: Some((&d1, &m1)),
            ..first
        };
        let (d2, m2) = write(&second, &base).unwrap();
        let ino = |d: &Path, p: &str| fs::metadata(d.join(p)).unwrap().ino();
        let essay = "library/Essays/On Walking.md";
        assert_eq!(ino(&d1, essay), ino(&d2, essay));
        assert_ne!(ino(&d1, "library/loose.md"), ino(&d2, "library/loose.md"));
        assert_eq!(m2.words, 6);
    }

    /// Kills a child process during a snapshot (spec §10): at each step, and
    /// after a varying number of copied files. Afterwards there are only
    /// complete snapshots or `.partial` folders, and the next run recovers.
    #[cfg(feature = "failpoints")]
    #[test]
    fn a_crash_leaves_complete_snapshots_or_partial_folders() {
        let lib = library();
        let cases = [
            ("backup::copy-file", 0),
            ("backup::copy-file", 1),
            ("backup::copy-file", 2),
            ("backup::before-manifest", 0),
            ("backup::before-rename", 0),
            ("none", 0),
        ];
        for (point, skip) in cases {
            let dest = tempfile::tempdir().unwrap();
            let base = base_dir(dest.path(), "L");
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "backup::snapshot::tests::crash_child",
                    "--ignored",
                    "--nocapture",
                ])
                .env("WOP_FAULT_POINT", point)
                .env("WOP_FAULT_SKIP", skip.to_string())
                .env("WOP_FAULT_LIBRARY", lib.path())
                .env("WOP_FAULT_BASE", &base)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .unwrap();
            assert_eq!(status.success(), point == "none", "{point} {skip}");
            for (dir, _) in list(&base) {
                let m = Manifest::read(&dir).unwrap();
                assert!(
                    super::super::verify::verify(&dir).is_empty(),
                    "{point}: {m:?}"
                );
            }
            let partials = clean_partials(&base);
            assert_eq!(partials, usize::from(point != "none"), "{point} {skip}");
            assert_eq!(list(&base).len(), usize::from(point == "none"), "{point}");
            let plan = Plan {
                root: lib.path(),
                library_id: "L",
                kind: Kind::Daily,
                now: t("2026-11-28T10:00:00Z"),
                link_from: None,
            };
            let (dir, _) = write(&plan, &base).unwrap();
            assert!(super::super::verify::verify(&dir).is_empty());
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
        let skip: usize = std::env::var("WOP_FAULT_SKIP").unwrap().parse().unwrap();
        let root = PathBuf::from(std::env::var("WOP_FAULT_LIBRARY").unwrap());
        let base = PathBuf::from(std::env::var("WOP_FAULT_BASE").unwrap());
        let scenario = fail::FailScenario::setup();
        if point != "none" {
            let hits = std::sync::atomic::AtomicUsize::new(0);
            fail::cfg_callback(point, move || {
                if hits.fetch_add(1, std::sync::atomic::Ordering::SeqCst) >= skip {
                    std::process::abort();
                }
            })
            .unwrap();
        }
        let plan = Plan {
            root: &root,
            library_id: "L",
            kind: Kind::Daily,
            now: t("2026-11-28T09:00:00Z"),
            link_from: None,
        };
        write(&plan, &base).unwrap();
        scenario.teardown();
    }
}

/// Hard-link detection on a FAT file system. CI mounts a FAT loop image and
/// sets `WOP_FAT_DIR`; elsewhere this test does nothing.
#[cfg(test)]
#[test]
fn hardlinks_are_unsupported_on_fat() {
    let Some(dir) = std::env::var_os("WOP_FAT_DIR") else {
        return;
    };
    assert!(!hardlinks_supported(Path::new(&dir)));
    assert!(hardlinks_supported(&std::env::temp_dir()));
}
