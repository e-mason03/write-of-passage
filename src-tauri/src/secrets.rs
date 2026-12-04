//! Secrets (Phase 3 spec §7): the OS keychain through Secret Service, or an
//! age-encrypted file when no Secret Service answers. Used for the backup
//! identity here and for publishing credentials in Phase 5.

use age::secrecy::SecretString;
use std::collections::BTreeMap;
use std::fmt;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use zeroize::{Zeroize, Zeroizing};

pub const SERVICE: &str = "write-of-passage";
pub const BACKUP_IDENTITY: &str = "backup:age-identity";
/// How long Secret Service has to answer at startup before the file is used.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(2);

/// A secret value. Its memory is zeroed on drop, and it has no `Display` and
/// a `Debug` that hides the value, so it can't end up in a log by accident.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(Zeroizing<Vec<u8>>);

impl Secret {
    pub fn new(bytes: Vec<u8>) -> Self {
        Self(Zeroizing::new(bytes))
    }

    pub fn from_text(s: &str) -> Self {
        Self::new(s.as_bytes().to_vec())
    }

    pub fn expose(&self) -> &[u8] {
        &self.0
    }

    pub fn expose_str(&self) -> Option<&str> {
        std::str::from_utf8(&self.0).ok()
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<hidden>)")
    }
}

#[derive(Debug)]
pub enum Error {
    /// The file store needs its passphrase (asked once per session).
    Locked,
    WrongPassphrase,
    Unavailable(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Locked => f.write_str("the secrets file is locked"),
            Error::WrongPassphrase => f.write_str("wrong passphrase"),
            Error::Unavailable(m) => write!(f, "secret store unavailable: {m}"),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// Where secrets live.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Keyring,
    File,
}

enum Backend {
    Keyring(Arc<keyring_core::CredentialStore>),
    File(FileStore),
}

pub struct Secrets {
    backend: Backend,
}

impl Secrets {
    /// Uses Secret Service if it answers within `PROBE_TIMEOUT`, else the file.
    pub fn init(file: PathBuf) -> Secrets {
        Self::init_with(file, || {
            zbus_secret_service_keyring_store::Store::new()
                .map(|s| s as Arc<keyring_core::CredentialStore>)
                .map_err(|e| e.to_string())
        })
    }

    fn init_with(
        file: PathBuf,
        probe: impl FnOnce() -> std::result::Result<Arc<keyring_core::CredentialStore>, String>
        + Send
        + 'static,
    ) -> Secrets {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(probe());
        });
        match rx.recv_timeout(PROBE_TIMEOUT) {
            Ok(Ok(store)) => Secrets {
                backend: Backend::Keyring(store),
            },
            other => {
                let why = match other {
                    Ok(Err(e)) => e.to_string(),
                    _ => "no answer".into(),
                };
                tracing::info!(reason = %why, "Secret Service unavailable; using the secrets file");
                Secrets::file(file)
            }
        }
    }

    pub fn file(path: PathBuf) -> Secrets {
        Secrets {
            backend: Backend::File(FileStore::new(path)),
        }
    }

    pub fn kind(&self) -> Kind {
        match self.backend {
            Backend::Keyring(_) => Kind::Keyring,
            Backend::File(_) => Kind::File,
        }
    }

    /// The file store is locked until `unlock` is called; the keyring never is.
    pub fn locked(&self) -> bool {
        match &self.backend {
            Backend::Keyring(_) => false,
            Backend::File(f) => f.passphrase.lock().map(|p| p.is_none()).unwrap_or(true),
        }
    }

    /// Gives the file store its passphrase. A new file is created with it.
    pub fn unlock(&self, passphrase: &str) -> Result<()> {
        match &self.backend {
            Backend::Keyring(_) => Ok(()),
            Backend::File(f) => f.unlock(passphrase),
        }
    }

    pub fn get(&self, key: &str) -> Result<Option<Secret>> {
        match &self.backend {
            Backend::Keyring(store) => match entry(store, key)?.get_secret() {
                Ok(bytes) => Ok(Some(Secret::new(bytes))),
                Err(keyring_core::Error::NoEntry) => Ok(None),
                Err(e) => Err(Error::Unavailable(e.to_string())),
            },
            Backend::File(f) => Ok(f.load()?.remove(key).map(|v| Secret::new(v.into_bytes()))),
        }
    }

    pub fn set(&self, key: &str, value: &Secret) -> Result<()> {
        match &self.backend {
            Backend::Keyring(store) => entry(store, key)?
                .set_secret(value.expose())
                .map_err(|e| Error::Unavailable(e.to_string())),
            Backend::File(f) => {
                let mut map = f.load()?;
                let text = value
                    .expose_str()
                    .ok_or_else(|| Error::Unavailable("secrets must be text".into()))?;
                map.insert(key.to_string(), text.to_string());
                f.save(&map)
            }
        }
    }

    pub fn delete(&self, key: &str) -> Result<()> {
        match &self.backend {
            Backend::Keyring(store) => match entry(store, key)?.delete_credential() {
                Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
                Err(e) => Err(Error::Unavailable(e.to_string())),
            },
            Backend::File(f) => {
                let mut map = f.load()?;
                if map.remove(key).is_some() {
                    f.save(&map)?;
                }
                Ok(())
            }
        }
    }
}

fn entry(store: &Arc<keyring_core::CredentialStore>, key: &str) -> Result<keyring_core::Entry> {
    keyring_core::Entry::new_in_store(store, SERVICE, key)
        .map_err(|e| Error::Unavailable(e.to_string()))
}

/// `$XDG_DATA_HOME/write-of-passage/secrets.age`.
pub fn default_file() -> Option<PathBuf> {
    dirs::data_dir().map(|d| d.join("write-of-passage").join("secrets.age"))
}

/// A JSON map of secrets, encrypted to a passphrase (scrypt).
struct FileStore {
    path: PathBuf,
    passphrase: Mutex<Option<SecretString>>,
}

/// Zeroes the plaintext map's values when dropped.
struct Plain(BTreeMap<String, String>);

impl Drop for Plain {
    fn drop(&mut self) {
        for v in self.0.values_mut() {
            v.zeroize();
        }
    }
}

impl std::ops::Deref for Plain {
    type Target = BTreeMap<String, String>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for Plain {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl FileStore {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            passphrase: Mutex::new(None),
        }
    }

    fn unlock(&self, passphrase: &str) -> Result<()> {
        let pass = SecretString::from(passphrase.to_string());
        if self.path.exists() {
            decrypt(&self.path, &pass)?;
        }
        *self.passphrase.lock().map_err(|_| Error::Locked)? = Some(pass);
        if !self.path.exists() {
            self.save(&Plain(BTreeMap::new()))?;
        }
        Ok(())
    }

    fn pass(&self) -> Result<SecretString> {
        self.passphrase
            .lock()
            .map_err(|_| Error::Locked)?
            .clone()
            .ok_or(Error::Locked)
    }

    fn load(&self) -> Result<Plain> {
        let pass = self.pass()?;
        if !self.path.exists() {
            return Ok(Plain(BTreeMap::new()));
        }
        decrypt(&self.path, &pass)
    }

    fn save(&self, map: &Plain) -> Result<()> {
        let pass = self.pass()?;
        let plain = Zeroizing::new(serde_json::to_vec(&map.0).expect("map serializes"));
        let mut out = Vec::new();
        #[allow(unused_mut)]
        let mut recipient = age::scrypt::Recipient::new(pass);
        // Debug builds run scrypt very slowly; tests don't need the real cost.
        #[cfg(test)]
        recipient.set_work_factor(10);
        let enc =
            age::Encryptor::with_recipients(std::iter::once(&recipient as &dyn age::Recipient))
                .map_err(|e| Error::Unavailable(e.to_string()))?;
        let mut w = enc.wrap_output(&mut out).map_err(io_err)?;
        w.write_all(&plain).map_err(io_err)?;
        w.finish().map_err(io_err)?;
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(io_err)?;
        }
        crate::storage::safe_write(&self.path, &out).map_err(io_err)?;
        restrict(&self.path);
        Ok(())
    }
}

fn io_err(e: io::Error) -> Error {
    Error::Unavailable(e.to_string())
}

fn decrypt(path: &Path, pass: &SecretString) -> Result<Plain> {
    let bytes = std::fs::read(path).map_err(io_err)?;
    let dec = age::Decryptor::new(&bytes[..]).map_err(|e| Error::Unavailable(e.to_string()))?;
    let id = age::scrypt::Identity::new(pass.clone());
    let mut r = dec
        .decrypt(std::iter::once(&id as &dyn age::Identity))
        .map_err(|_| Error::WrongPassphrase)?;
    let mut plain = Zeroizing::new(Vec::new());
    r.read_to_end(&mut plain).map_err(io_err)?;
    let map = serde_json::from_slice(&plain).map_err(|e| Error::Unavailable(e.to_string()))?;
    Ok(Plain(map))
}

/// Owner-only permissions on the secrets file.
fn restrict(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
}

/// Checks that a passphrase meets the minimum, so the file isn't trivially guessed.
pub fn passphrase_ok(p: &str) -> bool {
    p.chars().count() >= 8
}

#[allow(dead_code)]
fn _assert_send_sync() {
    fn check<T: Send + Sync>() {}
    check::<Secrets>();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_never_print_their_value() {
        let s = Secret::from_text("hunter2-token");
        assert_eq!(format!("{s:?}"), "Secret(<hidden>)");
        assert!(!format!("{:?}", Some(s.clone())).contains("hunter2"));
    }

    #[test]
    fn the_file_store_round_trips_after_unlocking() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secrets.age");
        let s = Secrets::file(path.clone());
        assert!(s.locked());
        assert!(matches!(s.get("k"), Err(Error::Locked)));
        s.unlock("correct horse").unwrap();
        s.set(BACKUP_IDENTITY, &Secret::from_text("AGE-SECRET-KEY-1XYZ"))
            .unwrap();
        s.set("target:1:token", &Secret::from_text("t")).unwrap();
        let raw = std::fs::read(&path).unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains("AGE-SECRET-KEY"));
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );

        // A new session asks again; a wrong passphrase is refused.
        let again = Secrets::file(path.clone());
        assert!(matches!(
            again.unlock("wrong one!"),
            Err(Error::WrongPassphrase)
        ));
        again.unlock("correct horse").unwrap();
        let got = again.get(BACKUP_IDENTITY).unwrap().unwrap();
        assert_eq!(got.expose_str(), Some("AGE-SECRET-KEY-1XYZ"));
        again.delete("target:1:token").unwrap();
        assert!(again.get("target:1:token").unwrap().is_none());
    }

    #[test]
    fn with_no_secret_service_the_file_is_used() {
        let dir = tempfile::tempdir().unwrap();
        let s = Secrets::init_with(dir.path().join("a.age"), || Err("no D-Bus".into()));
        assert_eq!(s.kind(), Kind::File);
        // One that never answers is given up on after the timeout.
        let start = std::time::Instant::now();
        let s = Secrets::init_with(dir.path().join("b.age"), || {
            std::thread::sleep(Duration::from_secs(30));
            Err("late".into())
        });
        assert_eq!(s.kind(), Kind::File);
        assert!(start.elapsed() < PROBE_TIMEOUT + Duration::from_secs(1));
    }

    /// Needs a running, unlocked Secret Service (CI starts gnome-keyring-daemon).
    #[test]
    #[ignore]
    fn the_keyring_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let s = Secrets::init(dir.path().join("unused.age"));
        assert_eq!(s.kind(), Kind::Keyring);
        let key = format!("test:{}", uuid::Uuid::new_v4());
        s.set(&key, &Secret::from_text("value")).unwrap();
        assert_eq!(s.get(&key).unwrap().unwrap().expose_str(), Some("value"));
        s.delete(&key).unwrap();
        assert!(s.get(&key).unwrap().is_none());
    }
}
