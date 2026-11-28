//! Walks the library and builds the index rows (Phase 1 spec §7.1, §7.3, §7.5).

use super::index::{DocText, Kind, NodeRow};
use super::{frontmatter, is_temp_name, parse, safe_write, wordcount};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use uuid::Uuid;

pub const UNSORTED_ID: &str = "00000000-0000-0000-0000-000000000000";
pub const UNSORTED_NAME: &str = "Unsorted";
pub const PROJECT_FILE: &str = ".project.json";
pub const FOLDER_FILE: &str = ".folder.json";
pub const TRASH_DIR: &str = "trash";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectFile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub order: Vec<String>,
    #[serde(default)]
    pub header_presets: Option<Value>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FolderFile {
    pub id: String,
    #[serde(default)]
    pub order: Vec<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// `.wop/trash/<timestamp>__<id>/trash.json` (Phase 2 spec §4.3).
#[derive(Debug, Clone, Deserialize)]
pub struct TrashEntry {
    pub id: String,
    pub kind: String,
    pub original_parent_id: Option<String>,
    pub original_index: Option<i64>,
    pub trashed_at: String,
}

pub struct ScanResult {
    pub rows: Vec<NodeRow>,
    /// Text of documents that were parsed; others keep their indexed text.
    pub texts: Vec<DocText>,
    /// Files the scan rewrote to add or change an id, with their new hash.
    pub rewrote: Vec<(String, String)>,
}

pub fn hash(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

pub fn valid_id(id: &str) -> bool {
    Uuid::parse_str(id).is_ok()
}

fn mtime_ns(meta: &fs::Metadata) -> i64 {
    meta.mtime() * 1_000_000_000 + meta.mtime_nsec()
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    let mut bytes = serde_json::to_vec_pretty(value).expect("json always serializes");
    bytes.push(b'\n');
    safe_write(path, &bytes)
}

fn rel(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .into_owned()
}

fn hidden(name: &str) -> bool {
    name.starts_with('.') || is_temp_name(name)
}

/// A file or folder holding an id: path, creation time, index, and whether it's a folder.
type Owner = (String, Option<SystemTime>, usize, bool);

struct Container {
    id: String,
    kind: Kind,
    parent_id: Option<String>,
    project_id: String,
    name: String,
    dir: PathBuf,
    order: Vec<String>,
    trashed_at: Option<String>,
    trash_index: Option<i64>,
    created: Option<SystemTime>,
}

struct Candidate {
    abs: PathBuf,
    rel_path: String,
    parent_id: String,
    project_id: String,
    trashed_at: Option<String>,
    trash_index: Option<i64>,
}

struct Doc {
    c: Candidate,
    id: Option<String>,
    name: String,
    created: Option<String>,
    word_count: u32,
    char_count: u32,
    mtime_ns: i64,
    size: i64,
    hash: String,
    text: Option<DocText>,
    btime: Option<SystemTime>,
}

struct Walk<'a> {
    root: &'a Path,
    containers: Vec<Container>,
    candidates: Vec<Candidate>,
}

impl Walk<'_> {
    /// Reads or creates `.project.json` / `.folder.json`.
    fn container(
        &mut self,
        dir: &Path,
        kind: Kind,
        parent: Option<&str>,
        project: Option<&str>,
        trash: Option<&TrashEntry>,
    ) -> io::Result<String> {
        let dir_name = dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let (id, name, order) = match kind {
            Kind::Project => {
                let path = dir.join(PROJECT_FILE);
                match fs::read(&path)
                    .ok()
                    .and_then(|b| serde_json::from_slice::<ProjectFile>(&b).ok())
                {
                    Some(p) if valid_id(&p.id) => (p.id, p.name, p.order),
                    _ => {
                        let p = ProjectFile {
                            id: Uuid::new_v4().to_string(),
                            name: dir_name.clone(),
                            order: Vec::new(),
                            header_presets: None,
                            extra: Map::new(),
                        };
                        write_json(&path, &p)?;
                        (p.id, p.name, p.order)
                    }
                }
            }
            _ => {
                let path = dir.join(FOLDER_FILE);
                match fs::read(&path)
                    .ok()
                    .and_then(|b| serde_json::from_slice::<FolderFile>(&b).ok())
                {
                    Some(f) if valid_id(&f.id) => (f.id, dir_name.clone(), f.order),
                    _ => {
                        let f = FolderFile {
                            id: Uuid::new_v4().to_string(),
                            order: Vec::new(),
                            extra: Map::new(),
                        };
                        write_json(&path, &f)?;
                        (f.id, dir_name.clone(), f.order)
                    }
                }
            }
        };
        let project_id = project.map_or_else(|| id.clone(), str::to_string);
        self.containers.push(Container {
            id: id.clone(),
            kind,
            parent_id: parent.map(str::to_string),
            project_id: project_id.clone(),
            name,
            dir: dir.to_path_buf(),
            order,
            trashed_at: trash.map(|t| t.trashed_at.clone()),
            trash_index: trash.and_then(|t| t.original_index),
            created: fs::metadata(dir).and_then(|m| m.created()).ok(),
        });
        self.children(dir, &id, &project_id, trash.map(|t| t.trashed_at.clone()))?;
        Ok(id)
    }

    fn children(
        &mut self,
        dir: &Path,
        parent: &str,
        project: &str,
        trashed: Option<String>,
    ) -> io::Result<()> {
        let mut entries: Vec<_> = fs::read_dir(dir)?.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let name = e.file_name().to_string_lossy().into_owned();
            let Ok(ft) = e.file_type() else { continue };
            if hidden(&name) || ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                let trash = trashed.as_ref().map(|t| TrashEntry {
                    id: String::new(),
                    kind: "folder".into(),
                    original_parent_id: None,
                    original_index: None,
                    trashed_at: t.clone(),
                });
                self.container(
                    &e.path(),
                    Kind::Folder,
                    Some(parent),
                    Some(project),
                    trash.as_ref(),
                )?;
            } else if ft.is_file() && name.ends_with(".md") {
                self.candidates.push(Candidate {
                    abs: e.path(),
                    rel_path: rel(self.root, &e.path()),
                    parent_id: parent.to_string(),
                    project_id: project.to_string(),
                    trashed_at: trashed.clone(),
                    trash_index: None,
                });
            }
        }
        Ok(())
    }

    fn trash(&mut self) -> io::Result<()> {
        let dir = self.root.join(crate::library::MARKER_DIR).join(TRASH_DIR);
        let Ok(entries) = fs::read_dir(&dir) else {
            return Ok(());
        };
        let mut entries: Vec<_> = entries.flatten().filter(|e| e.path().is_dir()).collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let Some(info) = fs::read(e.path().join("trash.json"))
                .ok()
                .and_then(|b| serde_json::from_slice::<TrashEntry>(&b).ok())
            else {
                continue;
            };
            let parent = info
                .original_parent_id
                .clone()
                .unwrap_or_else(|| UNSORTED_ID.into());
            let mut inner: Vec<_> = fs::read_dir(e.path())?.flatten().collect();
            inner.sort_by_key(|i| i.file_name());
            for item in inner {
                let name = item.file_name().to_string_lossy().into_owned();
                if hidden(&name) {
                    continue;
                }
                let path = item.path();
                if info.kind == "document" && name.ends_with(".md") && path.is_file() {
                    self.candidates.push(Candidate {
                        rel_path: rel(self.root, &path),
                        abs: path,
                        parent_id: parent.clone(),
                        project_id: String::new(),
                        trashed_at: Some(info.trashed_at.clone()),
                        trash_index: info.original_index,
                    });
                    break;
                }
                if info.kind != "document" && path.is_dir() {
                    let kind = if info.kind == "project" {
                        Kind::Project
                    } else {
                        Kind::Folder
                    };
                    let parent = (kind == Kind::Folder).then_some(parent.as_str());
                    self.container(&path, kind, parent, None, Some(&info))?;
                    break;
                }
            }
        }
        Ok(())
    }
}

fn read_doc(c: Candidate, previous: Option<&NodeRow>) -> Option<Doc> {
    let meta = fs::metadata(&c.abs).ok()?;
    let (mtime, size) = (mtime_ns(&meta), meta.len() as i64);
    let btime = meta.created().ok();
    if let Some(p) = previous
        && p.mtime_ns == mtime
        && p.size_bytes == size
    {
        return Some(reuse(c, p, mtime, size, btime));
    }
    let bytes = fs::read(&c.abs).ok()?;
    let h = hash(&bytes);
    if let Some(p) = previous
        && p.content_hash.as_deref() == Some(h.as_str())
    {
        return Some(reuse(c, p, mtime, size, btime));
    }
    let Ok(source) = String::from_utf8(bytes) else {
        tracing::warn!("skipping a document that isn't valid UTF-8");
        return None;
    };
    let doc = parse::parse(&source);
    let counts = wordcount::count_document(&doc);
    let id = doc.meta.id.clone().filter(|id| valid_id(id));
    let name = doc.meta.title.clone().unwrap_or_else(|| stem(&c.abs));
    Some(Doc {
        id: id.clone(),
        created: doc.meta.created.clone(),
        word_count: counts.words,
        char_count: counts.chars,
        mtime_ns: mtime,
        size,
        hash: h,
        text: Some(DocText {
            id: id.unwrap_or_default(),
            title: name.clone(),
            body: wordcount::plain_text(&doc),
        }),
        name,
        c,
        btime,
    })
}

fn reuse(c: Candidate, p: &NodeRow, mtime: i64, size: i64, btime: Option<SystemTime>) -> Doc {
    Doc {
        c,
        id: Some(p.id.clone()),
        name: p.name.clone(),
        created: p.created.clone(),
        word_count: p.word_count.unwrap_or(0),
        char_count: p.char_count.unwrap_or(0),
        mtime_ns: mtime,
        size,
        hash: p.content_hash.clone().unwrap_or_default(),
        text: None,
        btime,
    }
}

pub fn stem(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Writes a new id into a document's front matter, changing nothing else.
fn give_id(doc: &mut Doc, id: String) -> io::Result<()> {
    let source = fs::read_to_string(&doc.c.abs)?;
    let updated = frontmatter::set_id(&source, &id);
    safe_write(&doc.c.abs, updated.as_bytes())?;
    let meta = fs::metadata(&doc.c.abs)?;
    doc.mtime_ns = mtime_ns(&meta);
    doc.size = meta.len() as i64;
    doc.hash = hash(updated.as_bytes());
    if doc.text.is_none() {
        let parsed = parse::parse(&updated);
        doc.text = Some(DocText {
            id: String::new(),
            title: doc.name.clone(),
            body: wordcount::plain_text(&parsed),
        });
    }
    if let Some(t) = doc.text.as_mut() {
        t.id = id.clone();
    }
    doc.id = Some(id);
    Ok(())
}

fn give_container_id(c: &mut Container, id: String) -> io::Result<()> {
    if c.kind == Kind::Project {
        let path = c.dir.join(PROJECT_FILE);
        let mut p: ProjectFile =
            serde_json::from_slice(&fs::read(&path)?).map_err(io::Error::other)?;
        p.id = id.clone();
        write_json(&path, &p)?;
    } else {
        let path = c.dir.join(FOLDER_FILE);
        let mut f: FolderFile =
            serde_json::from_slice(&fs::read(&path)?).map_err(io::Error::other)?;
        f.id = id.clone();
        write_json(&path, &f)?;
    }
    if c.project_id == c.id {
        c.project_id = id.clone();
    }
    c.id = id;
    Ok(())
}

fn parse_all(candidates: Vec<Candidate>, previous: &HashMap<&str, &NodeRow>) -> Vec<Doc> {
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(8);
    let chunk = candidates.len().div_ceil(threads).max(1);
    let mut chunks: Vec<Vec<Candidate>> = Vec::new();
    let mut it = candidates.into_iter().peekable();
    while it.peek().is_some() {
        chunks.push(it.by_ref().take(chunk).collect());
    }
    std::thread::scope(|s| {
        let handles: Vec<_> = chunks
            .into_iter()
            .map(|chunk| {
                s.spawn(move || {
                    chunk
                        .into_iter()
                        .filter_map(|c| {
                            let prev = previous.get(c.rel_path.as_str()).copied();
                            read_doc(c, prev)
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap_or_default())
            .collect()
    })
}

/// Scans the library. `previous` is the current index: it decides which copy
/// keeps a duplicated id, and with `reuse` it lets unchanged files be skipped.
pub fn scan(root: &Path, previous: &[NodeRow], reuse: bool) -> io::Result<ScanResult> {
    let mut walk = Walk {
        root,
        containers: Vec::new(),
        candidates: Vec::new(),
    };
    let mut top: Vec<_> = fs::read_dir(root)?.flatten().collect();
    top.sort_by_key(|e| e.file_name());
    for e in top {
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(ft) = e.file_type() else { continue };
        if hidden(&name) || ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            walk.container(&e.path(), Kind::Project, None, None, None)?;
        } else if ft.is_file() && name.ends_with(".md") {
            walk.candidates.push(Candidate {
                abs: e.path(),
                rel_path: name,
                parent_id: UNSORTED_ID.into(),
                project_id: UNSORTED_ID.into(),
                trashed_at: None,
                trash_index: None,
            });
        }
    }
    walk.trash()?;
    let Walk {
        mut containers,
        candidates,
        ..
    } = walk;

    let by_path: HashMap<&str, &NodeRow> = if reuse {
        previous.iter().map(|n| (n.rel_path.as_str(), n)).collect()
    } else {
        HashMap::new()
    };
    let path_of_id: HashMap<&str, &str> = previous
        .iter()
        .map(|n| (n.id.as_str(), n.rel_path.as_str()))
        .collect();
    let mut docs = parse_all(candidates, &by_path);
    docs.sort_by(|a, b| a.c.rel_path.cmp(&b.c.rel_path));

    // A file that lost its id (say, an outside editor dropped the front matter)
    // gets back the id indexed for its path, if no other file has it.
    let mut rewrote = Vec::new();
    let taken: HashSet<String> = docs.iter().filter_map(|d| d.id.clone()).collect();
    let indexed_at: HashMap<&str, &str> = previous
        .iter()
        .map(|n| (n.rel_path.as_str(), n.id.as_str()))
        .collect();
    for doc in docs.iter_mut().filter(|d| d.id.is_none()) {
        let id = indexed_at
            .get(doc.c.rel_path.as_str())
            .filter(|id| !taken.contains(**id))
            .map_or_else(|| Uuid::new_v4().to_string(), |id| id.to_string());
        give_id(doc, id)?;
        rewrote.push((doc.c.rel_path.clone(), doc.hash.clone()));
    }

    // Duplicate ids (spec §7.3): the copy at the indexed path keeps it, then the
    // older file, then the path that sorts first.
    let container_paths: Vec<String> = containers.iter().map(|c| rel(root, &c.dir)).collect();
    let mut owners: HashMap<String, Vec<Owner>> = HashMap::new();
    for (i, c) in containers.iter().enumerate() {
        owners.entry(c.id.clone()).or_default().push((
            container_paths[i].clone(),
            c.created,
            i,
            true,
        ));
    }
    for (i, d) in docs.iter().enumerate() {
        owners
            .entry(d.id.clone().unwrap_or_default())
            .or_default()
            .push((d.c.rel_path.clone(), d.btime, i, false));
    }
    let mut dup_groups: Vec<_> = owners.into_iter().filter(|(_, v)| v.len() > 1).collect();
    dup_groups.sort_by(|a, b| a.0.cmp(&b.0));
    for (id, mut group) in dup_groups {
        let indexed = path_of_id.get(id.as_str()).copied();
        group.sort_by(|a, b| {
            let a_key = (Some(a.0.as_str()) != indexed, a.1.is_none(), a.1, &a.0);
            let b_key = (Some(b.0.as_str()) != indexed, b.1.is_none(), b.1, &b.0);
            a_key.cmp(&b_key)
        });
        for (_, _, i, is_container) in group.into_iter().skip(1) {
            let new = Uuid::new_v4().to_string();
            tracing::info!(id = %id, new_id = %new, "duplicate id replaced");
            if is_container {
                let old = containers[i].id.clone();
                give_container_id(&mut containers[i], new.clone())?;
                let dir = containers[i].dir.clone();
                let is_project = containers[i].kind == Kind::Project;
                for c in containers
                    .iter_mut()
                    .filter(|c| c.dir.starts_with(&dir) && c.dir != dir)
                {
                    if c.parent_id.as_deref() == Some(old.as_str())
                        && c.dir.parent() == Some(dir.as_path())
                    {
                        c.parent_id = Some(new.clone());
                    }
                    if is_project {
                        c.project_id = new.clone();
                    }
                }
                for d in docs.iter_mut().filter(|d| d.c.abs.starts_with(&dir)) {
                    if d.c.parent_id == old && d.c.abs.parent() == Some(dir.as_path()) {
                        d.c.parent_id = new.clone();
                    }
                    if is_project {
                        d.c.project_id = new.clone();
                    }
                }
            } else {
                give_id(&mut docs[i], new)?;
                rewrote.push((docs[i].c.rel_path.clone(), docs[i].hash.clone()));
            }
        }
    }

    Ok(build_rows(root, containers, docs, rewrote))
}

fn build_rows(
    root: &Path,
    containers: Vec<Container>,
    docs: Vec<Doc>,
    rewrote: Vec<(String, String)>,
) -> ScanResult {
    let project_of: HashMap<String, String> = containers
        .iter()
        .map(|c| (c.id.clone(), c.project_id.clone()))
        .collect();
    let order_of: HashMap<&str, &[String]> = containers
        .iter()
        .map(|c| (c.id.as_str(), c.order.as_slice()))
        .collect();

    // Children of each parent, in manual order then alphabetically (spec §7.1).
    struct Child {
        id: String,
        name: String,
        trash_index: Option<i64>,
        trashed: bool,
    }
    let mut children: HashMap<String, Vec<Child>> = HashMap::new();
    let mut add =
        |parent: &str, child: Child| children.entry(parent.to_string()).or_default().push(child);
    for c in &containers {
        if let Some(p) = &c.parent_id {
            add(
                p,
                Child {
                    id: c.id.clone(),
                    name: c.name.clone(),
                    trash_index: c.trash_index,
                    trashed: c.trashed_at.is_some(),
                },
            );
        }
    }
    for d in &docs {
        add(
            &d.c.parent_id,
            Child {
                id: d.id.clone().unwrap_or_default(),
                name: d.name.clone(),
                trash_index: d.c.trash_index,
                trashed: d.c.trashed_at.is_some(),
            },
        );
    }
    let mut sort_index: HashMap<String, i64> = HashMap::new();
    for (parent, kids) in children.iter_mut() {
        let order = order_of.get(parent.as_str()).copied().unwrap_or(&[]);
        let pos: HashMap<&str, usize> = order
            .iter()
            .enumerate()
            .map(|(i, id)| (id.as_str(), i))
            .collect();
        kids.sort_by(|a, b| {
            let ka = (
                pos.get(a.id.as_str()).copied().unwrap_or(usize::MAX),
                a.name.to_lowercase(),
                &a.name,
                &a.id,
            );
            let kb = (
                pos.get(b.id.as_str()).copied().unwrap_or(usize::MAX),
                b.name.to_lowercase(),
                &b.name,
                &b.id,
            );
            ka.cmp(&kb)
        });
        let mut i = 0;
        for k in kids.iter() {
            if k.trashed {
                sort_index.insert(k.id.clone(), k.trash_index.unwrap_or(0));
            } else {
                sort_index.insert(k.id.clone(), i);
                i += 1;
            }
        }
    }

    let mut projects: Vec<&Container> = containers
        .iter()
        .filter(|c| c.kind == Kind::Project && c.trashed_at.is_none())
        .collect();
    projects.sort_by(|a, b| {
        (a.name.to_lowercase(), &a.name, &a.id).cmp(&(b.name.to_lowercase(), &b.name, &b.id))
    });
    let project_index: HashMap<&str, i64> = projects
        .iter()
        .enumerate()
        .map(|(i, p)| (p.id.as_str(), i as i64))
        .collect();

    let mut rows = Vec::new();
    for c in &containers {
        let json = c.dir.join(if c.kind == Kind::Project {
            PROJECT_FILE
        } else {
            FOLDER_FILE
        });
        let meta = fs::metadata(&json).ok();
        rows.push(NodeRow {
            id: c.id.clone(),
            kind: c.kind,
            parent_id: c.parent_id.clone(),
            project_id: if c.trashed_at.is_some() && c.parent_id.is_some() {
                project_of_parent(&project_of, c.parent_id.as_deref())
            } else {
                c.project_id.clone()
            },
            name: c.name.clone(),
            rel_path: rel(root, &c.dir),
            sort_index: match c.kind {
                Kind::Project if c.trashed_at.is_none() => project_index[c.id.as_str()],
                _ => sort_index
                    .get(&c.id)
                    .copied()
                    .unwrap_or(c.trash_index.unwrap_or(0)),
            },
            word_count: None,
            char_count: None,
            created: None,
            mtime_ns: meta.as_ref().map_or(0, mtime_ns),
            size_bytes: meta.as_ref().map_or(0, |m| m.len() as i64),
            content_hash: None,
            trashed_at: c.trashed_at.clone(),
        });
    }
    let has_unsorted = docs
        .iter()
        .any(|d| d.c.parent_id == UNSORTED_ID && d.c.trashed_at.is_none());
    if has_unsorted {
        rows.push(NodeRow {
            id: UNSORTED_ID.into(),
            kind: Kind::Project,
            parent_id: None,
            project_id: UNSORTED_ID.into(),
            name: UNSORTED_NAME.into(),
            rel_path: String::new(),
            sort_index: projects.len() as i64,
            word_count: None,
            char_count: None,
            created: None,
            mtime_ns: 0,
            size_bytes: 0,
            content_hash: None,
            trashed_at: None,
        });
    }
    let mut texts = Vec::new();
    for d in docs {
        let id = d.id.clone().unwrap_or_default();
        let project_id = if d.c.project_id.is_empty() {
            project_of_parent(&project_of, Some(&d.c.parent_id))
        } else {
            d.c.project_id.clone()
        };
        rows.push(NodeRow {
            sort_index: sort_index.get(&id).copied().unwrap_or(0),
            id,
            kind: Kind::Document,
            parent_id: Some(d.c.parent_id.clone()),
            project_id,
            name: d.name,
            rel_path: d.c.rel_path,
            word_count: Some(d.word_count),
            char_count: Some(d.char_count),
            created: d.created,
            mtime_ns: d.mtime_ns,
            size_bytes: d.size,
            content_hash: Some(d.hash),
            trashed_at: d.c.trashed_at,
        });
        texts.extend(d.text);
    }
    // A trashed item can outlive its parent; the index's foreign key needs a real one.
    let ids: HashSet<String> = rows.iter().map(|r| r.id.clone()).collect();
    for r in rows.iter_mut() {
        if r.parent_id.as_ref().is_some_and(|p| !ids.contains(p)) {
            r.parent_id = None;
        }
    }
    rows.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    ScanResult {
        rows,
        texts,
        rewrote,
    }
}

fn project_of_parent(project_of: &HashMap<String, String>, parent: Option<&str>) -> String {
    parent
        .and_then(|p| project_of.get(p))
        .cloned()
        .unwrap_or_else(|| UNSORTED_ID.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, rel: &str, text: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    fn by_name<'a>(rows: &'a [NodeRow], name: &str) -> &'a NodeRow {
        rows.iter()
            .find(|r| r.name == name)
            .unwrap_or_else(|| panic!("no {name}"))
    }

    const ID_A: &str = "7c1e9a52-5a2f-4b8e-9c1d-3f0b2a4e6d81";

    #[test]
    fn root_files_go_to_unsorted_and_folders_become_projects() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(root, "Loose.md", "Loose words here\n");
        write(
            root,
            "Essays/On Walking.md",
            "---\ntitle: On Walking\n---\n\nOne two three\n",
        );
        write(root, "Essays/Drafts/Untitled.md", "x\n");
        write(root, "Essays/notes.txt", "ignored");
        write(root, ".hidden/secret.md", "ignored");
        write(root, ".wop/history/a.md", "ignored");
        let r = scan(root, &[], true).unwrap();
        let unsorted = by_name(&r.rows, UNSORTED_NAME);
        assert_eq!(unsorted.id, UNSORTED_ID);
        let loose = by_name(&r.rows, "Loose");
        assert_eq!(loose.parent_id.as_deref(), Some(UNSORTED_ID));
        assert_eq!(loose.word_count, Some(3));
        let essays = by_name(&r.rows, "Essays");
        assert_eq!(essays.kind, Kind::Project);
        let drafts = by_name(&r.rows, "Drafts");
        assert_eq!(drafts.kind, Kind::Folder);
        assert_eq!(drafts.parent_id.as_deref(), Some(essays.id.as_str()));
        let untitled = by_name(&r.rows, "Untitled");
        assert_eq!(untitled.project_id, essays.id);
        assert_eq!(untitled.parent_id.as_deref(), Some(drafts.id.as_str()));
        assert_eq!(r.rows.len(), 6);
        let project: ProjectFile =
            serde_json::from_slice(&fs::read(root.join("Essays/.project.json")).unwrap()).unwrap();
        assert_eq!(project.name, "Essays");
        assert!(root.join("Essays/Drafts/.folder.json").exists());
    }

    #[test]
    fn unsorted_appears_only_with_documents() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("P")).unwrap();
        let r = scan(dir.path(), &[], true).unwrap();
        assert!(r.rows.iter().all(|n| n.id != UNSORTED_ID));
    }

    #[test]
    fn missing_ids_are_written_without_touching_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "P/a.md", "---\ntitle: A # note\n---\nBody  \n");
        let r = scan(dir.path(), &[], true).unwrap();
        let a = by_name(&r.rows, "A");
        let text = fs::read_to_string(dir.path().join("P/a.md")).unwrap();
        assert_eq!(
            text,
            format!("---\nid: {}\ntitle: A # note\n---\nBody  \n", a.id)
        );
        assert_eq!(r.rewrote.len(), 1);
        assert_eq!(
            a.content_hash.as_deref(),
            Some(hash(text.as_bytes()).as_str())
        );
    }

    #[test]
    fn a_file_that_loses_its_id_gets_it_back() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "P/a.md", "One\n");
        let first = scan(dir.path(), &[], true).unwrap();
        let id = by_name(&first.rows, "a").id.clone();
        write(dir.path(), "P/a.md", "Rewritten without front matter\n");
        let second = scan(dir.path(), &first.rows, true).unwrap();
        assert_eq!(by_name(&second.rows, "a").id, id);
    }

    #[test]
    fn duplicate_ids_keep_the_indexed_path() {
        let dir = tempfile::tempdir().unwrap();
        let doc = format!("---\nid: {ID_A}\n---\n\nSame\n");
        write(dir.path(), "P/b.md", &doc);
        let first = scan(dir.path(), &[], true).unwrap();
        write(dir.path(), "P/a.md", &doc);
        let second = scan(dir.path(), &first.rows, true).unwrap();
        let ids: HashSet<_> = second.rows.iter().map(|r| &r.id).collect();
        assert_eq!(ids.len(), second.rows.len());
        assert_eq!(
            second
                .rows
                .iter()
                .find(|r| r.rel_path == "P/b.md")
                .unwrap()
                .id,
            ID_A
        );
        assert_ne!(
            second
                .rows
                .iter()
                .find(|r| r.rel_path == "P/a.md")
                .unwrap()
                .id,
            ID_A
        );
    }

    #[test]
    fn duplicate_ids_without_an_index_go_by_age_then_path() {
        let dir = tempfile::tempdir().unwrap();
        let doc = format!("---\nid: {ID_A}\n---\n\nSame\n");
        write(dir.path(), "P/z.md", &doc);
        std::thread::sleep(std::time::Duration::from_millis(20));
        write(dir.path(), "P/a.md", &doc);
        let r = scan(dir.path(), &[], true).unwrap();
        let keeper = r.rows.iter().find(|r| r.id == ID_A).unwrap();
        let has_btime = fs::metadata(dir.path().join("P/z.md"))
            .unwrap()
            .created()
            .is_ok();
        assert_eq!(keeper.rel_path, if has_btime { "P/z.md" } else { "P/a.md" });
        assert_eq!(r.rows.iter().filter(|r| r.id == ID_A).count(), 1);
    }

    #[test]
    fn a_copied_folder_gets_new_ids() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "P/F/a.md", "a\n");
        let first = scan(dir.path(), &[], true).unwrap();
        let src = dir.path().join("P/F");
        let dst = dir.path().join("P/G");
        fs::create_dir(&dst).unwrap();
        for f in [".folder.json", "a.md"] {
            fs::copy(src.join(f), dst.join(f)).unwrap();
        }
        let second = scan(dir.path(), &first.rows, true).unwrap();
        let ids: HashSet<_> = second.rows.iter().map(|r| &r.id).collect();
        assert_eq!(ids.len(), second.rows.len());
        let g = by_name(&second.rows, "G");
        let g_doc = second
            .rows
            .iter()
            .find(|r| r.rel_path == "P/G/a.md")
            .unwrap();
        assert_eq!(g_doc.parent_id.as_deref(), Some(g.id.as_str()));
    }

    #[test]
    fn manual_order_first_then_alphabetical() {
        let dir = tempfile::tempdir().unwrap();
        for (f, id) in [("a.md", 1), ("b.md", 2), ("c.md", 3)] {
            write(
                dir.path(),
                &format!("P/{f}"),
                &format!("---\nid: 00000000-0000-4000-8000-00000000000{id}\n---\n"),
            );
        }
        let first = scan(dir.path(), &[], true).unwrap();
        let project = by_name(&first.rows, "P").id.clone();
        let p = ProjectFile {
            id: project,
            name: "P".into(),
            order: vec![
                "00000000-0000-4000-8000-000000000003".into(),
                "gone".into(),
                "00000000-0000-4000-8000-000000000001".into(),
            ],
            header_presets: None,
            extra: Map::new(),
        };
        write_json(&dir.path().join("P/.project.json"), &p).unwrap();
        let r = scan(dir.path(), &first.rows, true).unwrap();
        let mut docs: Vec<_> = r.rows.iter().filter(|n| n.kind == Kind::Document).collect();
        docs.sort_by_key(|n| n.sort_index);
        let names: Vec<_> = docs.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(names, ["c", "a", "b"]);
    }

    #[test]
    fn unchanged_files_are_not_reparsed() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "P/a.md",
            &format!("---\nid: {ID_A}\n---\n\nWords\n"),
        );
        let first = scan(dir.path(), &[], true).unwrap();
        assert_eq!(first.texts.len(), 1);
        let second = scan(dir.path(), &first.rows, true).unwrap();
        assert!(second.texts.is_empty());
        assert_eq!(second.rows, first.rows);
    }

    #[test]
    fn trashed_documents_are_indexed_with_their_trash_state() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "P/keep.md", "k\n");
        let entry = ".wop/trash/2026-11-27T10-00-00Z__x";
        write(
            dir.path(),
            &format!("{entry}/Gone.md"),
            &format!("---\nid: {ID_A}\n---\n\nGone words\n"),
        );
        write(
            dir.path(),
            &format!("{entry}/trash.json"),
            &format!(
                r#"{{"id":"{ID_A}","kind":"document","original_rel_path":"P/Gone.md","original_parent_id":null,"original_index":2,"trashed_at":"2026-11-27T10:00:00Z"}}"#
            ),
        );
        let r = scan(dir.path(), &[], true).unwrap();
        let gone = r.rows.iter().find(|n| n.id == ID_A).unwrap();
        assert_eq!(gone.trashed_at.as_deref(), Some("2026-11-27T10:00:00Z"));
        assert_eq!(gone.sort_index, 2);
        assert_eq!(gone.word_count, Some(2));
    }

    #[test]
    fn a_trashed_document_whose_parent_is_gone_has_no_parent() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "P/keep.md", "k\n");
        let entry = ".wop/trash/2026-11-27T10-00-00Z__x";
        write(
            dir.path(),
            &format!("{entry}/Gone.md"),
            &format!("---\nid: {ID_A}\n---\n"),
        );
        write(
            dir.path(),
            &format!("{entry}/trash.json"),
            &format!(
                r#"{{"id":"{ID_A}","kind":"document","original_rel_path":"P/F/Gone.md","original_parent_id":"00000000-0000-4000-8000-0000000000ff","original_index":0,"trashed_at":"2026-11-27T10:00:00Z"}}"#
            ),
        );
        let r = scan(dir.path(), &[], true).unwrap();
        let gone = r.rows.iter().find(|n| n.id == ID_A).unwrap();
        assert_eq!(gone.parent_id, None);
        let mut ix = super::super::index::Index::in_memory();
        ix.sync(&r.rows, &r.texts).unwrap();
    }
}
