//! `manifest.json` (Phase 3 spec §3.2).

use serde::{Deserialize, Serialize};
use std::path::Path;

pub const FORMAT: u32 = 1;
pub const FILE_NAME: &str = "manifest.json";
/// Where library files sit inside a snapshot.
pub const LIBRARY_DIR: &str = "library";
pub const INDEX_FILE: &str = "index.sqlite";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Hourly,
    Daily,
    /// Taken before a whole-library restore; kept 30 days whatever rotation says.
    PreRestore,
    /// A manual `.zip` export; never pruned.
    Export,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Hourly => "hourly",
            Kind::Daily => "daily",
            Kind::PreRestore => "pre-restore",
            Kind::Export => "export",
        }
    }

    pub fn parse(s: &str) -> Option<Kind> {
        serde_json::from_value(s.into()).ok()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    /// Inside the snapshot, for example `library/Essays/On Walking.md`.
    pub path: String,
    pub size: u64,
    pub sha256: String,
    #[serde(default)]
    pub mtime_ns: i64,
    /// Word count of a document, reused by the next snapshot when unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub format: u32,
    pub app_version: String,
    pub library_id: String,
    pub kind: Kind,
    pub created: String,
    pub schema_version: i64,
    pub files: Vec<FileEntry>,
    pub documents: u32,
    pub words: u64,
    /// Documents in the index snapshot, if one was taken; the test restore
    /// compares the restored index against it.
    #[serde(default)]
    pub index_documents: Option<u32>,
    #[serde(default)]
    pub fingerprint: Option<String>,
}

impl Manifest {
    pub fn read(dir: &Path) -> std::io::Result<Manifest> {
        let bytes = std::fs::read(dir.join(FILE_NAME))?;
        serde_json::from_slice(&bytes).map_err(std::io::Error::other)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut b = serde_json::to_vec_pretty(self).expect("manifest serializes");
        b.push(b'\n');
        b
    }

    /// The library-relative path of an entry, or `None` for the index.
    pub fn library_rel(path: &str) -> Option<&str> {
        path.strip_prefix(LIBRARY_DIR)?.strip_prefix('/')
    }

    pub fn size(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
}

/// Is this library file a document (not trash, history or metadata)?
pub fn is_document(rel: &str) -> bool {
    rel.ends_with(".md") && !rel.starts_with(".wop/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_use_the_names_in_the_spec() {
        assert_eq!(Kind::parse("pre-restore"), Some(Kind::PreRestore));
        assert_eq!(Kind::Hourly.as_str(), "hourly");
        assert_eq!(Kind::parse("weekly"), None);
    }

    #[test]
    fn library_paths_and_documents() {
        assert_eq!(
            Manifest::library_rel("library/Essays/a.md"),
            Some("Essays/a.md")
        );
        assert_eq!(Manifest::library_rel("index.sqlite"), None);
        assert!(is_document("Essays/a.md"));
        assert!(is_document("loose.md"));
        assert!(!is_document(".wop/trash/x/a.md"));
    }
}
