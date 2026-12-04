//! Tree operations: create, rename, move, duplicate and trash (Phase 2 spec §4.2, §4.3).
//!
//! Each one changes the files first, then rescans so the index matches the disk,
//! then emits `library://changed`. A rescan also runs when an operation fails
//! partway, so the index never claims a state the disk doesn't have (spec §5).

use super::index::{Kind, NodeRow};
use super::scan::{
    self, FOLDER_FILE, FolderFile, PROJECT_FILE, ProjectFile, TRASH_DIR, UNSORTED_ID,
};
use super::service::{Library, NewDocDefaults, State, TreeNode, build_tree, find};
use super::{frontmatter, names, safe_write};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::settings::HeaderPresets;
use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Map;
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;
use uuid::Uuid;

pub const TRASH_FILE: &str = "trash.json";
/// Trash entries older than this are deleted for good (spec §4.3).
pub const TRASH_MAX_AGE: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// `.wop/trash/<timestamp>__<id>/trash.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrashFile {
    pub id: String,
    pub kind: String,
    pub original_rel_path: String,
    pub original_parent_id: Option<String>,
    /// Where to restore when the original parent is gone.
    #[serde(default)]
    pub original_project_id: Option<String>,
    pub original_index: Option<i64>,
    pub trashed_at: String,
}

/// One entry in the Trash pseudo-folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TrashItem {
    pub id: String,
    pub kind: Kind,
    pub name: String,
    pub trashed_at: String,
}

/// The result of a rename. A renamed document's file changed, so the editor
/// needs its new hash to keep saving without a conflict.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Renamed {
    pub node: TreeNode,
    pub hash: Option<String>,
}

/// Where `doc_insert` puts a new document.
#[derive(Debug, Clone, Copy)]
pub enum Place<'a> {
    /// Just after this node, in its parent; Unsorted if it's gone.
    After(&'a str),
    /// Last in this project or folder (or Unsorted).
    In(&'a str),
}

fn invalid_name() -> AppError {
    AppError::new(
        ErrorCode::NameInvalid,
        "Names can't be empty or made only of dots, slashes and spaces.",
    )
}

fn gone() -> AppError {
    AppError::new(ErrorCode::DocNotFound, "This item no longer exists.")
}

fn not_allowed(message: &str) -> AppError {
    AppError::new(ErrorCode::NotAllowed, message)
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Project => "project",
        Kind::Folder => "folder",
        Kind::Document => "document",
    }
}

fn kind_from(name: &str) -> Kind {
    match name {
        "project" => Kind::Project,
        "folder" => Kind::Folder,
        _ => Kind::Document,
    }
}

pub(super) fn write_json<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    let mut bytes = serde_json::to_vec_pretty(value).expect("json always serializes");
    bytes.push(b'\n');
    safe_write(path, &bytes)
}

pub(super) fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> io::Result<T> {
    serde_json::from_slice(&fs::read(path)?).map_err(io::Error::other)
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The sanitized base name and extension for a node called `name`.
fn base_for(kind: Kind, name: &str) -> AppResult<(String, &'static str)> {
    if name.trim().is_empty() {
        return Err(invalid_name());
    }
    let base = names::sanitize(name.trim()).ok_or_else(invalid_name)?;
    Ok((base, if kind == Kind::Document { ".md" } else { "" }))
}

fn hidden(name: &str) -> bool {
    name.starts_with('.') || super::is_temp_name(name)
}

/// Copies a folder, giving every document and folder inside a new id and
/// rewriting the copied `order` lists to match.
fn copy_tree(src: &Path, dst: &Path) -> io::Result<()> {
    copy_tree_keeping(src, dst, |_| false).map(drop)
}

/// Copies a folder. Ids for which `keep` is true stay; the rest are replaced,
/// and `order` lists follow. Returns old id → new id for the replaced ones.
pub fn copy_tree_keeping(
    src: &Path,
    dst: &Path,
    keep: impl Fn(&str) -> bool,
) -> io::Result<HashMap<String, String>> {
    let mut ids = HashMap::new();
    let mut jsons = Vec::new();
    copy_dir(src, dst, &keep, &mut ids, &mut jsons)?;
    for path in &jsons {
        let mut value: serde_json::Value = read_json(path)?;
        if let Some(old) = value.get("id").and_then(|v| v.as_str()).map(str::to_string)
            && !keep(&old)
        {
            let new_id = Uuid::new_v4().to_string();
            ids.insert(old, new_id.clone());
            value["id"] = new_id.into();
            write_json(path, &value)?;
        }
    }
    for path in &jsons {
        let mut value: serde_json::Value = read_json(path)?;
        if let Some(order) = value.get("order").and_then(|v| v.as_array()) {
            let mapped: Vec<serde_json::Value> = order
                .iter()
                .filter_map(|id| id.as_str())
                .map(|id| ids.get(id).cloned().unwrap_or_else(|| id.to_string()))
                .map(Into::into)
                .collect();
            value["order"] = mapped.into();
            write_json(path, &value)?;
        }
    }
    Ok(ids)
}

fn copy_dir(
    src: &Path,
    dst: &Path,
    keep: &impl Fn(&str) -> bool,
    ids: &mut HashMap<String, String>,
    jsons: &mut Vec<PathBuf>,
) -> io::Result<()> {
    fs::create_dir(dst)?;
    let mut entries: Vec<_> = fs::read_dir(src)?.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(ft) = e.file_type() else { continue };
        let to = dst.join(&name);
        if ft.is_symlink() {
            continue;
        }
        if name == PROJECT_FILE || name == FOLDER_FILE {
            fs::copy(e.path(), &to)?;
            jsons.push(to);
        } else if hidden(&name) {
            continue;
        } else if ft.is_dir() {
            copy_dir(&e.path(), &to, keep, ids, jsons)?;
        } else if name.ends_with(".md") {
            let source = fs::read_to_string(e.path())?;
            let old = frontmatter::split(&source)
                .yaml
                .and_then(frontmatter::parse)
                .and_then(|m| m.id);
            match old {
                Some(old) if keep(&old) => safe_write(&to, source.as_bytes())?,
                old => {
                    let new_id = Uuid::new_v4().to_string();
                    if let Some(old) = old {
                        ids.insert(old, new_id.clone());
                    }
                    safe_write(&to, frontmatter::set_id(&source, &new_id).as_bytes())?;
                }
            }
        } else {
            fs::copy(e.path(), &to)?;
        }
    }
    Ok(())
}

/// The trashed file or folder in a trash entry, if it's still there.
fn trash_item(entry: &Path) -> Option<PathBuf> {
    fs::read_dir(entry)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| !hidden(&file_name(p)) && file_name(p) != TRASH_FILE)
}

/// The `count_doc` key of a project's or folder's file (Phase 2 status bar counts).
pub fn count_doc(dir: &Path, kind: Kind) -> Option<String> {
    let file = if kind == Kind::Project {
        PROJECT_FILE
    } else {
        FOLDER_FILE
    };
    let value: serde_json::Value = read_json(&dir.join(file)).ok()?;
    value.get(COUNT_DOC)?.as_str().map(str::to_string)
}

const COUNT_DOC: &str = "count_doc";

impl Library {
    /// Chooses the document whose word count stands for a project or folder, or clears it.
    pub fn set_count_doc(&self, container_id: &str, doc_id: Option<&str>) -> AppResult<()> {
        self.mutate(|lib, st| {
            let row = lib
                .container(st, container_id)?
                .ok_or_else(|| not_allowed("Unsorted can't have a chosen document."))?;
            if let Some(d) = doc_id {
                let doc = lib.live(st, d)?;
                if doc.kind != Kind::Document
                    || !doc.rel_path.starts_with(&format!("{}/", row.rel_path))
                {
                    return Err(not_allowed("Choose a document inside this folder."));
                }
            }
            let path = lib.abs(&row).join(if row.kind == Kind::Project {
                PROJECT_FILE
            } else {
                FOLDER_FILE
            });
            let mut value: serde_json::Value = read_json(&path)?;
            match doc_id {
                Some(d) => value[COUNT_DOC] = d.into(),
                None => {
                    if let Some(o) = value.as_object_mut() {
                        o.remove(COUNT_DOC);
                    }
                }
            }
            Ok(write_json(&path, &value)?)
        })
    }

    /// Runs a file change, then rescans and emits events, whether or not it worked.
    pub(super) fn mutate<T>(
        &self,
        f: impl FnOnce(&Library, &mut State) -> AppResult<T>,
    ) -> AppResult<T> {
        let mut st = self.lock()?;
        let result = f(self, &mut st);
        if let Err(e) = &result {
            tracing::warn!(error = %e, "tree operation failed; rescanning");
        }
        let scanned = self.scan_into(&mut st, true);
        drop(st);
        match scanned {
            Ok(events) => events.into_iter().for_each(|e| (self.events)(e)),
            Err(e) if result.is_ok() => return Err(e),
            Err(e) => tracing::error!(error = %e, "rescan after a failed operation failed"),
        }
        result
    }

    pub(super) fn node_in_tree(&self, id: &str) -> AppResult<TreeNode> {
        find(&self.tree()?, id).ok_or_else(gone)
    }

    fn trash_root(&self) -> PathBuf {
        self.root.join(crate::library::MARKER_DIR).join(TRASH_DIR)
    }

    fn abs(&self, row: &NodeRow) -> PathBuf {
        self.root.join(&row.rel_path)
    }

    /// The directory a container's children live in; Unsorted's is the root.
    pub(super) fn dir_of(&self, parent: Option<&NodeRow>) -> PathBuf {
        parent.map_or_else(|| self.root.clone(), |p| self.abs(p))
    }

    /// The path of a node, for "Reveal in file manager".
    pub fn node_path(&self, id: &str) -> AppResult<PathBuf> {
        if id == UNSORTED_ID {
            return Ok(self.root.clone());
        }
        let st = self.lock()?;
        let row = st.index.node(id)?.ok_or_else(gone)?;
        Ok(self.abs(&row))
    }

    /// Creates a project, folder or document, last in its parent (spec §4.2).
    pub fn node_create(
        &self,
        parent_id: Option<&str>,
        kind: Kind,
        name: &str,
        defaults: &NewDocDefaults,
    ) -> AppResult<TreeNode> {
        if kind == Kind::Document {
            let parent = parent_id.ok_or_else(|| not_allowed("Documents need a folder."))?;
            return self.doc_create(parent, name, defaults);
        }
        let (base, _) = base_for(kind, name)?;
        let id = Uuid::new_v4().to_string();
        self.mutate(|lib, st| {
            if kind == Kind::Project {
                if parent_id.is_some_and(|p| !p.is_empty()) {
                    return Err(not_allowed("Projects can only be at the top level."));
                }
                let dir = lib.root.join(names::unique_name(&lib.root, &base, ""));
                fs::create_dir(&dir)?;
                let project = ProjectFile {
                    id: id.clone(),
                    name: name.trim().to_string(),
                    order: Vec::new(),
                    header_presets: None,
                    extra: Map::new(),
                };
                return Ok(write_json(&dir.join(PROJECT_FILE), &project)?);
            }
            let parent = lib.container(st, parent_id.unwrap_or(UNSORTED_ID))?;
            let Some(parent) = parent else {
                return Err(not_allowed("Folders can't go in Unsorted."));
            };
            let parent_dir = lib.abs(&parent);
            let dir = parent_dir.join(names::unique_name(&parent_dir, &base, ""));
            fs::create_dir(&dir)?;
            let folder = FolderFile {
                id: id.clone(),
                order: Vec::new(),
                extra: Map::new(),
            };
            write_json(&dir.join(FOLDER_FILE), &folder)?;
            let mut order = lib.child_ids(st, &parent.id)?;
            order.push(id.clone());
            lib.write_order(&parent, &order)
        })?;
        self.node_in_tree(&id)
    }

    /// Renames a node and its file or folder (Phase 1 spec §7.2).
    pub fn node_rename(&self, id: &str, name: &str) -> AppResult<Renamed> {
        if id == UNSORTED_ID {
            return Err(not_allowed("Unsorted can't be renamed."));
        }
        let hash = self.mutate(|lib, st| {
            let row = lib.live(st, id)?;
            let (base, ext) = base_for(row.kind, name)?;
            let abs = lib.abs(&row);
            let dir = abs.parent().map(Path::to_path_buf).unwrap_or_default();
            let current = file_name(&abs);
            let target = dir.join(names::unique_name_except(&dir, &base, ext, Some(&current)));
            let mut hash = None;
            match row.kind {
                Kind::Document => {
                    let source = fs::read_to_string(&abs)?;
                    let updated = frontmatter::set_title(&source, name.trim());
                    let h = scan::hash(updated.as_bytes());
                    let rel = target
                        .strip_prefix(&lib.root)
                        .unwrap_or(&target)
                        .to_string_lossy()
                        .into_owned();
                    st.own_writes.insert(rel, h.clone());
                    safe_write(&abs, updated.as_bytes())?;
                    hash = Some(h);
                }
                Kind::Project => {
                    let path = abs.join(PROJECT_FILE);
                    let mut p: ProjectFile = read_json(&path)?;
                    p.name = name.trim().to_string();
                    write_json(&path, &p)?;
                }
                Kind::Folder => {}
            }
            if target != abs {
                fs::rename(&abs, &target)?;
            }
            Ok(hash)
        })?;
        Ok(Renamed {
            node: self.node_in_tree(id)?,
            hash,
        })
    }

    /// Moves a node to `index` among its new parent's children (spec §4.2). An
    /// empty `new_parent_id` is the top level: a folder moved there becomes a
    /// project, and a project moved into a folder becomes a folder. Ids stay.
    pub fn node_move(&self, id: &str, new_parent_id: &str, index: usize) -> AppResult<()> {
        self.mutate(|lib, st| {
            if id == UNSORTED_ID {
                return Err(not_allowed("Unsorted can't be moved."));
            }
            let row = lib.live(st, id)?;
            if new_parent_id.is_empty() {
                return match row.kind {
                    Kind::Folder => lib.folder_to_project(st, &row),
                    Kind::Project => Err(not_allowed("Projects are already at the top level.")),
                    Kind::Document => Err(not_allowed("Documents go in a project or Unsorted.")),
                };
            }
            let target = lib.container(st, new_parent_id)?;
            if row.kind != Kind::Document && target.is_none() {
                return Err(not_allowed("Folders can't go in Unsorted."));
            }
            if let Some(t) = &target
                && (t.id == row.id || t.rel_path.starts_with(&format!("{}/", row.rel_path)))
            {
                return Err(not_allowed("Nothing can be moved inside itself."));
            }
            let old_parent_id = row.parent_id.clone().unwrap_or_else(|| UNSORTED_ID.into());
            let new_parent = target.as_ref().map_or(UNSORTED_ID, |t| t.id.as_str());
            let mut new_order: Vec<String> = lib
                .child_ids(st, new_parent)?
                .into_iter()
                .filter(|c| c != id)
                .collect();
            new_order.insert(index.min(new_order.len()), id.to_string());
            if row.kind == Kind::Project || old_parent_id != new_parent {
                let abs = lib.abs(&row);
                let dir = lib.dir_of(target.as_ref());
                let (base, ext) = match row.kind {
                    Kind::Document => (scan::stem(&abs), ".md"),
                    _ => (file_name(&abs), ""),
                };
                let dest = dir.join(names::unique_name(&dir, &base, ext));
                fs::rename(&abs, &dest)?;
                if row.kind == Kind::Project {
                    // Only projects have heading styles, so a project's go.
                    let p: ProjectFile = read_json(&dest.join(PROJECT_FILE))?;
                    let folder = FolderFile {
                        id: p.id,
                        order: p.order,
                        extra: p.extra,
                    };
                    write_json(&dest.join(FOLDER_FILE), &folder)?;
                    fs::remove_file(dest.join(PROJECT_FILE))?;
                } else if let Some(old) = lib.container(st, &old_parent_id)? {
                    let rest: Vec<String> = lib
                        .child_ids(st, &old.id)?
                        .into_iter()
                        .filter(|c| c != id)
                        .collect();
                    lib.write_order(&old, &rest)?;
                }
            }
            match &target {
                Some(t) => lib.write_order(t, &new_order),
                None => Ok(()),
            }
        })
    }

    /// Moves a folder to the top level, where it becomes a project with the same id.
    fn folder_to_project(&self, st: &State, row: &NodeRow) -> AppResult<()> {
        let abs = self.abs(row);
        let name = file_name(&abs);
        let dest = self.root.join(names::unique_name(&self.root, &name, ""));
        fs::rename(&abs, &dest)?;
        let f: FolderFile = read_json(&dest.join(FOLDER_FILE))?;
        let project = ProjectFile {
            id: f.id,
            name: file_name(&dest),
            order: f.order,
            header_presets: None,
            extra: f.extra,
        };
        write_json(&dest.join(PROJECT_FILE), &project)?;
        fs::remove_file(dest.join(FOLDER_FILE))?;
        if let Some(p) = row.parent_id.as_deref()
            && let Some(old) = self.container(st, p)?
        {
            let rest: Vec<String> = self
                .child_ids(st, &old.id)?
                .into_iter()
                .filter(|c| c != &row.id)
                .collect();
            self.write_order(&old, &rest)?;
        }
        Ok(())
    }

    /// Copies a node with new ids throughout, named "Name (copy)", just after the original.
    pub fn node_duplicate(&self, id: &str) -> AppResult<TreeNode> {
        if id == UNSORTED_ID {
            return Err(not_allowed("Unsorted can't be duplicated."));
        }
        let new_id = self.mutate(|lib, st| {
            let row = lib.live(st, id)?;
            let abs = lib.abs(&row);
            let copy_name = format!("{} (copy)", row.name);
            let (base, ext) = base_for(row.kind, &copy_name)?;
            let dir = abs.parent().map(Path::to_path_buf).unwrap_or_default();
            let dest = dir.join(names::unique_name(&dir, &base, ext));
            let new_id = match row.kind {
                Kind::Document => {
                    let source = fs::read_to_string(&abs)?;
                    let new_id = Uuid::new_v4().to_string();
                    let out =
                        frontmatter::set_title(&frontmatter::set_id(&source, &new_id), &copy_name);
                    safe_write(&dest, out.as_bytes())?;
                    new_id
                }
                _ => {
                    copy_tree(&abs, &dest)?;
                    let json = dest.join(if row.kind == Kind::Project {
                        PROJECT_FILE
                    } else {
                        FOLDER_FILE
                    });
                    let mut value: serde_json::Value = read_json(&json)?;
                    if row.kind == Kind::Project {
                        value["name"] = copy_name.clone().into();
                        write_json(&json, &value)?;
                    }
                    value["id"].as_str().unwrap_or_default().to_string()
                }
            };
            if row.kind != Kind::Project {
                let parent_id = row.parent_id.clone().unwrap_or_else(|| UNSORTED_ID.into());
                if let Some(parent) = lib.container(st, &parent_id)? {
                    let mut order = lib.child_ids(st, &parent.id)?;
                    let at = order
                        .iter()
                        .position(|c| c == id)
                        .map_or(order.len(), |i| i + 1);
                    order.insert(at, new_id.clone());
                    lib.write_order(&parent, &order)?;
                }
            }
            Ok(new_id)
        })?;
        self.node_in_tree(&new_id)
    }

    /// Writes a new document from `markdown`, titled `title`. It keeps `id` if
    /// one is given and no node has it yet; otherwise it gets a new id.
    pub fn doc_insert(
        &self,
        place: Place<'_>,
        title: &str,
        markdown: &str,
        id: Option<&str>,
    ) -> AppResult<TreeNode> {
        let new_id = self.mutate(|lib, st| {
            let (parent, after) = match place {
                Place::After(near) => match st.index.node(near)?.filter(|n| n.trashed_at.is_none())
                {
                    Some(row) => {
                        let pid = row.parent_id.clone().unwrap_or_else(|| UNSORTED_ID.into());
                        (
                            lib.container(st, &pid).ok().flatten(),
                            Some(near.to_string()),
                        )
                    }
                    None => (None, None),
                },
                Place::In(pid) => (lib.container(st, pid).ok().flatten(), None),
            };
            let taken = |i: &str| st.index.node(i).map(|n| n.is_some());
            let new_id = match id {
                Some(i) if scan::valid_id(i) && !taken(i)? => i.to_string(),
                _ => Uuid::new_v4().to_string(),
            };
            let (base, ext) = base_for(Kind::Document, title)?;
            let dir = lib.dir_of(parent.as_ref());
            let dest = dir.join(names::unique_name(&dir, &base, ext));
            let out = frontmatter::set_title(&frontmatter::set_id(markdown, &new_id), title);
            safe_write(&dest, out.as_bytes())?;
            if let Some(p) = &parent {
                let mut order = lib.child_ids(st, &p.id)?;
                let at = after
                    .and_then(|a| order.iter().position(|c| *c == a))
                    .map_or(order.len(), |i| i + 1);
                order.insert(at, new_id.clone());
                lib.write_order(p, &order)?;
            }
            Ok(new_id)
        })?;
        self.node_in_tree(&new_id)
    }

    /// Moves a node to `.wop/trash/<timestamp>__<id>/` (spec §4.3).
    pub fn node_trash(&self, id: &str, now: DateTime<Utc>) -> AppResult<()> {
        if id == UNSORTED_ID {
            return Err(not_allowed("Unsorted can't be deleted."));
        }
        self.mutate(|lib, st| {
            let row = lib.live(st, id)?;
            let parent_id = row.parent_id.clone();
            let index = match &parent_id {
                Some(p) => lib.child_ids(st, p)?.iter().position(|c| c == id),
                None => None,
            };
            let entry =
                lib.trash_root()
                    .join(format!("{}__{}", now.format("%Y-%m-%dT%H-%M-%SZ"), id));
            fs::create_dir_all(&entry)?;
            let info = TrashFile {
                id: id.to_string(),
                kind: kind_name(row.kind).into(),
                original_rel_path: row.rel_path.clone(),
                original_parent_id: parent_id.clone(),
                original_project_id: (row.kind != Kind::Project).then(|| row.project_id.clone()),
                original_index: index.map(|i| i as i64),
                trashed_at: now.to_rfc3339_opts(SecondsFormat::Secs, true),
            };
            write_json(&entry.join(TRASH_FILE), &info)?;
            let abs = lib.abs(&row);
            if let Err(e) = fs::rename(&abs, entry.join(file_name(&abs))) {
                let _ = fs::remove_dir_all(&entry);
                return Err(e.into());
            }
            if let Some(p) = parent_id
                && let Some(parent) = lib.container(st, &p)?
            {
                let rest: Vec<String> = lib
                    .child_ids(st, &parent.id)?
                    .into_iter()
                    .filter(|c| c != id)
                    .collect();
                lib.write_order(&parent, &rest)?;
            }
            Ok(())
        })
    }

    fn trash_entries(&self) -> Vec<(PathBuf, TrashFile)> {
        let Ok(entries) = fs::read_dir(self.trash_root()) else {
            return Vec::new();
        };
        let mut out: Vec<_> = entries
            .flatten()
            .filter(|e| e.path().is_dir())
            .filter_map(|e| {
                let info: TrashFile = read_json(&e.path().join(TRASH_FILE)).ok()?;
                Some((e.path(), info))
            })
            .collect();
        out.sort_by(|a, b| b.1.trashed_at.cmp(&a.1.trashed_at).then(a.0.cmp(&b.0)));
        out
    }

    pub(super) fn trash_entry(&self, id: &str) -> AppResult<(PathBuf, TrashFile)> {
        self.trash_entries()
            .into_iter()
            .find(|(_, info)| info.id == id)
            .ok_or_else(gone)
    }

    /// What's in the Trash, newest first.
    pub fn trash_list(&self) -> AppResult<Vec<TrashItem>> {
        let rows = self.lock()?.index.nodes()?;
        let names: HashMap<&str, &str> = rows
            .iter()
            .map(|r| (r.id.as_str(), r.name.as_str()))
            .collect();
        Ok(self
            .trash_entries()
            .into_iter()
            // An entry whose item was deleted outside the app can't come back.
            .filter(|(entry, _)| trash_item(entry).is_some())
            .map(|(_, info)| TrashItem {
                name: names.get(info.id.as_str()).map_or_else(
                    || scan::stem(Path::new(&info.original_rel_path)),
                    |n| n.to_string(),
                ),
                kind: kind_from(&info.kind),
                id: info.id,
                trashed_at: info.trashed_at,
            })
            .collect())
    }

    /// Puts a trashed node back in its original parent, or its project's root
    /// if that's gone, or Unsorted (spec §4.3).
    pub fn trash_restore(&self, id: &str) -> AppResult<TreeNode> {
        self.mutate(|lib, st| {
            let (entry, info) = lib.trash_entry(id)?;
            let kind = kind_from(&info.kind);
            let item = trash_item(&entry).ok_or_else(gone)?;
            let live_container = |pid: &str| -> AppResult<Option<NodeRow>> {
                Ok(st
                    .index
                    .node(pid)?
                    .filter(|n| n.kind != Kind::Document && n.trashed_at.is_none()))
            };
            let original = match info.original_parent_id.as_deref() {
                Some(UNSORTED_ID) if kind == Kind::Document => Some(None),
                Some(p) => live_container(p)?.map(Some),
                None => None,
            };
            let (parent, at_original) = match (kind, original) {
                (Kind::Project, _) => (None, false),
                (_, Some(p)) => (p, true),
                (_, None) => {
                    let project = match info.original_project_id.as_deref() {
                        Some(UNSORTED_ID) | None => None,
                        Some(p) => live_container(p)?,
                    };
                    (project, false)
                }
            };
            let dir = lib.dir_of(parent.as_ref());
            let (base, ext) = match kind {
                Kind::Document => (scan::stem(&item), ".md"),
                _ => (file_name(&item), ""),
            };
            let dest = dir.join(names::unique_name(&dir, &base, ext));
            fs::rename(&item, &dest)?;
            if kind == Kind::Folder && parent.is_none() {
                // Its project is gone, so it comes back as a project of its own.
                let folder: FolderFile = read_json(&dest.join(FOLDER_FILE))?;
                let project = ProjectFile {
                    id: folder.id,
                    name: file_name(&dest),
                    order: folder.order,
                    header_presets: None,
                    extra: Map::new(),
                };
                write_json(&dest.join(PROJECT_FILE), &project)?;
                fs::remove_file(dest.join(FOLDER_FILE))?;
            }
            fs::remove_dir_all(&entry)?;
            if let Some(p) = &parent {
                let mut order = lib.child_ids(st, &p.id)?;
                let at = if at_original {
                    info.original_index
                        .map_or(order.len(), |i| i.max(0) as usize)
                } else {
                    order.len()
                };
                order.insert(at.min(order.len()), id.to_string());
                lib.write_order(p, &order)?;
            }
            Ok(())
        })?;
        self.node_in_tree(id)
    }

    /// Deletes one trash entry for good.
    pub fn trash_delete(&self, id: &str) -> AppResult<()> {
        self.mutate(|lib, st| {
            let (entry, _) = lib.trash_entry(id)?;
            lib.remove_entry(st, &entry)
        })
    }

    /// Deletes a trash entry and the version history of the documents in it
    /// (Phase 3 §2.3), unless a live document has the same id.
    fn remove_entry(&self, st: &State, entry: &Path) -> AppResult<()> {
        let ids = super::history::doc_ids_under(entry);
        fs::remove_dir_all(entry)?;
        for id in ids {
            let live = st.index.node(&id)?.is_some_and(|n| n.trashed_at.is_none());
            if !live {
                super::history::remove_doc(&self.root, &id)?;
                st.index
                    .conn
                    .execute("DELETE FROM history WHERE doc_id = ?1", [&id])?;
            }
        }
        Ok(())
    }

    /// Deletes everything in the Trash. Returns how many entries went.
    pub fn trash_empty(&self) -> AppResult<usize> {
        self.mutate(|lib, st| {
            let entries = lib.trash_entries();
            for (entry, _) in &entries {
                lib.remove_entry(st, entry)?;
            }
            Ok(entries.len())
        })
    }

    /// Deletes entries trashed more than `max_age` before `now` (spec §4.3).
    pub fn trash_purge(&self, now: DateTime<Utc>, max_age: Duration) -> AppResult<usize> {
        let cutoff = now - chrono::Duration::from_std(max_age).unwrap_or(chrono::TimeDelta::MAX);
        let old: Vec<PathBuf> = self
            .trash_entries()
            .into_iter()
            .filter(|(_, info)| {
                DateTime::parse_from_rfc3339(&info.trashed_at)
                    .is_ok_and(|t| t.with_timezone(&Utc) < cutoff)
            })
            .map(|(p, _)| p)
            .collect();
        if old.is_empty() {
            return Ok(0);
        }
        self.mutate(|lib, st| {
            for entry in &old {
                lib.remove_entry(st, entry)?;
            }
            Ok(old.len())
        })
    }

    /// A project's own header presets, or `None` to use the app-wide ones (spec §3).
    pub fn project_presets(&self, project_id: &str) -> AppResult<Option<HeaderPresets>> {
        let st = self.lock()?;
        let Some(row) = self
            .container(&st, project_id)?
            .filter(|r| r.kind == Kind::Project)
        else {
            return Ok(None);
        };
        let p: ProjectFile = read_json(&self.abs(&row).join(PROJECT_FILE))?;
        Ok(p.header_presets.and_then(|v| {
            serde_json::from_value::<HeaderPresets>(v)
                .ok()
                .filter(HeaderPresets::is_valid)
        }))
    }

    pub fn set_project_presets(
        &self,
        project_id: &str,
        presets: Option<HeaderPresets>,
    ) -> AppResult<()> {
        if presets.as_ref().is_some_and(|p| !p.is_valid()) {
            return Err(AppError::new(
                ErrorCode::SettingsInvalid,
                "Those heading styles aren't valid.",
            ));
        }
        self.mutate(|lib, st| {
            let row = lib
                .container(st, project_id)?
                .filter(|r| r.kind == Kind::Project)
                .ok_or_else(|| not_allowed("Only projects have their own heading styles."))?;
            let path = lib.abs(&row).join(PROJECT_FILE);
            let mut p: ProjectFile = read_json(&path)?;
            p.header_presets = presets.map(|h| serde_json::to_value(h).expect("serializes"));
            Ok(write_json(&path, &p)?)
        })
    }

    pub(super) fn live(&self, st: &State, id: &str) -> AppResult<NodeRow> {
        st.index
            .node(id)?
            .filter(|n| n.trashed_at.is_none())
            .ok_or_else(gone)
    }

    /// A project or folder to put things in; `None` for Unsorted.
    pub(super) fn container(&self, st: &State, id: &str) -> AppResult<Option<NodeRow>> {
        if id == UNSORTED_ID {
            return Ok(None);
        }
        let row = self.live(st, id)?;
        if row.kind == Kind::Document {
            return Err(not_allowed("Documents can't hold other items."));
        }
        Ok(Some(row))
    }

    /// Ids of a parent's children, in the order the tree shows them.
    pub(super) fn child_ids(&self, st: &State, parent_id: &str) -> AppResult<Vec<String>> {
        let rows = st.index.nodes()?;
        let tree = build_tree(&rows);
        let kids = if parent_id.is_empty() {
            tree
        } else {
            find(&tree, parent_id)
                .map(|n| n.children)
                .unwrap_or_default()
        };
        Ok(kids.into_iter().map(|n| n.id).collect())
    }

    pub(super) fn write_order(&self, parent: &NodeRow, order: &[String]) -> AppResult<()> {
        let dir = self.abs(parent);
        if parent.kind == Kind::Project {
            let path = dir.join(PROJECT_FILE);
            let mut p: ProjectFile = read_json(&path)?;
            p.order = order.to_vec();
            write_json(&path, &p)?;
        } else {
            let path = dir.join(FOLDER_FILE);
            let mut f: FolderFile = read_json(&path)?;
            f.order = order.to_vec();
            write_json(&path, &f)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::service::LibraryEvent;
    use std::collections::HashSet;
    use std::sync::{Arc, Mutex};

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

    fn defaults() -> NewDocDefaults {
        NewDocDefaults {
            font: "literata".into(),
            size: 18,
        }
    }

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-11-28T09:30:00Z")
            .unwrap()
            .with_timezone(&Utc)
    }

    fn project_file(root: &Path, dir: &str) -> ProjectFile {
        read_json(&root.join(dir).join(PROJECT_FILE)).unwrap()
    }

    fn folder_file(root: &Path, dir: &str) -> FolderFile {
        read_json(&root.join(dir).join(FOLDER_FILE)).unwrap()
    }

    fn child_names(node: &TreeNode) -> Vec<String> {
        node.children.iter().map(|c| c.name.clone()).collect()
    }

    /// A project "Essays" with documents A, B, C and a folder "Drafts".
    fn sample(f: &Fixture) -> (TreeNode, [TreeNode; 4]) {
        let p = f
            .lib
            .node_create(None, Kind::Project, "Essays", &defaults())
            .unwrap();
        let a = f
            .lib
            .node_create(Some(&p.id), Kind::Document, "A", &defaults())
            .unwrap();
        let b = f
            .lib
            .node_create(Some(&p.id), Kind::Document, "B", &defaults())
            .unwrap();
        let c = f
            .lib
            .node_create(Some(&p.id), Kind::Document, "C", &defaults())
            .unwrap();
        let d = f
            .lib
            .node_create(Some(&p.id), Kind::Folder, "Drafts", &defaults())
            .unwrap();
        (f.lib.node_in_tree(&p.id).unwrap(), [a, b, c, d])
    }

    #[test]
    fn create_writes_files_order_and_index() {
        let f = fixture();
        let (p, [a, b, c, d]) = sample(&f);
        assert_eq!(p.name, "Essays");
        assert_eq!(child_names(&p), ["A", "B", "C", "Drafts"]);
        let pf = project_file(&f.root, "Essays");
        assert_eq!(pf.id, p.id);
        assert_eq!(pf.order, [a.id, b.id, c.id, d.id.clone()]);
        assert_eq!(folder_file(&f.root, "Essays/Drafts").id, d.id);
        let inner = f
            .lib
            .node_create(Some(&d.id), Kind::Folder, "Deeper", &defaults())
            .unwrap();
        assert!(f.root.join("Essays/Drafts/Deeper/.folder.json").exists());
        assert_eq!(folder_file(&f.root, "Essays/Drafts").order, [inner.id]);
        assert!(
            f.events
                .lock()
                .unwrap()
                .iter()
                .any(|e| matches!(e, LibraryEvent::Changed { .. }))
        );
    }

    #[test]
    fn create_rejects_bad_names_and_places() {
        let f = fixture();
        let (p, [a, ..]) = sample(&f);
        for bad in ["", "  ", "..", " / "] {
            let err = f
                .lib
                .node_create(None, Kind::Project, bad, &defaults())
                .unwrap_err();
            assert_eq!(err.code, ErrorCode::NameInvalid, "{bad:?}");
        }
        let err = f
            .lib
            .node_create(Some(&a.id), Kind::Folder, "X", &defaults())
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::NotAllowed);
        let err = f
            .lib
            .node_create(Some(UNSORTED_ID), Kind::Folder, "X", &defaults())
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::NotAllowed);
        let again = f
            .lib
            .node_create(None, Kind::Project, "Essays", &defaults())
            .unwrap();
        assert_ne!(again.id, p.id);
        assert!(f.root.join("Essays (2)/.project.json").exists());
    }

    #[test]
    fn renaming_a_document_changes_only_its_title_and_file_name() {
        let f = fixture();
        let (_, [a, ..]) = sample(&f);
        let path = f.root.join("Essays/A.md");
        let body = format!("{}* not canonical  \n", fs::read_to_string(&path).unwrap());
        fs::write(&path, &body).unwrap();
        f.lib.refresh().unwrap();
        f.events.lock().unwrap().clear();

        let r = f.lib.node_rename(&a.id, "On Walking").unwrap();
        assert_eq!(r.node.name, "On Walking");
        assert!(!path.exists());
        let text = fs::read_to_string(f.root.join("Essays/On Walking.md")).unwrap();
        assert!(text.contains("title: On Walking\n"), "{text}");
        assert!(text.ends_with("* not canonical  \n"), "{text}");
        assert_eq!(
            r.hash.as_deref(),
            Some(scan::hash(text.as_bytes()).as_str())
        );
        let got = f.events.lock().unwrap();
        assert!(
            !got.iter()
                .any(|e| matches!(e, LibraryEvent::ChangedOnDisk { .. })),
            "{got:?}"
        );
    }

    #[test]
    fn rename_keeps_the_file_name_free_of_clashes() {
        let f = fixture();
        let (_, [a, b, ..]) = sample(&f);
        f.lib.node_rename(&b.id, "A").unwrap();
        assert!(f.root.join("Essays/A (2).md").exists());
        f.lib.node_rename(&b.id, "A").unwrap();
        assert!(
            f.root.join("Essays/A (2).md").exists(),
            "renaming to its own name keeps it"
        );
        let err = f.lib.node_rename(&a.id, "...").unwrap_err();
        assert_eq!(err.code, ErrorCode::NameInvalid);
        assert_eq!(
            f.lib.node_rename(UNSORTED_ID, "X").unwrap_err().code,
            ErrorCode::NotAllowed
        );
    }

    #[test]
    fn renaming_folders_and_projects_renames_the_folder() {
        let f = fixture();
        let (p, [.., d]) = sample(&f);
        f.lib.node_rename(&d.id, "Old drafts").unwrap();
        assert!(f.root.join("Essays/Old drafts/.folder.json").exists());
        let r = f.lib.node_rename(&p.id, "Essays: 2026").unwrap();
        assert_eq!(r.node.name, "Essays: 2026");
        assert_eq!(project_file(&f.root, "Essays: 2026").name, "Essays: 2026");
        assert_eq!(r.node.children.len(), 4);
    }

    #[test]
    fn move_reorders_within_a_parent() {
        let f = fixture();
        let (p, [a, b, c, d]) = sample(&f);
        f.lib.node_move(&c.id, &p.id, 0).unwrap();
        assert_eq!(
            project_file(&f.root, "Essays").order,
            [c.id.clone(), a.id.clone(), b.id.clone(), d.id.clone()]
        );
        f.lib.node_move(&c.id, &p.id, 99).unwrap();
        let tree = f.lib.node_in_tree(&p.id).unwrap();
        assert_eq!(child_names(&tree), ["A", "B", "Drafts", "C"]);
    }

    #[test]
    fn move_into_another_folder_renames_on_disk_and_updates_both_orders() {
        let f = fixture();
        let (p, [a, b, c, d]) = sample(&f);
        let other = f
            .lib
            .node_create(Some(&d.id), Kind::Document, "A", &defaults())
            .unwrap();
        f.lib.node_move(&a.id, &d.id, 0).unwrap();
        assert!(f.root.join("Essays/Drafts/A (2).md").exists());
        assert!(!f.root.join("Essays/A.md").exists());
        assert_eq!(
            project_file(&f.root, "Essays").order,
            [b.id, c.id, d.id.clone()]
        );
        assert_eq!(
            folder_file(&f.root, "Essays/Drafts").order,
            [a.id.clone(), other.id]
        );
        let drafts = f.lib.node_in_tree(&d.id).unwrap();
        assert_eq!(drafts.children[0].id, a.id);
        let essays = f.lib.node_in_tree(&p.id).unwrap();
        assert_eq!(essays.children.len(), 3);
    }

    #[test]
    fn move_between_projects_and_unsorted() {
        let f = fixture();
        let (_, [a, ..]) = sample(&f);
        f.lib.node_move(&a.id, UNSORTED_ID, 0).unwrap();
        assert!(f.root.join("A.md").exists());
        let tree = f.lib.tree().unwrap();
        assert!(
            tree.iter()
                .any(|n| n.id == UNSORTED_ID && n.children[0].id == a.id)
        );
        let novel = f
            .lib
            .node_create(None, Kind::Project, "Novel", &defaults())
            .unwrap();
        f.lib.node_move(&a.id, &novel.id, 0).unwrap();
        assert!(f.root.join("Novel/A.md").exists());
        assert!(!f.lib.tree().unwrap().iter().any(|n| n.id == UNSORTED_ID));
    }

    #[test]
    fn move_refuses_impossible_drops() {
        let f = fixture();
        let (p, [a, .., d]) = sample(&f);
        let inner = f
            .lib
            .node_create(Some(&d.id), Kind::Folder, "Inner", &defaults())
            .unwrap();
        f.lib.doc_create(UNSORTED_ID, "Loose", &defaults()).unwrap();
        for (id, to) in [
            (d.id.as_str(), d.id.as_str()),
            (d.id.as_str(), inner.id.as_str()),
            (p.id.as_str(), inner.id.as_str()),
            (d.id.as_str(), UNSORTED_ID),
            (p.id.as_str(), UNSORTED_ID),
            (UNSORTED_ID, p.id.as_str()),
            (p.id.as_str(), a.id.as_str()),
            (p.id.as_str(), ""),
            (a.id.as_str(), ""),
        ] {
            let err = f.lib.node_move(id, to, 0).unwrap_err();
            assert_eq!(err.code, ErrorCode::NotAllowed, "{id} → {to:?}");
        }
        assert!(f.root.join("Essays/Drafts/Inner").is_dir());
    }

    #[test]
    fn a_project_moved_into_a_folder_becomes_a_folder_and_back() {
        let f = fixture();
        let (_, [.., d]) = sample(&f);
        let novel = f
            .lib
            .node_create(None, Kind::Project, "Novel", &defaults())
            .unwrap();
        let ch = f
            .lib
            .node_create(Some(&novel.id), Kind::Document, "Ch 1", &defaults())
            .unwrap();
        let mut presets = HeaderPresets::default();
        presets.h1.numbered = true;
        f.lib.set_project_presets(&novel.id, Some(presets)).unwrap();

        f.lib.node_move(&novel.id, &d.id, 0).unwrap();
        assert!(!f.root.join("Novel").exists());
        let folder = folder_file(&f.root, "Essays/Drafts/Novel");
        assert_eq!(folder.id, novel.id);
        assert_eq!(folder.order, std::slice::from_ref(&ch.id));
        assert!(!f.root.join("Essays/Drafts/Novel/.project.json").exists());
        assert_eq!(
            folder_file(&f.root, "Essays/Drafts").order,
            std::slice::from_ref(&novel.id)
        );
        let moved = f.lib.node_in_tree(&novel.id).unwrap();
        assert_eq!(moved.kind, Kind::Folder);
        assert_eq!(moved.children[0].id, ch.id);

        f.lib.node_move(&novel.id, "", 0).unwrap();
        let back = project_file(&f.root, "Novel");
        assert_eq!(back.id, novel.id);
        assert_eq!(back.order, [ch.id]);
        assert_eq!(
            back.header_presets, None,
            "heading styles don't survive being a folder"
        );
        assert!(folder_file(&f.root, "Essays/Drafts").order.is_empty());
        assert_eq!(f.lib.node_in_tree(&novel.id).unwrap().kind, Kind::Project);
    }

    #[test]
    fn a_failed_move_leaves_the_index_matching_the_disk() {
        let f = fixture();
        let (_, [a, .., d]) = sample(&f);
        // Break the target folder's order file so the order write fails after the rename.
        fs::write(f.root.join("Essays/Drafts/.folder.json"), "{ broken").unwrap();
        assert!(f.lib.node_move(&a.id, &d.id, 0).is_err());
        let (rows, _) = f.lib.dump();
        let row = rows.iter().find(|r| r.id == a.id).unwrap();
        assert!(f.root.join(&row.rel_path).exists(), "{}", row.rel_path);
    }

    #[test]
    fn duplicate_gives_new_ids_throughout() {
        let f = fixture();
        let (p, [a, .., d]) = sample(&f);
        let inner_doc = f
            .lib
            .node_create(Some(&d.id), Kind::Document, "Inside", &defaults())
            .unwrap();
        let inner_folder = f
            .lib
            .node_create(Some(&d.id), Kind::Folder, "Sub", &defaults())
            .unwrap();
        f.lib
            .node_create(Some(&inner_folder.id), Kind::Document, "Deep", &defaults())
            .unwrap();

        let copy = f.lib.node_duplicate(&a.id).unwrap();
        assert_eq!(copy.name, "A (copy)");
        assert_ne!(copy.id, a.id);
        let order = project_file(&f.root, "Essays").order;
        assert_eq!(order[1], copy.id, "placed after the original");

        let pcopy = f.lib.node_duplicate(&p.id).unwrap();
        assert_eq!(pcopy.name, "Essays (copy)");
        assert!(f.root.join("Essays (copy)/Drafts/Sub/Deep.md").exists());
        let (rows, _) = f.lib.dump();
        let ids: HashSet<_> = rows.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids.len(), rows.len(), "every id is unique");
        let copied_drafts = pcopy.children.iter().find(|c| c.name == "Drafts").unwrap();
        assert_ne!(copied_drafts.id, d.id);
        assert_eq!(
            child_names(copied_drafts),
            ["Inside", "Sub"],
            "order is kept with the new ids"
        );
        let new_folder = folder_file(&f.root, "Essays (copy)/Drafts");
        assert!(!new_folder.order.contains(&inner_doc.id));
        assert_eq!(new_folder.order.len(), 2);
    }

    #[test]
    fn trash_and_restore_round_trip() {
        let f = fixture();
        let (p, [a, b, c, d]) = sample(&f);
        f.lib.node_trash(&b.id, now()).unwrap();
        let entry = f
            .root
            .join(".wop/trash")
            .join(format!("2026-11-28T09-30-00Z__{}", b.id));
        assert!(entry.join("B.md").exists());
        let info: TrashFile = read_json(&entry.join(TRASH_FILE)).unwrap();
        assert_eq!(info.original_parent_id.as_deref(), Some(p.id.as_str()));
        assert_eq!(info.original_index, Some(1));
        assert_eq!(info.original_rel_path, "Essays/B.md");
        assert_eq!(info.trashed_at, "2026-11-28T09:30:00Z");
        assert_eq!(
            project_file(&f.root, "Essays").order,
            [a.id.clone(), c.id.clone(), d.id.clone()]
        );
        assert!(f.lib.search("B", 5).unwrap().iter().all(|h| h.id != b.id));
        let (rows, _) = f.lib.dump();
        assert!(rows.iter().any(|r| r.id == b.id && r.trashed_at.is_some()));
        let items = f.lib.trash_list().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].name, "B");

        let restored = f.lib.trash_restore(&b.id).unwrap();
        assert_eq!(restored.id, b.id);
        assert!(f.root.join("Essays/B.md").exists());
        assert!(!entry.exists());
        assert_eq!(
            child_names(&f.lib.node_in_tree(&p.id).unwrap()),
            ["A", "B", "C", "Drafts"]
        );
        assert!(f.lib.trash_list().unwrap().is_empty());
    }

    #[test]
    fn trash_entries_whose_files_are_gone_are_not_listed() {
        let f = fixture();
        let (_, [_, b, c, _]) = sample(&f);
        f.lib.node_trash(&b.id, now()).unwrap();
        f.lib.node_trash(&c.id, now()).unwrap();
        let entry = f
            .root
            .join(".wop/trash")
            .join(format!("2026-11-28T09-30-00Z__{}", b.id));
        fs::remove_file(entry.join("B.md")).unwrap();
        let items = f.lib.trash_list().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, c.id);
        assert!(f.lib.trash_restore(&b.id).is_err());
    }

    #[test]
    fn restore_goes_to_the_project_root_when_the_parent_is_gone() {
        let f = fixture();
        let (p, [.., d]) = sample(&f);
        let doc = f
            .lib
            .node_create(Some(&d.id), Kind::Document, "Inside", &defaults())
            .unwrap();
        f.lib.node_trash(&doc.id, now()).unwrap();
        f.lib.node_trash(&d.id, now()).unwrap();
        f.lib.trash_delete(&d.id).unwrap();
        f.lib.trash_restore(&doc.id).unwrap();
        assert!(f.root.join("Essays/Inside.md").exists());
        let tree = f.lib.node_in_tree(&p.id).unwrap();
        assert_eq!(tree.children.last().unwrap().id, doc.id);
    }

    #[test]
    fn restore_falls_back_to_unsorted_and_new_projects() {
        let f = fixture();
        let (p, [a, .., d]) = sample(&f);
        f.lib.node_trash(&a.id, now()).unwrap();
        f.lib.node_trash(&d.id, now()).unwrap();
        f.lib.node_trash(&p.id, now()).unwrap();
        f.lib.trash_delete(&p.id).unwrap();
        f.lib.trash_restore(&a.id).unwrap();
        assert!(f.root.join("A.md").exists());
        let folder = f.lib.trash_restore(&d.id).unwrap();
        assert_eq!(folder.kind, Kind::Project);
        assert_eq!(folder.id, d.id, "the folder keeps its id as a project");
        assert!(f.root.join("Drafts/.project.json").exists());
        assert!(!f.root.join("Drafts/.folder.json").exists());
    }

    #[test]
    fn a_trashed_project_comes_back_whole() {
        let f = fixture();
        let (p, _) = sample(&f);
        f.lib.node_trash(&p.id, now()).unwrap();
        assert!(f.lib.tree().unwrap().is_empty());
        let back = f.lib.trash_restore(&p.id).unwrap();
        assert_eq!(child_names(&back), ["A", "B", "C", "Drafts"]);
    }

    #[test]
    fn purge_deletes_only_entries_older_than_30_days() {
        let f = fixture();
        let (_, [a, b, ..]) = sample(&f);
        let old = now() - chrono::Duration::days(31);
        f.lib.node_trash(&a.id, old).unwrap();
        f.lib
            .node_trash(&b.id, now() - chrono::Duration::days(29))
            .unwrap();
        assert_eq!(f.lib.trash_purge(now(), TRASH_MAX_AGE).unwrap(), 1);
        let left: Vec<_> = f
            .lib
            .trash_list()
            .unwrap()
            .into_iter()
            .map(|t| t.id)
            .collect();
        assert_eq!(left, [b.id]);
        let (rows, _) = f.lib.dump();
        assert!(
            !rows.iter().any(|r| r.id == a.id),
            "purged documents leave the index"
        );
        assert_eq!(f.lib.trash_purge(now(), TRASH_MAX_AGE).unwrap(), 0);
    }

    #[test]
    fn empty_trash_removes_everything() {
        let f = fixture();
        let (_, [a, b, ..]) = sample(&f);
        f.lib.node_trash(&a.id, now()).unwrap();
        f.lib.node_trash(&b.id, now()).unwrap();
        assert_eq!(f.lib.trash_empty().unwrap(), 2);
        assert!(f.lib.trash_list().unwrap().is_empty());
        assert!(
            fs::read_dir(f.root.join(".wop/trash"))
                .unwrap()
                .next()
                .is_none()
        );
    }

    #[test]
    fn unsorted_cant_be_trashed_or_duplicated() {
        let f = fixture();
        f.lib.doc_create(UNSORTED_ID, "Loose", &defaults()).unwrap();
        for err in [
            f.lib.node_trash(UNSORTED_ID, now()).unwrap_err(),
            f.lib.node_duplicate(UNSORTED_ID).unwrap_err(),
        ] {
            assert_eq!(err.code, ErrorCode::NotAllowed);
        }
    }

    #[test]
    fn project_presets_are_stored_in_the_project_file() {
        let f = fixture();
        let (p, [a, ..]) = sample(&f);
        assert_eq!(f.lib.project_presets(&p.id).unwrap(), None);
        let mut presets = HeaderPresets::default();
        presets.h1.numbered = true;
        f.lib.set_project_presets(&p.id, Some(presets)).unwrap();
        assert_eq!(f.lib.project_presets(&p.id).unwrap(), Some(presets));
        let raw = project_file(&f.root, "Essays").header_presets.unwrap();
        assert_eq!(raw["h1"]["numbered"], serde_json::json!(true));
        f.lib.set_project_presets(&p.id, None).unwrap();
        assert_eq!(project_file(&f.root, "Essays").header_presets, None);
        assert_eq!(
            f.lib.set_project_presets(&a.id, None).unwrap_err().code,
            ErrorCode::NotAllowed
        );
        presets.h2.weight = 1;
        assert!(f.lib.set_project_presets(&p.id, Some(presets)).is_err());
    }

    #[test]
    fn a_folder_can_choose_the_document_that_counts_for_it() {
        let f = fixture();
        let (p, [a, .., d]) = sample(&f);
        let inside = f
            .lib
            .node_create(Some(&d.id), Kind::Document, "Final", &defaults())
            .unwrap();
        f.lib.set_count_doc(&p.id, Some(&inside.id)).unwrap();
        f.lib.set_count_doc(&d.id, Some(&inside.id)).unwrap();
        assert_eq!(
            f.lib.node_in_tree(&p.id).unwrap().count_doc,
            Some(inside.id.clone())
        );
        assert_eq!(
            f.lib.node_in_tree(&d.id).unwrap().count_doc,
            Some(inside.id.clone())
        );
        assert_eq!(
            project_file(&f.root, "Essays").extra["count_doc"],
            serde_json::json!(inside.id)
        );
        // Kept when the folder becomes a project.
        f.lib.node_move(&d.id, "", 0).unwrap();
        assert_eq!(
            f.lib.node_in_tree(&d.id).unwrap().count_doc,
            Some(inside.id.clone())
        );
        assert_eq!(
            f.lib.set_count_doc(&d.id, Some(&a.id)).unwrap_err().code,
            ErrorCode::NotAllowed,
            "a document from elsewhere"
        );
        f.lib.set_count_doc(&d.id, None).unwrap();
        assert_eq!(f.lib.node_in_tree(&d.id).unwrap().count_doc, None);
    }

    #[test]
    fn tree_nodes_carry_the_latest_modified_time() {
        let f = fixture();
        let (p, [a, ..]) = sample(&f);
        let tree = f.lib.node_in_tree(&p.id).unwrap();
        let newest = tree.children.iter().map(|c| c.modified).max().unwrap();
        assert!(tree.modified >= newest);
        let doc = tree.children.iter().find(|c| c.id == a.id).unwrap();
        let mtime = fs::metadata(f.root.join("Essays/A.md"))
            .unwrap()
            .modified()
            .unwrap()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        assert_eq!(doc.modified, mtime);
    }
}
