//! Version history operations on an open library (Phase 3 spec §2).

use super::ast::{DocBody, Document, Meta};
use super::history::{self, Entry, INTERVAL, Reason};
use super::service::{DocLoad, Library, State, TreeNode, load};
use super::tree::Place;
use super::{serialize, wordcount};
use crate::error::{AppError, AppResult, ErrorCode};
use chrono::{DateTime, Utc};
use serde::Serialize;

/// One version, for the history panel's preview and diff.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Version {
    pub entry: Entry,
    #[serde(flatten)]
    pub load: DocLoad,
    pub markdown: String,
    /// Plain text, for the word diff.
    pub text: String,
}

/// A list entry with the words added and removed since the entry before it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Listed {
    #[serde(flatten)]
    pub entry: Entry,
    pub added: Option<u32>,
    pub removed: Option<u32>,
}

/// Words added and removed between two Markdown texts, as bags of words.
pub fn word_change(old: &str, new: &str) -> (u32, u32) {
    use unicode_segmentation::UnicodeSegmentation;
    let bag = |md: &str| {
        let body = &md[super::frontmatter::split(md).body_start..];
        let mut m: std::collections::HashMap<String, i64> = Default::default();
        for w in body.unicode_words() {
            *m.entry(w.to_lowercase()).or_default() += 1;
        }
        m
    };
    let (a, b) = (bag(old), bag(new));
    let mut added = 0;
    let mut removed = 0;
    for (w, n) in &b {
        added += (n - a.get(w).copied().unwrap_or(0)).max(0);
    }
    for (w, n) in &a {
        removed += (n - b.get(w).copied().unwrap_or(0)).max(0);
    }
    (added as u32, removed as u32)
}

fn no_version() -> AppError {
    AppError::new(ErrorCode::DocNotFound, "That version no longer exists.")
}

/// Plain text of a document, as the word diff compares it.
pub fn plain_text(meta: Meta, ast: DocBody) -> String {
    wordcount::plain_text(&Document {
        meta,
        blocks: ast.blocks,
        footnotes: ast.footnotes,
    })
}

impl Library {
    /// Rebuilds the history table from the files and applies retention to every
    /// document. Runs on startup (spec §2.1, §2.3).
    pub fn history_sync(&self, now: DateTime<Utc>) -> AppResult<usize> {
        let entries = history::scan_all(&self.root);
        let mut pruned = 0;
        let mut kept = Vec::with_capacity(entries.len());
        let mut by_doc: std::collections::BTreeMap<&str, Vec<&Entry>> = Default::default();
        for e in &entries {
            by_doc.entry(e.doc_id.as_str()).or_default().push(e);
        }
        for list in by_doc.values() {
            let owned: Vec<Entry> = list.iter().map(|e| (*e).clone()).collect();
            let gone = history::to_prune(&owned, now, &chrono::Local);
            for e in &gone {
                history::delete(&self.root, e)?;
            }
            pruned += gone.len();
            kept.extend(owned.into_iter().filter(|e| !gone.contains(e)));
        }
        self.lock()?.index.history_replace(&kept)?;
        Ok(pruned)
    }

    pub fn history_list(&self, doc_id: &str) -> AppResult<Vec<Entry>> {
        Ok(self.lock()?.index.history_list(doc_id)?)
    }

    /// The history panel's list, newest first, with the change from each
    /// entry's predecessor.
    pub fn history_listed(&self, doc_id: &str) -> AppResult<Vec<Listed>> {
        let entries = self.history_list(doc_id)?;
        let texts: Vec<Option<String>> = entries
            .iter()
            .map(|e| history::read(&self.root, e).ok())
            .collect();
        Ok(entries
            .iter()
            .enumerate()
            .map(|(i, e)| {
                let change = match (
                    texts.get(i).cloned().flatten(),
                    texts.get(i + 1).cloned().flatten(),
                ) {
                    (Some(new), Some(old)) => Some(word_change(&old, &new)),
                    _ => None,
                };
                Listed {
                    entry: e.clone(),
                    added: change.map(|c| c.0),
                    removed: change.map(|c| c.1),
                }
            })
            .collect())
    }

    fn history_entry(&self, st: &State, doc_id: &str, taken_at: &str) -> AppResult<Entry> {
        st.index
            .history_list(doc_id)?
            .into_iter()
            .find(|e| e.taken_at == taken_at)
            .ok_or_else(no_version)
    }

    pub fn history_version(&self, doc_id: &str, taken_at: &str) -> AppResult<Version> {
        let entry = self.history_entry(&*self.lock()?, doc_id, taken_at)?;
        let markdown = history::read(&self.root, &entry).map_err(|e| {
            tracing::warn!(error = %e, "couldn't read a history snapshot");
            no_version()
        })?;
        let load = load(&markdown);
        let text = plain_text(load.meta.clone(), load.ast.clone());
        Ok(Version {
            entry,
            load,
            markdown,
            text,
        })
    }

    /// Takes a snapshot of a document: of `content` if given (the editor's
    /// version that's about to be discarded), else of the file on disk.
    /// Except for `manual`, nothing is taken if it matches the latest snapshot.
    pub fn history_take(
        &self,
        doc_id: &str,
        reason: Reason,
        name: Option<String>,
        content: Option<(Meta, DocBody)>,
        now: DateTime<Utc>,
    ) -> AppResult<Option<Entry>> {
        let st = self.lock()?;
        let row = Self::document(&st, doc_id)?;
        let markdown = match content {
            Some((meta, ast)) => serialize::serialize(&Document {
                meta: Meta {
                    id: Some(doc_id.to_string()),
                    ..meta
                },
                blocks: ast.blocks,
                footnotes: ast.footnotes,
            }),
            None => self.read(&row)?,
        };
        if reason != Reason::Manual && self.matches_latest(&st, doc_id, &markdown)? {
            return Ok(None);
        }
        let entry = self.snapshot(&st, doc_id, &markdown, reason, name, now)?;
        Ok(Some(entry))
    }

    fn matches_latest(&self, st: &State, doc_id: &str, markdown: &str) -> AppResult<bool> {
        Ok(match st.index.history_latest(doc_id)? {
            Some(e) => history::read(&self.root, &e).ok().as_deref() == Some(markdown),
            None => false,
        })
    }

    /// Writes a snapshot, indexes it and prunes the document's history.
    fn snapshot(
        &self,
        st: &State,
        doc_id: &str,
        markdown: &str,
        reason: Reason,
        name: Option<String>,
        now: DateTime<Utc>,
    ) -> AppResult<Entry> {
        let entry = history::write(&self.root, doc_id, markdown, reason, name, now)?;
        st.index.history_insert(&entry)?;
        let all = st.index.history_list(doc_id)?;
        for e in history::to_prune(&all, now, &chrono::Local) {
            history::delete(&self.root, &e)?;
            st.index.history_remove(&e)?;
        }
        Ok(entry)
    }

    /// Before the first write of a document with no history, keep what was on
    /// disk, so an imported or outside-edited file's original isn't lost.
    pub(super) fn history_before_save(
        &self,
        st: &State,
        doc_id: &str,
        current: &str,
        now: DateTime<Utc>,
    ) {
        let result = (|| -> AppResult<()> {
            if st.index.history_latest(doc_id)?.is_none() {
                self.snapshot(st, doc_id, current, Reason::Interval, None, now)?;
            }
            Ok(())
        })();
        if let Err(e) = result {
            tracing::warn!(error = %e, "couldn't take a history snapshot");
        }
    }

    /// The `interval` trigger, after a save (spec §2.2). A failure is logged,
    /// never turned into a failed save.
    pub(super) fn history_after_save(
        &self,
        st: &State,
        doc_id: &str,
        written: &str,
        now: DateTime<Utc>,
    ) {
        let result = (|| -> AppResult<()> {
            let due = st
                .index
                .history_latest(doc_id)?
                .and_then(|e| e.time())
                .is_none_or(|t| now - t >= INTERVAL);
            if due && !self.matches_latest(st, doc_id, written)? {
                self.snapshot(st, doc_id, written, Reason::Interval, None, now)?;
            }
            Ok(())
        })();
        if let Err(e) = result {
            tracing::warn!(error = %e, "couldn't take a history snapshot");
        }
    }

    /// "Restore as new document": next to the original, as
    /// "Title (version 2026-11-20 14:05)" (spec §2.4).
    pub fn history_restore_as_new(&self, doc_id: &str, taken_at: &str) -> AppResult<TreeNode> {
        let version = self.history_version(doc_id, taken_at)?;
        let when = version
            .entry
            .time()
            .map(|t| {
                t.with_timezone(&chrono::Local)
                    .format("%Y-%m-%d %H:%M")
                    .to_string()
            })
            .unwrap_or_default();
        let base = version
            .load
            .meta
            .title
            .clone()
            .or_else(|| {
                self.lock()
                    .ok()
                    .and_then(|st| st.index.node(doc_id).ok().flatten())
                    .map(|n| n.name)
            })
            .unwrap_or_else(|| "Untitled".into());
        let title = format!("{base} (version {when})");
        let node = self.doc_insert(Place::After(doc_id), &title, &version.markdown, None)?;
        // The copy starts its own history from the version it came from.
        history::merge_from(&self.root, doc_id, &self.root, &node.id).ok();
        let st = self.lock()?;
        let copied: Vec<Entry> = history::scan_doc(&self.root, &node.id)
            .into_iter()
            .filter(|e| e.time() <= version.entry.time())
            .collect();
        for e in history::scan_doc(&self.root, &node.id) {
            if !copied.contains(&e) {
                history::delete(&self.root, &e)?;
            }
        }
        for e in &copied {
            st.index.history_insert(e)?;
        }
        Ok(node)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::ast::{Block, Inline, Paragraph};
    use crate::storage::scan::UNSORTED_ID;
    use crate::storage::service::NewDocDefaults;
    use chrono::Duration;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::Arc;

    struct Fixture {
        _dir: tempfile::TempDir,
        root: PathBuf,
        lib: Arc<Library>,
    }

    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        crate::library::create(&root).unwrap();
        let lib = Library::open(&root, "device-1", Arc::new(|_| {})).unwrap();
        Fixture {
            _dir: dir,
            root,
            lib,
        }
    }

    fn body(text: &str) -> DocBody {
        DocBody {
            blocks: vec![Block::Paragraph(Paragraph {
                inlines: vec![Inline::plain(text)],
            })],
            footnotes: vec![],
        }
    }

    fn new_doc(f: &Fixture) -> String {
        f.lib
            .doc_create(
                UNSORTED_ID,
                "Essay",
                &NewDocDefaults {
                    font: "literata".into(),
                    size: 18,
                },
            )
            .unwrap()
            .id
    }

    fn save(f: &Fixture, id: &str, text: &str, now: DateTime<Utc>) {
        let loaded = f.lib.doc_load(id).unwrap();
        f.lib
            .doc_save_at(id, loaded.meta, body(text), &loaded.hash, true, now)
            .unwrap();
    }

    fn t0() -> DateTime<Utc> {
        Utc::now()
    }

    #[test]
    fn word_change_counts_words_in_and_out() {
        let old = "---\nid: x\n---\n\nThe quick brown fox\n";
        let new = "---\nid: y\n---\n\nThe slow brown fox jumps\n";
        assert_eq!(word_change(old, new), (2, 1));
    }

    #[test]
    fn listed_entries_carry_the_change_from_the_one_before() {
        let f = fixture();
        let id = new_doc(&f);
        let now = t0();
        f.lib
            .history_take(&id, Reason::Manual, None, None, now)
            .unwrap();
        save(&f, &id, "Two words", now);
        f.lib
            .history_take(&id, Reason::Manual, None, None, now)
            .unwrap();
        let list = f.lib.history_listed(&id).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!((list[0].added, list[0].removed), (Some(2), Some(0)));
        assert_eq!(list[1].added, None);
    }

    #[test]
    fn the_first_save_keeps_the_original_and_later_saves_wait_ten_minutes() {
        let f = fixture();
        let id = new_doc(&f);
        let now = t0();
        save(&f, &id, "One", now);
        let list = f.lib.history_list(&id).unwrap();
        assert_eq!(list.len(), 1, "the empty original");
        save(&f, &id, "One two", now + Duration::minutes(5));
        assert_eq!(f.lib.history_list(&id).unwrap().len(), 1);
        save(&f, &id, "One two three", now + Duration::minutes(11));
        let list = f.lib.history_list(&id).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].reason, Reason::Interval);
        assert_eq!(list[0].word_count, 3);
    }

    #[test]
    fn close_snapshots_only_when_the_content_changed() {
        let f = fixture();
        let id = new_doc(&f);
        let now = t0();
        assert!(
            f.lib
                .history_take(&id, Reason::Close, None, None, now)
                .unwrap()
                .is_some()
        );
        assert!(
            f.lib
                .history_take(&id, Reason::Close, None, None, now)
                .unwrap()
                .is_none()
        );
        save(&f, &id, "Changed", now);
        // The save took no snapshot (one already existed, minutes ago is not 10).
        assert!(
            f.lib
                .history_take(&id, Reason::Close, None, None, now)
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn manual_snapshots_are_always_taken_and_keep_their_name() {
        let f = fixture();
        let id = new_doc(&f);
        let now = t0();
        f.lib
            .history_take(&id, Reason::Close, None, None, now)
            .unwrap();
        let e = f
            .lib
            .history_take(
                &id,
                Reason::Manual,
                Some("Before the cut".into()),
                None,
                now,
            )
            .unwrap()
            .unwrap();
        assert_eq!(e.name.as_deref(), Some("Before the cut"));
        assert_eq!(f.lib.history_list(&id).unwrap().len(), 2);
    }

    #[test]
    fn before_reload_saves_the_editor_content_not_the_disk() {
        let f = fixture();
        let id = new_doc(&f);
        let meta = f.lib.doc_load(&id).unwrap().meta;
        let e = f
            .lib
            .history_take(
                &id,
                Reason::BeforeReload,
                None,
                Some((meta, body("Mine only"))),
                t0(),
            )
            .unwrap()
            .unwrap();
        let v = f.lib.history_version(&id, &e.taken_at).unwrap();
        assert!(v.markdown.ends_with("Mine only\n"), "{}", v.markdown);
        assert_eq!(v.text.trim(), "Mine only");
        assert_eq!(v.load.word_count, 2);
    }

    #[test]
    fn deleting_the_index_keeps_every_entry_with_names_and_reasons() {
        let f = fixture();
        let id = new_doc(&f);
        let now = t0();
        f.lib
            .history_take(&id, Reason::Close, None, None, now)
            .unwrap();
        save(&f, &id, "Later", now);
        f.lib
            .history_take(&id, Reason::Manual, Some("Named".into()), None, now)
            .unwrap();
        let before = f.lib.history_list(&id).unwrap();
        drop(f.lib);
        fs::remove_file(crate::storage::index::path(&f.root)).unwrap();
        let lib = Library::open(&f.root, "device-1", Arc::new(|_| {})).unwrap();
        lib.rebuild().unwrap();
        lib.history_sync(now).unwrap();
        assert_eq!(lib.history_list(&id).unwrap(), before);
    }

    #[test]
    fn restore_as_new_creates_a_titled_copy_next_to_the_original() {
        let f = fixture();
        let id = new_doc(&f);
        let now = t0();
        save(&f, &id, "Old words", now);
        let e = f
            .lib
            .history_take(&id, Reason::Manual, None, None, now)
            .unwrap()
            .unwrap();
        save(&f, &id, "New words", now + Duration::minutes(1));
        let node = f.lib.history_restore_as_new(&id, &e.taken_at).unwrap();
        assert_ne!(node.id, id);
        assert!(node.name.starts_with("Essay (version "), "{}", node.name);
        let loaded = f.lib.doc_load(&node.id).unwrap();
        assert_eq!(plain_text(loaded.meta, loaded.ast).trim(), "Old words");
        assert!(!f.lib.history_list(&node.id).unwrap().is_empty());
    }

    #[test]
    fn history_survives_trash_and_goes_when_the_entry_is_purged() {
        let f = fixture();
        let id = new_doc(&f);
        f.lib
            .history_take(&id, Reason::Manual, None, None, t0())
            .unwrap();
        f.lib.node_trash(&id, Utc::now()).unwrap();
        assert!(history::doc_dir(&f.root, &id).exists());
        f.lib.trash_restore(&id).unwrap();
        assert_eq!(f.lib.history_list(&id).unwrap().len(), 1);
        f.lib.node_trash(&id, Utc::now()).unwrap();
        f.lib.trash_delete(&id).unwrap();
        assert!(!history::doc_dir(&f.root, &id).exists());
        assert!(f.lib.history_list(&id).unwrap().is_empty());
    }
}
