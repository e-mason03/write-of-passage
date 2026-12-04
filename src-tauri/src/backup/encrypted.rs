//! Encrypted snapshots: one `tar.zst.age` archive with a plain-text SHA-256
//! next to it (Phase 3 spec §8).

use super::files::{self, HashingWriter};
use super::manifest::{self, FileEntry, INDEX_FILE, Kind, LIBRARY_DIR, Manifest};
use super::snapshot::{self, ENCRYPTED_EXT, PARTIAL};
use crate::storage::{parse, wordcount};
use chrono::{DateTime, Utc};
use std::fs::{self, File};
use std::io::{self, BufReader, Read};
use std::path::{Path, PathBuf};

pub const SUM_EXT: &str = ".sha256";

fn other<E: std::fmt::Display>(e: E) -> io::Error {
    io::Error::other(e.to_string())
}

fn sum_path(archive: &Path) -> PathBuf {
    let mut p = archive.as_os_str().to_owned();
    p.push(SUM_EXT);
    PathBuf::from(p)
}

fn append(
    tar: &mut tar::Builder<impl io::Write>,
    path: &str,
    bytes: &[u8],
    mtime: u64,
) -> io::Result<()> {
    let mut h = tar::Header::new_gnu();
    h.set_size(bytes.len() as u64);
    h.set_mode(0o644);
    h.set_mtime(mtime);
    h.set_cksum();
    tar.append_data(&mut h, path, bytes)
}

/// Writes an encrypted snapshot of the library for `recipient` (`age1…`).
/// Only the public key is needed, so headless runs never touch the keychain.
pub fn write(
    root: &Path,
    base: &Path,
    library_id: &str,
    kind: Kind,
    now: DateTime<Utc>,
    recipient: &str,
) -> io::Result<PathBuf> {
    let recipient: age::x25519::Recipient = recipient.parse().map_err(other)?;
    fs::create_dir_all(base)?;
    let now = snapshot::free_time(base, now, kind, ENCRYPTED_EXT);
    let final_name = format!("{}{ENCRYPTED_EXT}", snapshot::name(now, kind));
    let final_path = base.join(&final_name);
    let partial = base.join(format!("{final_name}{PARTIAL}"));
    let encryptor =
        age::Encryptor::with_recipients(std::iter::once(&recipient as &dyn age::Recipient))
            .map_err(other)?;
    let sink = encryptor.wrap_output(HashingWriter::new(File::create(&partial)?))?;
    let mut tar = tar::Builder::new(zstd::Encoder::new(sink, 3)?);

    let library = files::walk(root)?;
    let mut entries = Vec::with_capacity(library.len() + 1);
    let (mut documents, mut words) = (0u32, 0u64);
    for f in &library {
        let bytes = fs::read(&f.abs)?;
        let path = format!("{LIBRARY_DIR}/{}", f.rel);
        let doc_words = manifest::is_document(&f.rel).then(|| {
            let text = String::from_utf8_lossy(&bytes);
            wordcount::count_document(&parse::parse(&text)).words
        });
        if let Some(w) = doc_words {
            documents += 1;
            words += u64::from(w);
        }
        append(
            &mut tar,
            &path,
            &bytes,
            (f.mtime_ns / 1_000_000_000).max(0) as u64,
        )?;
        entries.push(FileEntry {
            path,
            size: bytes.len() as u64,
            sha256: files::sha256_hex(&bytes),
            mtime_ns: f.mtime_ns,
            words: doc_words,
        });
        std::thread::yield_now();
    }
    let tmp = base.join(format!(".index-{}.sqlite", uuid::Uuid::new_v4().simple()));
    let index_documents = snapshot::snapshot_index(root, &tmp)?;
    if index_documents.is_some() {
        let bytes = fs::read(&tmp)?;
        fs::remove_file(&tmp)?;
        append(&mut tar, INDEX_FILE, &bytes, now.timestamp().max(0) as u64)?;
        entries.push(FileEntry {
            path: INDEX_FILE.into(),
            size: bytes.len() as u64,
            sha256: files::sha256_hex(&bytes),
            mtime_ns: 0,
            words: None,
        });
    }
    let m = Manifest {
        format: manifest::FORMAT,
        app_version: env!("CARGO_PKG_VERSION").into(),
        library_id: library_id.into(),
        kind,
        created: now.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        schema_version: crate::storage::index::SCHEMA_VERSION,
        files: entries,
        documents,
        words,
        index_documents,
        fingerprint: Some(files::fingerprint(&library)),
    };
    append(
        &mut tar,
        manifest::FILE_NAME,
        &m.to_bytes(),
        now.timestamp().max(0) as u64,
    )?;
    let sink = tar.into_inner()?.finish()?;
    let (file, sha) = sink.finish()?.finish();
    file.sync_all()?;
    drop(file);
    fs::write(sum_path(&final_path), format!("{sha}  {final_name}\n"))?;
    fs::rename(&partial, &final_path)?;
    files::sync_dir(base)?;
    Ok(final_path)
}

/// Checks an archive against its `.sha256` file; all a headless run can do
/// without the identity.
pub fn verify_checksum(archive: &Path) -> Vec<String> {
    let want = match fs::read_to_string(sum_path(archive)) {
        Ok(s) => s.split_whitespace().next().unwrap_or_default().to_string(),
        Err(e) => return vec![format!("checksum file unreadable: {e}")],
    };
    match files::sha256_file(archive) {
        Ok(got) if got == want => Vec::new(),
        Ok(_) => vec!["archive checksum mismatch".into()],
        Err(e) => vec![format!("archive unreadable: {e}")],
    }
}

/// Decrypts and unpacks an archive into `dest`, which then has the same
/// layout as a snapshot folder.
pub fn extract(archive: &Path, identity: &age::x25519::Identity, dest: &Path) -> io::Result<()> {
    let decryptor = age::Decryptor::new(BufReader::new(File::open(archive)?)).map_err(other)?;
    let reader = decryptor
        .decrypt(std::iter::once(identity as &dyn age::Identity))
        .map_err(other)?;
    let mut tar = tar::Archive::new(zstd::Decoder::new(reader)?);
    fs::create_dir_all(dest)?;
    tar.unpack(dest)
}

/// The full check (spec §8): decrypt, check every file and the index.
pub fn full_verify(
    archive: &Path,
    identity: &age::x25519::Identity,
    scratch_parent: &Path,
) -> Vec<String> {
    let mut problems = verify_checksum(archive);
    let scratch = match tempfile::Builder::new()
        .prefix(".wop-verify-")
        .tempdir_in(scratch_parent)
    {
        Ok(t) => t,
        Err(e) => return vec![format!("no scratch folder: {e}")],
    };
    match extract(archive, identity, scratch.path()) {
        Ok(()) => problems.extend(super::verify::verify(scratch.path())),
        Err(e) => problems.push(format!("can't decrypt: {e}")),
    }
    problems
}

/// Reads the manifest of an archive without unpacking the library.
pub fn read_manifest(archive: &Path, identity: &age::x25519::Identity) -> io::Result<Manifest> {
    let decryptor = age::Decryptor::new(BufReader::new(File::open(archive)?)).map_err(other)?;
    let reader = decryptor
        .decrypt(std::iter::once(identity as &dyn age::Identity))
        .map_err(other)?;
    let mut tar = tar::Archive::new(zstd::Decoder::new(reader)?);
    for entry in tar.entries()? {
        let mut entry = entry?;
        if entry.path()?.as_os_str() == manifest::FILE_NAME {
            let mut b = Vec::new();
            entry.read_to_end(&mut b)?;
            return serde_json::from_slice(&b).map_err(other);
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "no manifest in the archive",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use age::secrecy::ExposeSecret;

    #[test]
    fn an_archive_round_trips_with_only_the_identity() {
        let lib = snapshot::tests::library();
        let dest = tempfile::tempdir().unwrap();
        let id = age::x25519::Identity::generate();
        let recipient = id.to_public().to_string();
        let path = write(
            lib.path(),
            dest.path(),
            "L",
            Kind::Daily,
            Utc::now(),
            &recipient,
        )
        .unwrap();
        assert!(path.to_string_lossy().ends_with("_daily.tar.zst.age"));
        assert!(verify_checksum(&path).is_empty());
        assert!(full_verify(&path, &id, dest.path()).is_empty());
        let m = read_manifest(&path, &id).unwrap();
        assert_eq!(m.documents, 2);
        // A recovery key typed back in (the `AGE-SECRET-KEY-…` string) works too.
        let typed: age::x25519::Identity = id.to_string().expose_secret().parse().unwrap();
        let out = tempfile::tempdir().unwrap();
        extract(&path, &typed, out.path()).unwrap();
        assert!(out.path().join("library/Essays/On Walking.md").is_file());
        assert_eq!(snapshot::list(dest.path()).len(), 1);
    }

    #[test]
    fn a_damaged_archive_fails_its_checksum() {
        let lib = snapshot::tests::library();
        let dest = tempfile::tempdir().unwrap();
        let id = age::x25519::Identity::generate();
        let path = write(
            lib.path(),
            dest.path(),
            "L",
            Kind::Hourly,
            Utc::now(),
            &id.to_public().to_string(),
        )
        .unwrap();
        let mut b = fs::read(&path).unwrap();
        let mid = b.len() / 2;
        b[mid] ^= 1;
        fs::write(&path, b).unwrap();
        assert_eq!(verify_checksum(&path), vec!["archive checksum mismatch"]);
        assert!(!full_verify(&path, &id, dest.path()).is_empty());
    }

    #[test]
    fn the_wrong_identity_cant_decrypt() {
        let lib = snapshot::tests::library();
        let dest = tempfile::tempdir().unwrap();
        let id = age::x25519::Identity::generate();
        let path = write(
            lib.path(),
            dest.path(),
            "L",
            Kind::Daily,
            Utc::now(),
            &id.to_public().to_string(),
        )
        .unwrap();
        let other = age::x25519::Identity::generate();
        assert!(extract(&path, &other, &dest.path().join("x")).is_err());
    }
}
