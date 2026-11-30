//! The files a backup copies, the change fingerprint, and hashing copies
//! (Phase 3 spec §3.2, §3.3).

use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// A library file a snapshot copies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibFile {
    /// Relative to the library root, with `/` separators.
    pub rel: String,
    pub abs: PathBuf,
    pub size: u64,
    pub mtime_ns: i64,
}

/// The index and lock files change all the time and are never copied.
fn excluded(rel: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    rel.starts_with(".wop/index.sqlite")
        || rel == ".wop/app.lock"
        || rel == ".wop/backup.lock"
        || crate::storage::is_temp_name(name)
}

/// Every file a snapshot copies, sorted by path. Symbolic links are skipped.
pub fn walk(root: &Path) -> io::Result<Vec<LibFile>> {
    let mut out = Vec::new();
    let mut stack = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = stack.pop() {
        for e in fs::read_dir(&dir)? {
            let e = e?;
            let name = e.file_name().to_string_lossy().into_owned();
            let rel = format!("{prefix}{name}");
            let ft = e.file_type()?;
            if ft.is_dir() {
                stack.push((e.path(), format!("{rel}/")));
            } else if ft.is_file() && !excluded(&rel) {
                let meta = e.metadata()?;
                out.push(LibFile {
                    rel,
                    abs: e.path(),
                    size: meta.len(),
                    mtime_ns: meta.mtime() * 1_000_000_000 + meta.mtime_nsec(),
                });
            }
        }
    }
    out.sort_by(|a, b| a.rel.cmp(&b.rel));
    Ok(out)
}

/// BLAKE3 of the sorted (path, size, mtime) list. It changes on any edit,
/// deletion or rename of a file a snapshot would copy.
pub fn fingerprint(files: &[LibFile]) -> String {
    let mut h = blake3::Hasher::new();
    for f in files {
        h.update(f.rel.as_bytes());
        h.update(&[0]);
        h.update(&f.size.to_le_bytes());
        h.update(&f.mtime_ns.to_le_bytes());
    }
    h.finalize().to_hex().to_string()
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn sha256_file(path: &Path) -> io::Result<String> {
    let mut f = File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex(&h.finalize()))
}

/// Copies a file, returning its SHA-256. The copy is synced and keeps the
/// source's modified time.
pub fn copy_hashing(src: &Path, dst: &Path) -> io::Result<String> {
    let mut from = File::open(src)?;
    let mtime = from.metadata()?.modified()?;
    let mut to = File::create(dst)?;
    let mut h = Sha256::new();
    let mut buf = vec![0; 64 * 1024];
    loop {
        let n = from.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        to.write_all(&buf[..n])?;
    }
    to.set_modified(mtime)?;
    to.sync_all()?;
    Ok(hex(&h.finalize()))
}

/// A writer that hashes what goes through it.
pub struct HashingWriter<W: Write> {
    pub inner: W,
    hasher: Sha256,
}

impl<W: Write> HashingWriter<W> {
    pub fn new(inner: W) -> Self {
        Self {
            inner,
            hasher: Sha256::new(),
        }
    }

    pub fn finish(self) -> (W, String) {
        (self.inner, hex(&self.hasher.finalize()))
    }
}

impl<W: Write> Write for HashingWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.hasher.update(&buf[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// Syncs a directory, so renames and new entries in it are durable.
pub fn sync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}

/// Copies a whole directory tree (for test restores and restores).
pub fn copy_tree(src: &Path, dst: &Path) -> io::Result<()> {
    fs::create_dir_all(dst)?;
    for e in fs::read_dir(src)? {
        let e = e?;
        let to = dst.join(e.file_name());
        let ft = e.file_type()?;
        if ft.is_dir() {
            copy_tree(&e.path(), &to)?;
        } else if ft.is_file() {
            fs::copy(e.path(), &to)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let r = dir.path();
        for (p, text) in [
            ("Essays/On Walking.md", "a"),
            ("Essays/.project.json", "{}"),
            (".wop/library.json", "{}"),
            (".wop/index.sqlite", "db"),
            (".wop/index.sqlite-wal", "wal"),
            (".wop/app.lock", ""),
            (".wop/backup.lock", ""),
            (".wop/trash/x/Gone.md", "g"),
            (".wop/history/id/t.md.zst", "z"),
            ("Essays/.On Walking.md.wop-tmp-abc", "tmp"),
        ] {
            let path = r.join(p);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        dir
    }

    #[test]
    fn walk_skips_the_index_locks_and_temp_files() {
        let dir = tree();
        let rels: Vec<String> = walk(dir.path())
            .unwrap()
            .into_iter()
            .map(|f| f.rel)
            .collect();
        assert_eq!(
            rels,
            vec![
                ".wop/history/id/t.md.zst",
                ".wop/library.json",
                ".wop/trash/x/Gone.md",
                "Essays/.project.json",
                "Essays/On Walking.md",
            ]
        );
    }

    #[test]
    fn the_fingerprint_ignores_the_index_but_sees_deletes() {
        let dir = tree();
        let before = fingerprint(&walk(dir.path()).unwrap());
        fs::write(dir.path().join(".wop/index.sqlite"), "changed db").unwrap();
        fs::write(dir.path().join(".wop/app.lock"), "pid").unwrap();
        assert_eq!(fingerprint(&walk(dir.path()).unwrap()), before);
        fs::remove_file(dir.path().join("Essays/On Walking.md")).unwrap();
        assert_ne!(fingerprint(&walk(dir.path()).unwrap()), before);
    }

    #[test]
    fn copy_hashing_keeps_the_modified_time() {
        let dir = tree();
        let src = dir.path().join("Essays/On Walking.md");
        let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        File::options()
            .write(true)
            .open(&src)
            .unwrap()
            .set_modified(old)
            .unwrap();
        let dst = dir.path().join("copy.md");
        let sha = copy_hashing(&src, &dst).unwrap();
        assert_eq!(sha, sha256_hex(b"a"));
        assert_eq!(fs::metadata(&dst).unwrap().modified().unwrap(), old);
    }
}
