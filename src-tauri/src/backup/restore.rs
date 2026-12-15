//! The restore screen's side of backups (Phase 3 spec §5): listing
//! snapshots, opening one (a folder, a `.zip` export or an encrypted
//! archive), its tree, and replacing the whole library. Also the manual
//! `.zip` export (§3.6).

use super::files;
use super::manifest::{self, Kind, LIBRARY_DIR, Manifest};
use super::snapshot::{self, Plan};
use super::state::LocalStatus;
use super::{encrypted, verify};
use crate::storage::{frontmatter, scan};
use chrono::{DateTime, Utc};
use serde::Serialize;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Origin {
    Location,
    Fallback,
    File,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Check {
    Verified,
    Failed,
    /// Encrypted, and so far checked only against its checksum.
    ChecksumOnly,
    /// An opened file that hasn't been checked yet.
    Unchecked,
}

/// One row of the snapshot list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Listed {
    pub path: PathBuf,
    pub origin: Origin,
    pub kind: Kind,
    pub at: String,
    pub encrypted: bool,
    pub documents: Option<u32>,
    pub words: Option<u64>,
    pub size: Option<u64>,
    pub check: Check,
}

fn ts(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

fn from_base(base: &Path, origin: Origin, status: &LocalStatus) -> Vec<Listed> {
    snapshot::list(base)
        .into_iter()
        .map(|(path, n)| {
            let m = (!n.encrypted).then(|| Manifest::read(&path).ok()).flatten();
            let name = path
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let check = if n.failed {
                Check::Failed
            } else if n.encrypted && status.unchecked_encrypted.contains(&name) {
                Check::ChecksumOnly
            } else {
                Check::Verified
            };
            let size = match &m {
                Some(m) => Some(m.size()),
                None => fs::metadata(&path).ok().map(|m| m.len()),
            };
            Listed {
                origin,
                kind: n.kind,
                at: ts(n.at),
                encrypted: n.encrypted,
                documents: m.as_ref().map(|m| m.documents),
                words: m.as_ref().map(|m| m.words),
                size,
                check,
                path,
            }
        })
        .collect()
}

/// Every snapshot the restore screen can offer, newest first.
pub fn list(
    location_base: Option<&Path>,
    fallback_base: Option<&Path>,
    opened: &[PathBuf],
    status: &LocalStatus,
) -> Vec<Listed> {
    let mut out = Vec::new();
    if let Some(b) = location_base {
        out.extend(from_base(b, Origin::Location, status));
    }
    if let Some(b) = fallback_base {
        out.extend(from_base(b, Origin::Fallback, status));
    }
    for p in opened {
        if let Some(l) = describe_file(p) {
            out.push(l);
        }
    }
    out.sort_by(|a, b| b.at.cmp(&a.at));
    out
}

/// An opened `.zip` export (or a snapshot archive from elsewhere).
fn describe_file(p: &Path) -> Option<Listed> {
    let name = p.file_name()?.to_string_lossy().into_owned();
    if let Some(n) = snapshot::parse_name(&name).filter(|n| n.encrypted) {
        return Some(Listed {
            path: p.to_path_buf(),
            origin: Origin::File,
            kind: n.kind,
            at: ts(n.at),
            encrypted: true,
            documents: None,
            words: None,
            size: fs::metadata(p).ok().map(|m| m.len()),
            check: Check::Unchecked,
        });
    }
    let m = zip_manifest(p).ok()?;
    Some(Listed {
        path: p.to_path_buf(),
        origin: Origin::File,
        kind: m.kind,
        at: m.created.clone(),
        encrypted: false,
        documents: Some(m.documents),
        words: Some(m.words),
        size: Some(m.size()),
        check: Check::Unchecked,
    })
}

fn zip_manifest(p: &Path) -> io::Result<Manifest> {
    let mut z = zip::ZipArchive::new(fs::File::open(p)?).map_err(io::Error::other)?;
    let f = z.by_name(manifest::FILE_NAME).map_err(io::Error::other)?;
    serde_json::from_reader(f).map_err(io::Error::other)
}

/// A snapshot ready to restore from: a folder with `library/`, the index and
/// the manifest. Archives are unpacked into a scratch folder, deleted on drop.
pub struct Opened {
    pub dir: PathBuf,
    pub manifest: Manifest,
    /// Problems found while opening an unchecked file; shown as a warning.
    pub problems: Vec<String>,
    _scratch: Option<tempfile::TempDir>,
}

impl Opened {
    pub fn library(&self) -> PathBuf {
        self.dir.join(LIBRARY_DIR)
    }

    pub fn taken(&self) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(&self.manifest.created)
            .map(|t| t.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now())
    }
}

#[derive(Debug)]
pub enum OpenError {
    /// An encrypted snapshot and no identity to read it with.
    NeedsKey,
    Io(io::Error),
}

impl From<io::Error> for OpenError {
    fn from(e: io::Error) -> Self {
        OpenError::Io(e)
    }
}

pub fn open(
    path: &Path,
    identity: Option<&age::x25519::Identity>,
    scratch_parent: &Path,
) -> Result<Opened, OpenError> {
    if path.is_dir() {
        return Ok(Opened {
            manifest: Manifest::read(path)?,
            dir: path.to_path_buf(),
            problems: Vec::new(),
            _scratch: None,
        });
    }
    fs::create_dir_all(scratch_parent)?;
    let scratch = tempfile::Builder::new()
        .prefix(".wop-restore-")
        .tempdir_in(scratch_parent)?;
    let encrypted = path.to_string_lossy().ends_with(snapshot::ENCRYPTED_EXT);
    if encrypted {
        let id = identity.ok_or(OpenError::NeedsKey)?;
        encrypted::extract(path, id, scratch.path())?;
    } else {
        let mut z = zip::ZipArchive::new(fs::File::open(path)?).map_err(io::Error::other)?;
        z.extract(scratch.path()).map_err(io::Error::other)?;
    }
    let problems = verify::verify(scratch.path());
    Ok(Opened {
        manifest: Manifest::read(scratch.path())?,
        dir: scratch.path().to_path_buf(),
        problems,
        _scratch: Some(scratch),
    })
}

/// A node of a snapshot's tree, for picking what to restore.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SnapNode {
    pub kind: crate::storage::index::Kind,
    pub id: Option<String>,
    pub name: String,
    /// Relative to the snapshot's `library/`.
    pub rel: String,
    pub children: Vec<SnapNode>,
}

/// Projects, folders and documents in a snapshot, without changing a byte of it.
pub fn tree(library: &Path) -> io::Result<Vec<SnapNode>> {
    use crate::storage::index::Kind as K;
    fn walk(dir: &Path, rel: &str, kind: K) -> io::Result<SnapNode> {
        let json = dir.join(if kind == K::Project {
            scan::PROJECT_FILE
        } else {
            scan::FOLDER_FILE
        });
        let value: Option<serde_json::Value> = fs::read(&json)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok());
        let dir_name = dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let name = value
            .as_ref()
            .and_then(|v| v.get("name")?.as_str().map(str::to_string))
            .unwrap_or(dir_name);
        let id = value
            .as_ref()
            .and_then(|v| v.get("id")?.as_str().map(str::to_string));
        let mut entries: Vec<_> = fs::read_dir(dir)?.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        let mut children = Vec::new();
        for e in entries {
            let n = e.file_name().to_string_lossy().into_owned();
            if n.starts_with('.') {
                continue;
            }
            let child_rel = format!("{rel}/{n}");
            let ft = e.file_type()?;
            if ft.is_dir() {
                children.push(walk(&e.path(), &child_rel, K::Folder)?);
            } else if ft.is_file() && n.ends_with(".md") {
                children.push(doc(&e.path(), child_rel));
            }
        }
        Ok(SnapNode {
            kind,
            id,
            name,
            rel: rel.to_string(),
            children,
        })
    }
    fn doc(path: &Path, rel: String) -> SnapNode {
        let source = fs::read_to_string(path).unwrap_or_default();
        let meta = frontmatter::split(&source)
            .yaml
            .and_then(frontmatter::parse);
        SnapNode {
            kind: K::Document,
            id: meta.as_ref().and_then(|m| m.id.clone()),
            name: meta
                .and_then(|m| m.title)
                .unwrap_or_else(|| scan::stem(path)),
            rel,
            children: Vec::new(),
        }
    }
    let mut out = Vec::new();
    let mut unsorted = Vec::new();
    let mut entries: Vec<_> = fs::read_dir(library)?.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let n = e.file_name().to_string_lossy().into_owned();
        if n.starts_with('.') {
            continue;
        }
        let ft = e.file_type()?;
        if ft.is_dir() {
            out.push(walk(&e.path(), &n, K::Project)?);
        } else if ft.is_file() && n.ends_with(".md") {
            unsorted.push(doc(&e.path(), n));
        }
    }
    if !unsorted.is_empty() {
        out.push(SnapNode {
            kind: K::Project,
            id: Some(scan::UNSORTED_ID.into()),
            name: scan::UNSORTED_NAME.into(),
            rel: String::new(),
            children: unsorted,
        });
    }
    Ok(out)
}

/// How a whole-library restore went wrong.
#[derive(Debug)]
pub enum ReplaceError {
    /// Nothing changed: it failed before the swap, or the swap was undone.
    Unchanged(io::Error),
    /// The swap failed and couldn't be undone; the library may be incomplete.
    Partial(io::Error),
}

const STAGE: &str = ".wop-restore";
const ASIDE: &str = ".wop-replaced";

/// What a restore swaps, relative to `dir`: top-level entries, and the
/// contents of `.wop` except the locks. Hidden entries other than `.wop` (a
/// `.git` folder, a sync tool's marker) and the restore's own folders stay.
fn swapped(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let marker = crate::library::MARKER_DIR;
    let locks = [super::run::LIBRARY_LOCK, "app.lock"];
    let mut out = Vec::new();
    for e in fs::read_dir(dir)?.flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if n == STAGE || n == ASIDE || (n.starts_with('.') && n != marker) {
            continue;
        }
        if n == marker && e.path().is_dir() {
            for inner in fs::read_dir(e.path())?.flatten() {
                let name = inner.file_name().to_string_lossy().into_owned();
                if !locks.contains(&name.as_str()) {
                    out.push(Path::new(marker).join(name));
                }
            }
        } else {
            out.push(PathBuf::from(n));
        }
    }
    Ok(out)
}

/// Moves each of `rels` from `from` to `to`. On failure, says how many moved.
fn move_all(
    rels: &[PathBuf],
    from: &Path,
    to: &Path,
    point: &str,
) -> Result<(), (usize, io::Error)> {
    let _ = point;
    fs::create_dir_all(to.join(crate::library::MARKER_DIR)).map_err(|e| (0, e))?;
    for (i, r) in rels.iter().enumerate() {
        #[cfg(feature = "failpoints")]
        fail::fail_point!(point, |_| Err((i, io::Error::other("failpoint"))));
        fs::rename(from.join(r), to.join(r)).map_err(|e| (i, e))?;
    }
    Ok(())
}

/// Replaces the library's contents with a snapshot's (spec §5). The index is
/// removed, to be rebuilt. The snapshot is copied in first; then the current
/// contents move aside and the copy moves in, and if either step fails the
/// moves are undone, so the library is never left half restored.
pub fn replace_library(root: &Path, opened: &Opened) -> Result<(), ReplaceError> {
    use ReplaceError::{Partial, Unchanged};
    fs::create_dir_all(root).map_err(Unchanged)?;
    let (stage, aside) = (root.join(STAGE), root.join(ASIDE));
    if aside.exists() {
        return Err(Unchanged(io::Error::other(format!(
            "an earlier restore didn't finish; the library as it was is in {}",
            aside.display()
        ))));
    }
    if stage.exists() {
        remove_any(&stage).map_err(Unchanged)?;
    }
    if let Err(e) = files::copy_tree(&opened.library(), &stage) {
        let _ = fs::remove_dir_all(&stage);
        return Err(Unchanged(e));
    }
    let out = swapped(root).map_err(Unchanged)?;
    let inn = swapped(&stage).map_err(Unchanged)?;
    if let Err((moved, e)) = move_all(&out, root, &aside, "backup::restore-move-aside") {
        let undone = move_all(&out[..moved], &aside, root, "");
        return Err(match undone {
            Ok(()) => {
                let _ = fs::remove_dir_all(&aside);
                let _ = fs::remove_dir_all(&stage);
                Unchanged(e)
            }
            Err(_) => Partial(e),
        });
    }
    if let Err((moved, e)) = move_all(&inn, &stage, root, "backup::restore-move-in") {
        let new_back = move_all(&inn[..moved], root, &stage, "");
        let old_back = new_back.is_ok().then(|| move_all(&out, &aside, root, ""));
        return Err(match old_back {
            Some(Ok(())) => {
                let _ = fs::remove_dir_all(&aside);
                let _ = fs::remove_dir_all(&stage);
                Unchanged(e)
            }
            _ => Partial(e),
        });
    }
    for dir in [&aside, &stage] {
        if let Err(e) = fs::remove_dir_all(dir) {
            tracing::warn!(error = %e, "couldn't tidy up after a restore");
        }
    }
    for suffix in ["", "-wal", "-shm"] {
        let mut p = crate::storage::index::path(root).into_os_string();
        p.push(suffix);
        let _ = fs::remove_file(PathBuf::from(p));
    }
    files::sync_dir(root).map_err(Partial)
}

/// Restores a snapshot into a folder that has no library in it any more
/// (the first-run screen, after the library was deleted). Anything but a
/// leftover `.wop` folder counts as someone's files, so it's refused.
pub fn restore_into(root: &Path, opened: &Opened) -> Result<(), ReplaceError> {
    if let Ok(entries) = fs::read_dir(root) {
        let busy = entries
            .flatten()
            .any(|e| !e.file_name().to_string_lossy().starts_with('.'));
        if busy {
            return Err(ReplaceError::Unchanged(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "the folder has files in it",
            )));
        }
    }
    replace_library(root, opened)
}

fn remove_any(p: &Path) -> io::Result<()> {
    if p.is_dir() {
        fs::remove_dir_all(p)
    } else {
        fs::remove_file(p)
    }
}

/// "Export library as .zip…": the same contents as a snapshot, with
/// `manifest.json` at the root. Never pruned.
pub fn export_zip(
    root: &Path,
    library_id: &str,
    dest: &Path,
    now: DateTime<Utc>,
) -> io::Result<Manifest> {
    let parent = dest
        .parent()
        .ok_or_else(|| io::Error::other("no folder for the export"))?;
    let scratch = tempfile::Builder::new()
        .prefix(".wop-export-")
        .tempdir_in(parent)?;
    let plan = Plan {
        root,
        library_id,
        kind: Kind::Export,
        now,
        link_from: None,
    };
    let (dir, m) = snapshot::write(&plan, scratch.path())?;
    let problems = verify::verify(&dir);
    if !problems.is_empty() {
        return Err(io::Error::other(problems.join("; ")));
    }
    let partial = dest.with_extension("zip.partial");
    {
        let file = fs::File::create(&partial)?;
        let mut z = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        let mut stack = vec![dir.clone()];
        let mut paths = Vec::new();
        while let Some(d) = stack.pop() {
            for e in fs::read_dir(&d)?.flatten() {
                if e.file_type()?.is_dir() {
                    stack.push(e.path());
                } else {
                    paths.push(e.path());
                }
            }
        }
        paths.sort();
        for p in paths {
            let rel = p
                .strip_prefix(&dir)
                .map_err(io::Error::other)?
                .to_string_lossy()
                .into_owned();
            z.start_file(rel, opts).map_err(io::Error::other)?;
            io::copy(&mut fs::File::open(&p)?, &mut z)?;
        }
        z.finish().map_err(io::Error::other)?.sync_all()?;
    }
    fs::rename(&partial, dest)?;
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zip_export_lists_opens_and_verifies() {
        let lib = snapshot::tests::library();
        let out = tempfile::tempdir().unwrap();
        let dest = out.path().join("Library.zip");
        let m = export_zip(lib.path(), "L", &dest, Utc::now()).unwrap();
        assert_eq!(m.kind, Kind::Export);
        let listed = list(
            None,
            None,
            std::slice::from_ref(&dest),
            &LocalStatus::default(),
        );
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].documents, Some(2));
        let opened = open(&dest, None, out.path()).unwrap();
        assert!(opened.problems.is_empty(), "{:?}", opened.problems);
        assert!(opened.library().join("Essays/On Walking.md").is_file());
        let leftovers: Vec<_> = fs::read_dir(out.path())
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(
            leftovers.len(),
            2,
            "the zip and the open scratch folder: {leftovers:?}"
        );
        drop(opened);
        assert_eq!(fs::read_dir(out.path()).unwrap().count(), 1);
    }

    #[test]
    fn the_tree_shows_projects_documents_and_unsorted() {
        let lib = snapshot::tests::library();
        let t = tree(lib.path()).unwrap();
        assert_eq!(t.len(), 2);
        assert_eq!(t[0].name, "Essays");
        assert_eq!(t[0].children[0].rel, "Essays/On Walking.md");
        assert_eq!(
            t[0].children[0].id.as_deref(),
            Some("7c1e9a52-5a2f-4b8e-9c1d-3f0b2a4e6d81")
        );
        assert_eq!(t[1].id.as_deref(), Some(scan::UNSORTED_ID));
        assert_eq!(t[1].children[0].rel, "loose.md");
    }

    #[test]
    fn a_library_deleted_with_rm_rf_comes_back_from_a_snapshot() {
        let _serial = quiet_failpoints();
        let lib = snapshot::tests::library();
        let dest = tempfile::tempdir().unwrap();
        let plan = Plan {
            root: lib.path(),
            library_id: "L",
            kind: Kind::Hourly,
            now: Utc::now(),
            link_from: None,
        };
        let (dir, _) = snapshot::write(&plan, dest.path()).unwrap();
        let before = files::walk(lib.path()).unwrap();
        let keep_hidden = lib.path().join(".stfolder");
        fs::write(&keep_hidden, "sync marker").unwrap();
        for e in fs::read_dir(lib.path()).unwrap().flatten() {
            if e.file_name() != ".stfolder" {
                remove_any(&e.path()).unwrap();
            }
        }
        let opened = open(&dir, None, dest.path()).unwrap();
        replace_library(lib.path(), &opened).unwrap();
        let after = files::walk(lib.path()).unwrap();
        let rels = |v: &[files::LibFile]| {
            v.iter()
                .map(|f| f.rel.clone())
                .filter(|r| r != ".stfolder")
                .collect::<Vec<_>>()
        };
        assert_eq!(rels(&after), rels(&before));
        assert!(keep_hidden.exists());
        assert!(!crate::storage::index::path(lib.path()).exists());
        let reopened =
            crate::storage::service::Library::open(lib.path(), "dev", std::sync::Arc::new(|_| {}))
                .unwrap();
        assert_eq!(reopened.rebuild().unwrap().documents, 2);
    }

    fn snapshot_of(lib: &Path, dest: &Path) -> PathBuf {
        let plan = Plan {
            root: lib,
            library_id: "L",
            kind: Kind::Hourly,
            now: Utc::now(),
            link_from: None,
        };
        snapshot::write(&plan, dest).unwrap().0
    }

    #[test]
    fn a_restore_that_fails_leaves_the_library_as_it_was() {
        let lib = snapshot::tests::library();
        let dest = tempfile::tempdir().unwrap();
        let dir = snapshot_of(lib.path(), dest.path());
        let opened = open(&dir, None, dest.path()).unwrap();
        // The snapshot goes (rotated away, the drive unplugged) mid-restore.
        fs::remove_dir_all(opened.library()).unwrap();
        let before = files::walk(lib.path()).unwrap();
        assert!(replace_library(lib.path(), &opened).is_err());
        let rels = |v: &[files::LibFile]| v.iter().map(|f| f.rel.clone()).collect::<Vec<_>>();
        assert_eq!(rels(&files::walk(lib.path()).unwrap()), rels(&before));
        assert!(crate::library::marker_path(lib.path()).is_file());
        let names: Vec<_> = fs::read_dir(lib.path())
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            !names.iter().any(|n| n.starts_with(".wop-restore")),
            "{names:?}"
        );
    }

    /// Moving the restored files in fails after the first one: everything is
    /// put back, so the library really is unchanged.
    #[cfg(feature = "failpoints")]
    #[test]
    fn a_restore_that_fails_mid_swap_puts_the_library_back() {
        let lib = snapshot::tests::library();
        let dest = tempfile::tempdir().unwrap();
        let opened = open(&snapshot_of(lib.path(), dest.path()), None, dest.path()).unwrap();
        fs::write(
            lib.path().join("Essays/Newer.md"),
            "Written after the backup\n",
        )
        .unwrap();
        let before = files::walk(lib.path()).unwrap();
        let scenario = fail::FailScenario::setup();
        fail::cfg("backup::restore-move-in", "1*off->return").unwrap();
        let result = replace_library(lib.path(), &opened);
        scenario.teardown();
        assert!(
            matches!(result, Err(ReplaceError::Unchanged(_))),
            "{result:?}"
        );
        let rels = |v: &[files::LibFile]| v.iter().map(|f| f.rel.clone()).collect::<Vec<_>>();
        assert_eq!(rels(&files::walk(lib.path()).unwrap()), rels(&before));
        let names: Vec<_> = fs::read_dir(lib.path())
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(!names.iter().any(|n| n.starts_with(".wop-re")), "{names:?}");
    }

    /// Failpoints are global: tests whose restores pass the move-in failpoint
    /// hold the scenario lock, so a test that turns it on can't catch them.
    fn quiet_failpoints() -> fail::FailScenario<'static> {
        fail::FailScenario::setup()
    }

    #[test]
    fn restoring_into_a_folder_needs_it_empty_apart_from_wop() {
        let _serial = quiet_failpoints();
        let lib = snapshot::tests::library();
        let dest = tempfile::tempdir().unwrap();
        let opened = open(&snapshot_of(lib.path(), dest.path()), None, dest.path()).unwrap();
        let target = tempfile::tempdir().unwrap();
        let busy = target.path().join("busy");
        fs::create_dir_all(&busy).unwrap();
        fs::write(busy.join("notes.md"), "mine").unwrap();
        assert!(restore_into(&busy, &opened).is_err());
        assert_eq!(fs::read_to_string(busy.join("notes.md")).unwrap(), "mine");
        // A wiped library (only `.wop` left), and a folder that's gone.
        let wiped = target.path().join("wiped");
        fs::create_dir_all(wiped.join(".wop")).unwrap();
        restore_into(&wiped, &opened).unwrap();
        assert!(wiped.join("Essays/On Walking.md").is_file());
        assert!(crate::library::marker_path(&wiped).is_file());
        let gone = target.path().join("gone");
        restore_into(&gone, &opened).unwrap();
        assert!(gone.join("loose.md").is_file());
    }

    #[test]
    fn an_encrypted_snapshot_needs_the_key() {
        let lib = snapshot::tests::library();
        let dest = tempfile::tempdir().unwrap();
        let id = age::x25519::Identity::generate();
        let path = encrypted::write(
            lib.path(),
            dest.path(),
            "L",
            Kind::Daily,
            Utc::now(),
            &id.to_public().to_string(),
        )
        .unwrap();
        assert!(matches!(
            open(&path, None, dest.path()),
            Err(OpenError::NeedsKey)
        ));
        let opened = open(&path, Some(&id), dest.path()).unwrap();
        assert!(opened.problems.is_empty());
        assert_eq!(opened.manifest.documents, 2);
    }
}
