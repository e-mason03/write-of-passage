//! An open library: the index, scans, and document load, save and create
//! (Phase 1 spec §7, §9).

use super::ast::{DocBody, Document, Meta};
use super::hooks::{Activity, ActivitySink, Source};
use super::index::{DocText, Fresh, Index, Kind, NodeRow, SearchHit};
use super::scan::{self, FolderFile, ProjectFile, UNSORTED_ID};
use super::{names, parse, safe_write, serialize, wordcount};
use crate::error::{AppError, AppResult, ErrorCode};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Something the UI should hear about (spec §9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryEvent {
    Changed { node_ids: Vec<String> },
    ChangedOnDisk { id: String, hash: String },
    Removed { id: String },
    WatchPolling,
}

impl LibraryEvent {
    pub fn name(&self) -> &'static str {
        match self {
            LibraryEvent::Changed { .. } => "library://changed",
            LibraryEvent::ChangedOnDisk { .. } => "doc://changed-on-disk",
            LibraryEvent::Removed { .. } => "doc://removed",
            LibraryEvent::WatchPolling => "library://watch-polling",
        }
    }

    pub fn payload(&self) -> serde_json::Value {
        match self {
            LibraryEvent::Changed { node_ids } => serde_json::json!({ "node_ids": node_ids }),
            LibraryEvent::ChangedOnDisk { id, hash } => {
                serde_json::json!({ "id": id, "hash": hash })
            }
            LibraryEvent::Removed { id } => serde_json::json!({ "id": id }),
            LibraryEvent::WatchPolling => serde_json::json!({}),
        }
    }
}

pub type EventSink = Arc<dyn Fn(LibraryEvent) + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TreeNode {
    pub id: String,
    pub kind: Kind,
    pub name: String,
    /// For a project or folder, the sum over its subtree.
    pub word_count: u32,
    /// Last modified, in ms since the epoch. For a project or folder, the latest in its subtree.
    pub modified: i64,
    /// For a project or folder: the document whose count stands for it, if one was chosen.
    pub count_doc: Option<String>,
    pub children: Vec<TreeNode>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DocLoad {
    pub meta: Meta,
    pub ast: DocBody,
    pub hash: String,
    pub word_count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DocSaved {
    pub hash: String,
    pub word_count: u32,
    pub written: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Rebuilt {
    pub documents: usize,
    pub ms: u64,
}

/// Defaults for new documents, from the settings.
#[derive(Debug, Clone)]
pub struct NewDocDefaults {
    pub font: String,
    pub size: u32,
}

pub(super) struct State {
    pub(super) index: Index,
    /// Hashes of files the app wrote, by path, so the watcher doesn't report them.
    pub(super) own_writes: HashMap<String, String>,
    /// What the next scan's content changes count as; a restore in place sets
    /// `Editor` for its rescan (Phase 4 §2.2). `None` records nothing: a
    /// library's first scan sets a baseline, so edits made while it was closed
    /// aren't writing.
    pub(super) scan_source: Option<Source>,
}

pub struct Library {
    pub(super) root: PathBuf,
    device_id: String,
    state: Mutex<State>,
    pub(super) events: EventSink,
    activity: Mutex<Option<ActivitySink>>,
    fresh: Fresh,
}

pub const TEMP_MAX_AGE: Duration = Duration::from_secs(60);

fn not_found() -> AppError {
    AppError::new(ErrorCode::DocNotFound, "This document no longer exists.")
}

impl Library {
    /// Opens the index. Call `refresh` (in the background) to bring it up to date.
    pub fn open(root: &Path, device_id: &str, events: EventSink) -> AppResult<Arc<Library>> {
        match super::remove_stale_temp_files(root, TEMP_MAX_AGE) {
            Ok(0) => {}
            Ok(n) => tracing::info!(count = n, "removed leftover temporary files"),
            Err(e) => tracing::warn!(error = %e, "couldn't look for leftover temporary files"),
        }
        let (index, fresh) = Index::open(root)?;
        Ok(Arc::new(Library {
            root: root.to_path_buf(),
            device_id: device_id.to_string(),
            state: Mutex::new(State {
                index,
                own_writes: HashMap::new(),
                scan_source: None,
            }),
            events,
            activity: Mutex::new(None),
            fresh,
        }))
    }

    /// Where writing activity goes (goals), if anywhere.
    pub fn set_activity_sink(&self, sink: Option<ActivitySink>) {
        if let Ok(mut a) = self.activity.lock() {
            *a = sink;
        }
    }

    fn activity(&self, a: &Activity) {
        let sink = self.activity.lock().ok().and_then(|s| s.clone());
        if let Some(sink) = sink {
            sink(a);
        }
    }

    pub fn notify(&self, event: LibraryEvent) {
        (self.events)(event);
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Why the index started empty, if it did.
    pub fn fresh(&self) -> Fresh {
        self.fresh
    }

    pub(super) fn lock(&self) -> AppResult<MutexGuard<'_, State>> {
        self.state
            .lock()
            .map_err(|_| AppError::new(ErrorCode::Internal, "Internal state is unavailable."))
    }

    /// Fast scan: re-reads only files whose size or modified time changed (spec §7.5).
    pub fn refresh(&self) -> AppResult<()> {
        let mut st = self.lock()?;
        let events = self.scan_into(&mut st, true)?;
        drop(st);
        events.into_iter().for_each(|e| (self.events)(e));
        Ok(())
    }

    /// Full rebuild: every file is parsed again.
    pub fn rebuild(&self) -> AppResult<Rebuilt> {
        let start = Instant::now();
        let mut st = self.lock()?;
        let events = self.scan_into(&mut st, false)?;
        let documents = st
            .index
            .nodes()?
            .iter()
            .filter(|n| n.kind == Kind::Document)
            .count();
        st.index
            .set_meta("built_at", &chrono::Utc::now().to_rfc3339())?;
        drop(st);
        self.history_sync(chrono::Utc::now())?;
        events.into_iter().for_each(|e| (self.events)(e));
        Ok(Rebuilt {
            documents,
            ms: start.elapsed().as_millis() as u64,
        })
    }

    pub(super) fn scan_into(&self, st: &mut State, reuse: bool) -> AppResult<Vec<LibraryEvent>> {
        // Reset first, so a failed scan doesn't leave `Editor` for the next one.
        let source = st.scan_source.replace(Source::External);
        let scanned = (|| -> AppResult<_> {
            let before = st.index.nodes()?;
            // Only for the library a test names: tests run side by side.
            #[cfg(feature = "failpoints")]
            if fail::eval("storage::scan", |arg| {
                arg == Some(self.root.display().to_string())
            }) == Some(true)
            {
                return Err(AppError::new(ErrorCode::Internal, "failpoint"));
            }
            // Files the scan rewrote to add an id are indexed with their new
            // hash, so the rescan their write triggers finds nothing new.
            let result = scan::scan(&self.root, &before, reuse)?;
            Ok((before, result))
        })();
        let (before, result) = match scanned {
            Ok(v) => v,
            Err(e) => {
                // A baseline waits for a scan that works.
                if source.is_none() {
                    st.scan_source = None;
                }
                return Err(e);
            }
        };
        let old: HashMap<&str, &NodeRow> = before.iter().map(|n| (n.id.as_str(), n)).collect();
        let new_ids: HashSet<&str> = result.rows.iter().map(|n| n.id.as_str()).collect();
        let texts: HashMap<&str, &DocText> =
            result.texts.iter().map(|t| (t.id.as_str(), t)).collect();

        let mut events = Vec::new();
        let mut changed = Vec::new();
        for row in &result.rows {
            let Some(prev) = old.get(row.id.as_str()) else {
                changed.push(row.id.clone());
                continue;
            };
            if *prev != row {
                changed.push(row.id.clone());
            }
            if row.kind != Kind::Document || prev.content_hash == row.content_hash {
                continue;
            }
            let hash = row.content_hash.clone().unwrap_or_default();
            if st.own_writes.get(&row.rel_path) == Some(&hash) {
                st.own_writes.remove(&row.rel_path);
                continue;
            }
            if let (Some(text), Some(source)) = (texts.get(row.id.as_str()), source) {
                let old_text = st.index.body(&row.id)?.unwrap_or_default();
                self.activity(&Activity {
                    doc_id: &row.id,
                    project_id: &row.project_id,
                    old_text: &old_text,
                    new_text: &text.body,
                    source,
                });
            }
            events.push(LibraryEvent::ChangedOnDisk {
                id: row.id.clone(),
                hash,
            });
        }
        for prev in &before {
            if !new_ids.contains(prev.id.as_str()) {
                changed.push(prev.id.clone());
                if prev.kind == Kind::Document {
                    events.push(LibraryEvent::Removed {
                        id: prev.id.clone(),
                    });
                }
            }
        }
        st.index.sync(&result.rows, &result.texts)?;
        if !changed.is_empty() {
            events.insert(0, LibraryEvent::Changed { node_ids: changed });
        }
        Ok(events)
    }

    pub fn tree(&self) -> AppResult<Vec<TreeNode>> {
        let rows = self.lock()?.index.nodes()?;
        let mut tree = build_tree(&rows);
        let paths: HashMap<&str, &str> = rows
            .iter()
            .filter(|r| r.kind != Kind::Document)
            .map(|r| (r.id.as_str(), r.rel_path.as_str()))
            .collect();
        fn fill(nodes: &mut [TreeNode], root: &Path, paths: &HashMap<&str, &str>) {
            for n in nodes {
                if n.kind == Kind::Document {
                    continue;
                }
                if let Some(rel) = paths.get(n.id.as_str()) {
                    n.count_doc = super::tree::count_doc(&root.join(rel), n.kind);
                }
                fill(&mut n.children, root, paths);
            }
        }
        fill(&mut tree, &self.root, &paths);
        Ok(tree)
    }

    pub fn search(&self, query: &str, limit: u32) -> AppResult<Vec<SearchHit>> {
        Ok(self.lock()?.index.search(query, limit.clamp(1, 200))?)
    }

    pub(super) fn document(st: &State, id: &str) -> AppResult<NodeRow> {
        st.index
            .node(id)?
            .filter(|n| n.kind == Kind::Document)
            .ok_or_else(not_found)
    }

    pub(super) fn read(&self, row: &NodeRow) -> AppResult<String> {
        let bytes = std::fs::read(self.root.join(&row.rel_path)).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                not_found()
            } else {
                e.into()
            }
        })?;
        String::from_utf8(bytes)
            .map_err(|_| AppError::new(ErrorCode::Io, "This document isn't valid UTF-8 text."))
    }

    pub fn doc_load(&self, id: &str) -> AppResult<DocLoad> {
        let st = self.lock()?;
        let row = Self::document(&st, id)?;
        drop(st);
        let source = self.read(&row)?;
        Ok(load(&source))
    }

    /// Saves a document unless nothing changed (spec §9).
    pub fn doc_save(
        &self,
        id: &str,
        meta: Meta,
        ast: DocBody,
        base_hash: &str,
        dirty: bool,
    ) -> AppResult<DocSaved> {
        self.doc_save_at(id, meta, ast, base_hash, dirty, chrono::Utc::now())
    }

    /// `doc_save` with the clock injected, for the history triggers.
    pub fn doc_save_at(
        &self,
        id: &str,
        meta: Meta,
        ast: DocBody,
        base_hash: &str,
        dirty: bool,
        now: chrono::DateTime<chrono::Utc>,
    ) -> AppResult<DocSaved> {
        let mut st = self.lock()?;
        let row = Self::document(&st, id)?;
        if !dirty {
            return Ok(DocSaved {
                hash: row.content_hash.unwrap_or_default(),
                word_count: row.word_count.unwrap_or(0),
                written: false,
            });
        }
        let current = self.read(&row)?;
        let mut doc = Document {
            meta: Meta {
                id: Some(id.to_string()),
                ..meta
            },
            blocks: ast.blocks,
            footnotes: ast.footnotes,
        };
        let counts = wordcount::count_document(&doc);
        if serialize::serialize(&doc) == current {
            return Ok(DocSaved {
                hash: scan::hash(current.as_bytes()),
                word_count: counts.words,
                written: false,
            });
        }
        if scan::hash(current.as_bytes()) != base_hash {
            let disk = serde_json::to_value(load(&current)).unwrap_or_default();
            return Err(AppError::new(
                ErrorCode::DocConflict,
                "This document changed on disk since it was opened.",
            )
            .with_detail(disk));
        }
        doc.meta.last_device = Some(self.device_id.clone());
        let out = serialize::serialize(&doc);
        let hash = scan::hash(out.as_bytes());
        let path = self.root.join(&row.rel_path);
        self.history_before_save(&st, id, &current, now);
        st.own_writes.insert(row.rel_path.clone(), hash.clone());
        safe_write(&path, out.as_bytes())?;
        self.history_after_save(&st, id, &out, now);

        let fs_meta = std::fs::metadata(&path)?;
        let name = doc.meta.title.clone().unwrap_or_else(|| scan::stem(&path));
        let new_text = wordcount::plain_text(&doc);
        let old_text = st.index.body(id)?.unwrap_or_default();
        let updated = NodeRow {
            name: name.clone(),
            word_count: Some(counts.words),
            char_count: Some(counts.chars),
            created: doc.meta.created.clone(),
            mtime_ns: {
                use std::os::unix::fs::MetadataExt;
                fs_meta.mtime() * 1_000_000_000 + fs_meta.mtime_nsec()
            },
            size_bytes: fs_meta.len() as i64,
            content_hash: Some(hash.clone()),
            ..row
        };
        st.index.update_document(
            &updated,
            &DocText {
                id: id.to_string(),
                title: name,
                body: new_text.clone(),
            },
        )?;
        drop(st);
        self.activity(&Activity {
            doc_id: id,
            project_id: &updated.project_id,
            old_text: &old_text,
            new_text: &new_text,
            source: Source::Editor,
        });
        (self.events)(LibraryEvent::Changed {
            node_ids: vec![id.to_string()],
        });
        Ok(DocSaved {
            hash,
            word_count: counts.words,
            written: true,
        })
    }

    /// Creates an empty document at the end of its parent (spec §9).
    pub fn doc_create(
        &self,
        parent_id: &str,
        title: &str,
        defaults: &NewDocDefaults,
    ) -> AppResult<TreeNode> {
        let mut st = self.lock()?;
        let parent = if parent_id == UNSORTED_ID {
            None
        } else {
            Some(
                st.index
                    .node(parent_id)?
                    .filter(|n| n.kind != Kind::Document && n.trashed_at.is_none())
                    .ok_or_else(|| {
                        AppError::new(ErrorCode::DocNotFound, "That folder no longer exists.")
                    })?,
            )
        };
        let dir = parent
            .as_ref()
            .map_or_else(|| self.root.clone(), |p| self.root.join(&p.rel_path));
        let base = names::sanitize(title).ok_or_else(|| {
            AppError::new(
                ErrorCode::NameInvalid,
                "That name can't be used for a file.",
            )
        })?;
        let file = names::unique_name(&dir, &base, ".md");
        let id = uuid::Uuid::new_v4().to_string();
        let doc = Document {
            meta: Meta {
                id: Some(id.clone()),
                title: Some(title.trim().to_string()),
                font: Some(defaults.font.clone()),
                size: Some(defaults.size),
                created: Some(
                    chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false),
                ),
                last_device: Some(self.device_id.clone()),
                extra: Vec::new(),
            },
            ..Default::default()
        };
        let out = serialize::serialize(&doc);
        let path = dir.join(&file);
        let rel = path
            .strip_prefix(&self.root)
            .unwrap_or(&path)
            .to_string_lossy()
            .into_owned();
        st.own_writes.insert(rel, scan::hash(out.as_bytes()));
        safe_write(&path, out.as_bytes())?;
        if let Some(p) = &parent {
            append_to_order(&dir, p.kind, &id)?;
        }
        let events = self.scan_into(&mut st, true)?;
        let rows = st.index.nodes()?;
        drop(st);
        events.into_iter().for_each(|e| (self.events)(e));
        find(&build_tree(&rows), &id).ok_or_else(not_found)
    }

    /// The index's contents, for tests that compare two builds.
    #[cfg(test)]
    pub fn dump(&self) -> (Vec<NodeRow>, Vec<DocText>) {
        let st = self.lock().unwrap();
        (st.index.nodes().unwrap(), st.index.texts().unwrap())
    }
}

pub(super) fn load(source: &str) -> DocLoad {
    let doc = parse::parse(source);
    let word_count = wordcount::count_document(&doc).words;
    DocLoad {
        hash: scan::hash(source.as_bytes()),
        word_count,
        ast: DocBody {
            blocks: doc.blocks,
            footnotes: doc.footnotes,
        },
        meta: doc.meta,
    }
}

fn append_to_order(dir: &Path, kind: Kind, id: &str) -> AppResult<()> {
    let write = |path: &Path, value: serde_json::Value| -> AppResult<()> {
        let mut bytes = serde_json::to_vec_pretty(&value).expect("json always serializes");
        bytes.push(b'\n');
        Ok(safe_write(path, &bytes)?)
    };
    if kind == Kind::Project {
        let path = dir.join(scan::PROJECT_FILE);
        let mut p: ProjectFile =
            serde_json::from_slice(&std::fs::read(&path)?).map_err(std::io::Error::other)?;
        p.order.push(id.to_string());
        write(&path, serde_json::to_value(p).expect("serializes"))
    } else {
        let path = dir.join(scan::FOLDER_FILE);
        let mut f: FolderFile =
            serde_json::from_slice(&std::fs::read(&path)?).map_err(std::io::Error::other)?;
        f.order.push(id.to_string());
        write(&path, serde_json::to_value(f).expect("serializes"))
    }
}

/// Nested tree of nodes not in the trash, in sort order.
pub fn build_tree(rows: &[NodeRow]) -> Vec<TreeNode> {
    let live: Vec<&NodeRow> = rows.iter().filter(|n| n.trashed_at.is_none()).collect();
    let mut kids: HashMap<Option<&str>, Vec<&NodeRow>> = HashMap::new();
    for n in &live {
        kids.entry(n.parent_id.as_deref()).or_default().push(n);
    }
    for list in kids.values_mut() {
        list.sort_by(|a, b| (a.sort_index, &a.name).cmp(&(b.sort_index, &b.name)));
    }
    fn build(n: &NodeRow, kids: &HashMap<Option<&str>, Vec<&NodeRow>>) -> TreeNode {
        let children: Vec<TreeNode> = kids
            .get(&Some(n.id.as_str()))
            .map(|v| v.iter().map(|c| build(c, kids)).collect())
            .unwrap_or_default();
        let word_count = match n.kind {
            Kind::Document => n.word_count.unwrap_or(0),
            _ => children.iter().map(|c| c.word_count).sum(),
        };
        let own = n.mtime_ns / 1_000_000;
        let modified = children.iter().map(|c| c.modified).fold(own, i64::max);
        TreeNode {
            id: n.id.clone(),
            kind: n.kind,
            name: n.name.clone(),
            word_count,
            modified,
            count_doc: None,
            children,
        }
    }
    kids.get(&None)
        .map(|roots| {
            roots
                .iter()
                .filter(|n| n.kind == Kind::Project)
                .map(|n| build(n, &kids))
                .collect()
        })
        .unwrap_or_default()
}

pub(super) fn find(nodes: &[TreeNode], id: &str) -> Option<TreeNode> {
    nodes.iter().find_map(|n| {
        if n.id == id {
            Some(n.clone())
        } else {
            find(&n.children, id)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::ast::{Block, Inline, Paragraph};
    use std::fs;

    struct Fixture {
        _dir: tempfile::TempDir,
        root: PathBuf,
        lib: Arc<Library>,
        events: Arc<Mutex<Vec<LibraryEvent>>>,
    }

    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        crate::library::create(&root).unwrap();
        let events: Arc<Mutex<Vec<LibraryEvent>>> = Arc::default();
        let sink = events.clone();
        let lib = Library::open(
            &root,
            "device-1",
            Arc::new(move |e| sink.lock().unwrap().push(e)),
        )
        .unwrap();
        Fixture {
            _dir: dir,
            root,
            lib,
            events,
        }
    }

    fn write(root: &Path, rel: &str, text: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    fn defaults() -> NewDocDefaults {
        NewDocDefaults {
            font: "literata".into(),
            size: 18,
        }
    }

    fn first_doc(tree: &[TreeNode]) -> TreeNode {
        fn walk(n: &TreeNode) -> Option<TreeNode> {
            if n.kind == Kind::Document {
                return Some(n.clone());
            }
            n.children.iter().find_map(walk)
        }
        tree.iter().find_map(walk).unwrap()
    }

    #[test]
    fn tree_sums_word_counts_and_hides_unsorted_when_empty() {
        let f = fixture();
        write(&f.root, "Essays/a.md", "one two\n");
        write(&f.root, "Essays/F/b.md", "three\n");
        f.lib.refresh().unwrap();
        let tree = f.lib.tree().unwrap();
        assert_eq!(tree.len(), 1);
        assert_eq!(tree[0].name, "Essays");
        assert_eq!(tree[0].word_count, 3);
        assert_eq!(tree[0].children.len(), 2);
    }

    #[test]
    fn saving_an_unedited_document_never_writes() {
        let f = fixture();
        let original = "---\nid: 7c1e9a52-5a2f-4b8e-9c1d-3f0b2a4e6d81\n---\n* not canonical\n";
        write(&f.root, "P/a.md", original);
        f.lib.refresh().unwrap();
        let id = "7c1e9a52-5a2f-4b8e-9c1d-3f0b2a4e6d81";
        let loaded = f.lib.doc_load(id).unwrap();
        let saved = f
            .lib
            .doc_save(
                id,
                loaded.meta.clone(),
                loaded.ast.clone(),
                &loaded.hash,
                false,
            )
            .unwrap();
        assert!(!saved.written);
        assert_eq!(fs::read_to_string(f.root.join("P/a.md")).unwrap(), original);
    }

    #[test]
    fn saving_an_identical_document_doesnt_write_even_when_dirty() {
        let f = fixture();
        let canonical = "---\nid: 7c1e9a52-5a2f-4b8e-9c1d-3f0b2a4e6d81\n---\n\nHello\n";
        write(&f.root, "P/a.md", canonical);
        f.lib.refresh().unwrap();
        let id = "7c1e9a52-5a2f-4b8e-9c1d-3f0b2a4e6d81";
        let loaded = f.lib.doc_load(id).unwrap();
        let saved = f
            .lib
            .doc_save(id, loaded.meta, loaded.ast, &loaded.hash, true)
            .unwrap();
        assert!(!saved.written);
    }

    #[test]
    fn saving_writes_canonical_markdown_and_updates_the_index() {
        let f = fixture();
        let doc = f
            .lib
            .doc_create(UNSORTED_ID, "First draft", &defaults())
            .unwrap();
        let loaded = f.lib.doc_load(&doc.id).unwrap();
        let body = DocBody {
            blocks: vec![Block::Paragraph(Paragraph {
                inlines: vec![Inline::plain("Three short words")],
            })],
            footnotes: vec![],
        };
        let saved = f
            .lib
            .doc_save(&doc.id, loaded.meta, body, &loaded.hash, true)
            .unwrap();
        assert!(saved.written);
        assert_eq!(saved.word_count, 3);
        let text = fs::read_to_string(f.root.join("First draft.md")).unwrap();
        assert!(text.ends_with("---\n\nThree short words\n"), "{text}");
        assert!(text.contains("last_device: device-1\n"));
        assert_eq!(f.lib.search("short", 5).unwrap()[0].id, doc.id);
        let tree = f.lib.tree().unwrap();
        assert_eq!(tree[0].id, UNSORTED_ID);
        assert_eq!(tree[0].word_count, 3);
    }

    #[test]
    fn a_save_over_an_outside_edit_is_a_conflict() {
        let f = fixture();
        let doc = f.lib.doc_create(UNSORTED_ID, "Draft", &defaults()).unwrap();
        let loaded = f.lib.doc_load(&doc.id).unwrap();
        let path = f.root.join("Draft.md");
        let edited = format!("{}\nEdited elsewhere\n", fs::read_to_string(&path).unwrap());
        fs::write(&path, &edited).unwrap();
        let body = DocBody {
            blocks: vec![Block::Paragraph(Paragraph {
                inlines: vec![Inline::plain("Mine")],
            })],
            footnotes: vec![],
        };
        let err = f
            .lib
            .doc_save(&doc.id, loaded.meta, body, &loaded.hash, true)
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::DocConflict);
        assert_eq!(err.detail.unwrap()["hash"], scan::hash(edited.as_bytes()));
        assert_eq!(fs::read_to_string(&path).unwrap(), edited);
    }

    #[test]
    fn create_appends_to_the_parent_order_and_avoids_name_clashes() {
        let f = fixture();
        fs::create_dir(f.root.join("Essays")).unwrap();
        f.lib.refresh().unwrap();
        let project = f.lib.tree().unwrap()[0].id.clone();
        let a = f.lib.doc_create(&project, "Zebra", &defaults()).unwrap();
        let b = f.lib.doc_create(&project, "Zebra", &defaults()).unwrap();
        let c = f.lib.doc_create(&project, "Apple", &defaults()).unwrap();
        assert!(f.root.join("Essays/Zebra (2).md").exists());
        let p: ProjectFile =
            serde_json::from_slice(&fs::read(f.root.join("Essays/.project.json")).unwrap())
                .unwrap();
        assert_eq!(p.order, vec![a.id.clone(), b.id.clone(), c.id.clone()]);
        let names: Vec<_> = f.lib.tree().unwrap()[0]
            .children
            .iter()
            .map(|n| n.id.clone())
            .collect();
        assert_eq!(names, vec![a.id, b.id, c.id]);
        assert_eq!(
            f.lib
                .doc_create(&project, " / ", &defaults())
                .unwrap_err()
                .code,
            ErrorCode::NameInvalid
        );
    }

    #[test]
    fn outside_edits_and_deletes_produce_events() {
        let f = fixture();
        write(
            &f.root,
            "P/a.md",
            "---\nid: 7c1e9a52-5a2f-4b8e-9c1d-3f0b2a4e6d81\n---\n\nOne\n",
        );
        f.lib.refresh().unwrap();
        f.events.lock().unwrap().clear();
        write(
            &f.root,
            "P/a.md",
            "---\nid: 7c1e9a52-5a2f-4b8e-9c1d-3f0b2a4e6d81\n---\n\nOne two\n",
        );
        f.lib.refresh().unwrap();
        let got = std::mem::take(&mut *f.events.lock().unwrap());
        assert!(got.iter().any(
            |e| matches!(e, LibraryEvent::ChangedOnDisk { id, .. } if id.starts_with("7c1e"))
        ));
        fs::remove_file(f.root.join("P/a.md")).unwrap();
        f.lib.refresh().unwrap();
        let got = std::mem::take(&mut *f.events.lock().unwrap());
        assert!(got.contains(&LibraryEvent::Removed {
            id: "7c1e9a52-5a2f-4b8e-9c1d-3f0b2a4e6d81".into()
        }));
    }

    #[test]
    fn own_saves_dont_produce_changed_on_disk_events() {
        let f = fixture();
        let doc = f.lib.doc_create(UNSORTED_ID, "Mine", &defaults()).unwrap();
        let loaded = f.lib.doc_load(&doc.id).unwrap();
        let body = DocBody {
            blocks: vec![Block::Paragraph(Paragraph {
                inlines: vec![Inline::plain("Hi")],
            })],
            footnotes: vec![],
        };
        f.lib
            .doc_save(&doc.id, loaded.meta, body, &loaded.hash, true)
            .unwrap();
        f.lib.refresh().unwrap();
        let got = f.events.lock().unwrap();
        assert!(
            !got.iter()
                .any(|e| matches!(e, LibraryEvent::ChangedOnDisk { .. })),
            "{got:?}"
        );
    }

    type Seen = Arc<Mutex<Vec<(String, String, String, String, Source)>>>;

    /// Records each activity as (doc, project, old, new, source).
    fn watch_activity(lib: &Library) -> Seen {
        let seen: Seen = Arc::default();
        let sink = seen.clone();
        lib.set_activity_sink(Some(Arc::new(move |a: &Activity| {
            sink.lock().unwrap().push((
                a.doc_id.into(),
                a.project_id.into(),
                a.old_text.into(),
                a.new_text.into(),
                a.source,
            ))
        })));
        seen
    }

    fn para(text: &str) -> DocBody {
        DocBody {
            blocks: vec![Block::Paragraph(Paragraph {
                inlines: vec![Inline::plain(text)],
            })],
            footnotes: vec![],
        }
    }

    #[test]
    fn saves_report_editor_activity_with_the_project() {
        let f = fixture();
        fs::create_dir(f.root.join("Essays")).unwrap();
        f.lib.refresh().unwrap();
        let project = f.lib.tree().unwrap()[0].id.clone();
        let doc = f.lib.doc_create(&project, "Walk", &defaults()).unwrap();
        let seen = watch_activity(&f.lib);
        let loaded = f.lib.doc_load(&doc.id).unwrap();
        let saved = f
            .lib
            .doc_save(
                &doc.id,
                loaded.meta.clone(),
                para("One two"),
                &loaded.hash,
                true,
            )
            .unwrap();
        f.lib
            .doc_save(
                &doc.id,
                loaded.meta,
                para("One two three"),
                &saved.hash,
                true,
            )
            .unwrap();
        let got = seen.lock().unwrap().clone();
        assert_eq!(got.len(), 2);
        assert_eq!(got[1].0, doc.id);
        assert_eq!(got[1].1, project);
        assert_eq!(
            (got[1].2.as_str(), got[1].3.as_str()),
            ("One two", "One two three")
        );
        assert_eq!(got[1].4, Source::Editor);
    }

    #[test]
    fn outside_edits_report_external_activity_but_new_files_dont() {
        let f = fixture();
        let seen = watch_activity(&f.lib);
        let id = "7c1e9a52-5a2f-4b8e-9c1d-3f0b2a4e6d81";
        write(&f.root, "P/a.md", &format!("---\nid: {id}\n---\n\nOne\n"));
        f.lib.refresh().unwrap();
        assert!(
            seen.lock().unwrap().is_empty(),
            "opening a file isn't writing"
        );
        write(
            &f.root,
            "P/a.md",
            &format!("---\nid: {id}\n---\n\nOne two\n"),
        );
        f.lib.refresh().unwrap();
        let got = seen.lock().unwrap().clone();
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].2.as_str(), got[0].3.as_str()), ("One", "One two"));
        assert_eq!(got[0].4, Source::External);
    }

    #[test]
    fn edits_made_while_the_library_was_closed_arent_writing() {
        let f = fixture();
        let id = "7c1e9a52-5a2f-4b8e-9c1d-3f0b2a4e6d81";
        write(&f.root, "P/a.md", &format!("---\nid: {id}\n---\n\nOne\n"));
        f.lib.refresh().unwrap();
        drop(f.lib);
        write(
            &f.root,
            "P/a.md",
            &format!("---\nid: {id}\n---\n\nOne two\n"),
        );
        // Reopened: the first scan, whichever runs it, sets a baseline.
        let lib = Library::open(&f.root, "device-1", Arc::new(|_| {})).unwrap();
        let seen = watch_activity(&lib);
        lib.refresh().unwrap();
        assert!(
            seen.lock().unwrap().is_empty(),
            "{:?}",
            seen.lock().unwrap()
        );
        // Later outside edits still count, from the new baseline.
        write(
            &f.root,
            "P/a.md",
            &format!("---\nid: {id}\n---\n\nOne two three\n"),
        );
        lib.refresh().unwrap();
        let got = seen.lock().unwrap().clone();
        assert_eq!(got.len(), 1);
        assert_eq!(
            (got[0].2.as_str(), got[0].3.as_str(), got[0].4),
            ("One two", "One two three", Source::External)
        );
    }

    #[cfg(feature = "failpoints")]
    fn fail_scans_of(root: &Path) {
        fail::cfg("storage::scan", &format!("return({})", root.display())).unwrap();
    }

    #[cfg(feature = "failpoints")]
    #[test]
    fn a_failed_scan_doesnt_leave_the_next_one_counted_as_the_editor() {
        let f = fixture();
        let id = "7c1e9a52-5a2f-4b8e-9c1d-3f0b2a4e6d81";
        write(&f.root, "P/a.md", &format!("---\nid: {id}\n---\n\nOne\n"));
        f.lib.refresh().unwrap();
        let seen = watch_activity(&f.lib);
        // As a restore in place does for its rescan.
        f.lib.lock().unwrap().scan_source = Some(Source::Editor);
        let scenario = fail::FailScenario::setup();
        fail_scans_of(&f.root);
        assert!(f.lib.refresh().is_err());
        scenario.teardown();
        write(
            &f.root,
            "P/a.md",
            &format!("---\nid: {id}\n---\n\nOne two\n"),
        );
        f.lib.refresh().unwrap();
        let got = seen.lock().unwrap().clone();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].4, Source::External);
    }

    #[cfg(feature = "failpoints")]
    #[test]
    fn a_failed_first_scan_still_leaves_a_baseline_to_set() {
        let f = fixture();
        let id = "7c1e9a52-5a2f-4b8e-9c1d-3f0b2a4e6d81";
        write(&f.root, "P/a.md", &format!("---\nid: {id}\n---\n\nOne\n"));
        f.lib.refresh().unwrap();
        drop(f.lib);
        write(
            &f.root,
            "P/a.md",
            &format!("---\nid: {id}\n---\n\nOne two\n"),
        );
        let lib = Library::open(&f.root, "device-1", Arc::new(|_| {})).unwrap();
        let seen = watch_activity(&lib);
        let scenario = fail::FailScenario::setup();
        fail_scans_of(&f.root);
        assert!(lib.refresh().is_err());
        scenario.teardown();
        lib.refresh().unwrap();
        assert!(
            seen.lock().unwrap().is_empty(),
            "{:?}",
            seen.lock().unwrap()
        );
    }

    #[test]
    fn duplicating_trashing_and_restoring_from_trash_arent_writing() {
        let f = fixture();
        fs::create_dir(f.root.join("Essays")).unwrap();
        f.lib.refresh().unwrap();
        let project = f.lib.tree().unwrap()[0].id.clone();
        let doc = f.lib.doc_create(&project, "Walk", &defaults()).unwrap();
        let loaded = f.lib.doc_load(&doc.id).unwrap();
        f.lib
            .doc_save(
                &doc.id,
                loaded.meta,
                para("Some words here"),
                &loaded.hash,
                true,
            )
            .unwrap();
        let seen = watch_activity(&f.lib);
        let copy = f.lib.node_duplicate(&doc.id).unwrap();
        f.lib.node_trash(&doc.id, chrono::Utc::now()).unwrap();
        f.lib.trash_restore(&doc.id).unwrap();
        f.lib.node_duplicate(&project).unwrap();
        f.lib.node_trash(&copy.id, chrono::Utc::now()).unwrap();
        f.lib.refresh().unwrap();
        assert!(
            seen.lock().unwrap().is_empty(),
            "{:?}",
            seen.lock().unwrap()
        );
    }

    #[test]
    fn a_rebuild_matches_an_incremental_build() {
        let f = fixture();
        write(&f.root, "Essays/a.md", "Alpha **words**\n");
        f.lib.refresh().unwrap();
        write(&f.root, "Essays/Drafts/b.md", "Beta [^1]\n\n[^1]: note\n");
        write(&f.root, "loose.md", "Loose\n");
        f.lib.refresh().unwrap();
        let entry = ".wop/trash/2026-11-27T10-00-00Z__x";
        write(
            &f.root,
            &format!("{entry}/Gone.md"),
            "---\nid: 00000000-0000-4000-8000-0000000000aa\n---\n\nGone\n",
        );
        write(
            &f.root,
            &format!("{entry}/trash.json"),
            r#"{"id":"00000000-0000-4000-8000-0000000000aa","kind":"document","original_rel_path":"Essays/Gone.md","original_parent_id":null,"original_index":1,"trashed_at":"2026-11-27T10:00:00Z"}"#,
        );
        f.lib.refresh().unwrap();
        let first = f.lib.dump();
        let doc_before = first_doc(&f.lib.tree().unwrap());

        fs::remove_file(super::super::index::path(&f.root)).unwrap();
        let reopened = Library::open(&f.root, "device-1", Arc::new(|_| {})).unwrap();
        assert_eq!(reopened.fresh(), Fresh::Missing);
        reopened.rebuild().unwrap();
        assert_eq!(reopened.dump(), first);
        assert!(first.0.iter().any(|n| n.trashed_at.is_some()));
        assert_eq!(first_doc(&reopened.tree().unwrap()), doc_before);
    }
}
