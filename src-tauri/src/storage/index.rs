//! The SQLite index at `.wop/index.sqlite` (Phase 1 spec §7.4). It's a cache: deleting it is safe.

use rusqlite::{Connection, OptionalExtension, params};
use rusqlite_migration::{M, Migrations};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const FILE_NAME: &str = "index.sqlite";

fn migrations() -> Migrations<'static> {
    Migrations::new(vec![
        M::up(include_str!("../../migrations/001_initial.sql")),
        M::up(include_str!("../../migrations/002_history.sql")),
        M::up(include_str!("../../migrations/003_goals.sql")),
    ])
}

pub const SCHEMA_VERSION: i64 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Project,
    Folder,
    Document,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Kind::Project => "project",
            Kind::Folder => "folder",
            Kind::Document => "document",
        }
    }

    fn parse(s: &str) -> Kind {
        match s {
            "project" => Kind::Project,
            "folder" => Kind::Folder,
            _ => Kind::Document,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeRow {
    pub id: String,
    pub kind: Kind,
    pub parent_id: Option<String>,
    pub project_id: String,
    pub name: String,
    pub rel_path: String,
    pub sort_index: i64,
    pub word_count: Option<u32>,
    pub char_count: Option<u32>,
    pub created: Option<String>,
    pub mtime_ns: i64,
    pub size_bytes: i64,
    pub content_hash: Option<String>,
    pub trashed_at: Option<String>,
}

/// Marks around matches in `SearchHit::snippet`: private-use characters, so
/// brackets in the text can't be mistaken for them.
pub const MATCH_START: char = '\u{E000}';
pub const MATCH_END: char = '\u{E001}';

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SearchHit {
    pub id: String,
    pub title: String,
    pub project_id: String,
    pub snippet: String,
}

/// Searchable text of one document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocText {
    pub id: String,
    pub title: String,
    pub body: String,
}

pub struct Index {
    pub(super) conn: Connection,
}

/// Why the index was rebuilt from scratch, if it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fresh {
    Existing,
    Missing,
    Corrupt,
    NewerSchema,
}

pub fn path(root: &Path) -> PathBuf {
    root.join(crate::library::MARKER_DIR).join(FILE_NAME)
}

/// A second connection to an open index, for goals (Phase 4).
pub fn connect_existing(root: &Path) -> rusqlite::Result<Connection> {
    connect(&path(root))
}

fn remove_files(db: &Path) {
    for suffix in ["", "-wal", "-shm"] {
        let mut p = db.as_os_str().to_owned();
        p.push(suffix);
        let _ = std::fs::remove_file(PathBuf::from(p));
    }
}

fn connect(db: &Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open(db)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    Ok(conn)
}

/// What's wrong with an existing database, if anything.
fn check(conn: &Connection) -> Option<Fresh> {
    let ok: rusqlite::Result<String> = conn.query_row("PRAGMA quick_check", [], |r| r.get(0));
    if ok.as_deref() != Ok("ok") {
        return Some(Fresh::Corrupt);
    }
    let version: i64 = conn
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .ok()?;
    (version > SCHEMA_VERSION).then_some(Fresh::NewerSchema)
}

impl Index {
    /// Opens the index, starting a new one if it's missing, corrupt or too new.
    pub fn open(root: &Path) -> rusqlite::Result<(Index, Fresh)> {
        let db = path(root);
        let mut fresh = if db.exists() {
            Fresh::Existing
        } else {
            Fresh::Missing
        };
        if fresh == Fresh::Missing {
            // A WAL left behind by a deleted database must not be replayed.
            remove_files(&db);
        }
        if fresh == Fresh::Existing {
            match connect(&db) {
                Ok(conn) => {
                    if let Some(problem) = check(&conn) {
                        fresh = problem;
                    }
                }
                Err(_) => fresh = Fresh::Corrupt,
            }
            if fresh != Fresh::Existing {
                tracing::warn!(reason = ?fresh, "index will be rebuilt");
                remove_files(&db);
            }
        }
        let mut conn = connect(&db)?;
        migrations().to_latest(&mut conn).map_err(|e| {
            rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(1), Some(e.to_string()))
        })?;
        Ok((Index { conn }, fresh))
    }

    /// An in-memory database with the full schema.
    pub fn memory_connection() -> Connection {
        let mut conn = Connection::open_in_memory().expect("in-memory SQLite opens");
        migrations()
            .to_latest(&mut conn)
            .expect("migrations apply to an empty database");
        conn
    }

    #[cfg(test)]
    pub fn in_memory() -> Index {
        let mut conn = Connection::open_in_memory().unwrap();
        migrations().to_latest(&mut conn).unwrap();
        Index { conn }
    }

    pub fn nodes(&self) -> rusqlite::Result<Vec<NodeRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, kind, parent_id, project_id, name, rel_path, sort_index, word_count,
                    char_count, created, mtime_ns, size_bytes, content_hash, trashed_at
             FROM nodes ORDER BY rel_path",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(NodeRow {
                id: r.get(0)?,
                kind: Kind::parse(&r.get::<_, String>(1)?),
                parent_id: r.get(2)?,
                project_id: r.get(3)?,
                name: r.get(4)?,
                rel_path: r.get(5)?,
                sort_index: r.get(6)?,
                word_count: r.get(7)?,
                char_count: r.get(8)?,
                created: r.get(9)?,
                mtime_ns: r.get(10)?,
                size_bytes: r.get(11)?,
                content_hash: r.get(12)?,
                trashed_at: r.get(13)?,
            })
        })?;
        rows.collect()
    }

    pub fn node(&self, id: &str) -> rusqlite::Result<Option<NodeRow>> {
        Ok(self.nodes()?.into_iter().find(|n| n.id == id))
    }

    pub fn texts(&self) -> rusqlite::Result<Vec<DocText>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, title, body FROM doc_text ORDER BY id")?;
        let rows = stmt.query_map([], |r| {
            Ok(DocText {
                id: r.get(0)?,
                title: r.get(1)?,
                body: r.get(2)?,
            })
        })?;
        rows.collect()
    }

    pub fn body(&self, id: &str) -> rusqlite::Result<Option<String>> {
        self.conn
            .query_row(
                "SELECT body FROM doc_text WHERE rowid = (SELECT fts_rowid FROM doc_rowid WHERE id = ?1)",
                [id],
                |r| r.get(0),
            )
            .optional()
    }

    /// Replaces every node row, and the text of the given documents. Text for
    /// documents that no longer exist is dropped.
    pub fn sync(&mut self, rows: &[NodeRow], texts: &[DocText]) -> rusqlite::Result<()> {
        let tx = self.conn.transaction()?;
        // Rows go in by path, so a trashed child (under `.wop/`) can come before its parent.
        tx.pragma_update(None, "defer_foreign_keys", "ON")?;
        tx.execute("DELETE FROM nodes", [])?;
        {
            let mut insert = tx.prepare(
                "INSERT INTO nodes (id, kind, parent_id, project_id, name, rel_path, sort_index,
                    word_count, char_count, created, mtime_ns, size_bytes, content_hash, trashed_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            )?;
            for n in rows {
                insert.execute(params![
                    n.id,
                    n.kind.as_str(),
                    n.parent_id,
                    n.project_id,
                    n.name,
                    n.rel_path,
                    n.sort_index,
                    n.word_count,
                    n.char_count,
                    n.created,
                    n.mtime_ns,
                    n.size_bytes,
                    n.content_hash,
                    n.trashed_at,
                ])?;
            }
            let gone: Vec<String> = tx
                .prepare("SELECT id FROM doc_rowid WHERE id NOT IN (SELECT id FROM nodes WHERE kind = 'document')")?
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            for id in gone {
                delete_text(&tx, &id)?;
            }
            for t in texts {
                put_text(&tx, t)?;
            }
        }
        tx.commit()
    }

    /// Updates one document after the app saved it.
    pub fn update_document(&mut self, row: &NodeRow, text: &DocText) -> rusqlite::Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE nodes SET name = ?2, word_count = ?3, char_count = ?4, created = ?5,
                mtime_ns = ?6, size_bytes = ?7, content_hash = ?8 WHERE id = ?1",
            params![
                row.id,
                row.name,
                row.word_count,
                row.char_count,
                row.created,
                row.mtime_ns,
                row.size_bytes,
                row.content_hash
            ],
        )?;
        put_text(&tx, text)?;
        tx.commit()
    }

    /// Full-text search over titles and bodies of documents not in the trash.
    pub fn search(&self, query: &str, limit: u32) -> rusqlite::Result<Vec<SearchHit>> {
        let Some(fts) = fts_query(query) else {
            return Ok(Vec::new());
        };
        let mut stmt = self.conn.prepare(
            "SELECT doc_text.id, doc_text.title, nodes.project_id,
                    snippet(doc_text, 2, char(57344), char(57345), '…', 12)
             FROM doc_text JOIN nodes ON nodes.id = doc_text.id
             WHERE doc_text MATCH ?1 AND nodes.trashed_at IS NULL
             ORDER BY rank LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![fts, limit], |r| {
            Ok(SearchHit {
                id: r.get(0)?,
                title: r.get(1)?,
                project_id: r.get(2)?,
                snippet: r.get(3)?,
            })
        })?;
        rows.collect()
    }

    pub fn set_meta(&self, key: &str, value: &str) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn meta(&self) -> rusqlite::Result<HashMap<String, String>> {
        let mut stmt = self.conn.prepare("SELECT key, value FROM meta")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    }
}

fn delete_text(tx: &rusqlite::Transaction, id: &str) -> rusqlite::Result<()> {
    let rowid: Option<i64> = tx
        .query_row("SELECT fts_rowid FROM doc_rowid WHERE id = ?1", [id], |r| {
            r.get(0)
        })
        .optional()?;
    if let Some(rowid) = rowid {
        tx.execute("DELETE FROM doc_text WHERE rowid = ?1", [rowid])?;
        tx.execute("DELETE FROM doc_rowid WHERE id = ?1", [id])?;
    }
    Ok(())
}

fn put_text(tx: &rusqlite::Transaction, t: &DocText) -> rusqlite::Result<()> {
    delete_text(tx, &t.id)?;
    tx.execute(
        "INSERT INTO doc_text (id, title, body) VALUES (?1, ?2, ?3)",
        params![t.id, t.title, t.body],
    )?;
    tx.execute(
        "INSERT INTO doc_rowid (id, fts_rowid) VALUES (?1, ?2)",
        params![t.id, tx.last_insert_rowid()],
    )?;
    Ok(())
}

/// Each word of the query as a quoted prefix term, so user input can't be FTS syntax.
fn fts_query(query: &str) -> Option<String> {
    let terms: Vec<String> = query
        .split_whitespace()
        .map(|w| format!("\"{}\"*", w.replace('"', "\"\"")))
        .collect();
    (!terms.is_empty()).then(|| terms.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(id: &str, rel: &str) -> NodeRow {
        NodeRow {
            id: id.into(),
            kind: Kind::Document,
            parent_id: None,
            project_id: "p".into(),
            name: id.into(),
            rel_path: rel.into(),
            sort_index: 0,
            word_count: Some(1),
            char_count: Some(1),
            created: None,
            mtime_ns: 1,
            size_bytes: 1,
            content_hash: Some("h".into()),
            trashed_at: None,
        }
    }

    fn text(id: &str, body: &str) -> DocText {
        DocText {
            id: id.into(),
            title: format!("Title {id}"),
            body: body.into(),
        }
    }

    #[test]
    fn sync_replaces_rows_and_drops_text_of_removed_documents() {
        let mut ix = Index::in_memory();
        ix.sync(
            &[doc("a", "a.md"), doc("b", "b.md")],
            &[text("a", "x"), text("b", "y")],
        )
        .unwrap();
        ix.sync(&[doc("b", "b.md")], &[]).unwrap();
        assert_eq!(ix.nodes().unwrap(), vec![doc("b", "b.md")]);
        assert_eq!(ix.texts().unwrap(), vec![text("b", "y")]);
    }

    #[test]
    fn search_finds_prefixes_and_ignores_trash_and_syntax() {
        let mut ix = Index::in_memory();
        let mut trashed = doc("t", "t.md");
        trashed.trashed_at = Some("2026-11-27T00:00:00Z".into());
        ix.sync(
            &[doc("a", "a.md"), trashed],
            &[
                text("a", "The café walking essay"),
                text("t", "walking in the trash"),
            ],
        )
        .unwrap();
        let hits = ix.search("walk cafe", 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, "a");
        assert_eq!(hits[0].project_id, "p");
        let marked = format!("{MATCH_START}walking{MATCH_END}");
        assert!(hits[0].snippet.contains(&marked), "{}", hits[0].snippet);
        assert!(ix.search("\"unbalanced AND (", 10).is_ok());
        assert!(ix.search("   ", 10).unwrap().is_empty());
    }

    #[test]
    fn a_corrupt_index_is_replaced() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(".wop")).unwrap();
        std::fs::write(path(dir.path()), b"not a database at all, just junk bytes").unwrap();
        let (ix, fresh) = Index::open(dir.path()).unwrap();
        assert_eq!(fresh, Fresh::Corrupt);
        assert!(ix.nodes().unwrap().is_empty());
    }

    #[test]
    fn a_newer_index_is_replaced() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(".wop")).unwrap();
        {
            let (ix, fresh) = Index::open(dir.path()).unwrap();
            assert_eq!(fresh, Fresh::Missing);
            ix.conn.pragma_update(None, "user_version", 99).unwrap();
        }
        let (_, fresh) = Index::open(dir.path()).unwrap();
        assert_eq!(fresh, Fresh::NewerSchema);
        let (_, fresh) = Index::open(dir.path()).unwrap();
        assert_eq!(fresh, Fresh::Existing);
    }
}
