//! Restoring a document or a project from a backup snapshot's `library/`
//! folder into the open library (Phase 3 spec §5).

use super::history::{self, Reason};
use super::index::Kind;
use super::scan::{FOLDER_FILE, PROJECT_FILE, UNSORTED_ID};
use super::service::{Library, TreeNode};
use super::tree::{Place, TRASH_FILE, TrashFile, copy_tree_keeping, read_json, write_json};
use super::{frontmatter, names, safe_write};
use crate::error::{AppError, AppResult, ErrorCode};
use chrono::{DateTime, Utc};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

fn not_in_snapshot() -> AppError {
    AppError::new(ErrorCode::DocNotFound, "That item isn't in this backup.")
}

/// Rejects paths that would leave the snapshot folder.
fn inside(snap_lib: &Path, rel: &str) -> AppResult<PathBuf> {
    let p = Path::new(rel);
    let safe = p
        .components()
        .all(|c| matches!(c, std::path::Component::Normal(_)));
    if !safe || rel.is_empty() {
        return Err(not_in_snapshot());
    }
    let abs = snap_lib.join(p);
    if !abs.exists() {
        return Err(not_in_snapshot());
    }
    Ok(abs)
}

fn front_id(source: &str) -> Option<String> {
    frontmatter::split(source)
        .yaml
        .and_then(frontmatter::parse)
        .and_then(|m| m.id)
}

fn front_title(source: &str) -> Option<String> {
    frontmatter::split(source)
        .yaml
        .and_then(frontmatter::parse)
        .and_then(|m| m.title)
}

/// The id in a project's or folder's file.
fn container_id(dir: &Path) -> Option<String> {
    [PROJECT_FILE, FOLDER_FILE].iter().find_map(|f| {
        read_json::<serde_json::Value>(&dir.join(f))
            .ok()?
            .get("id")?
            .as_str()
            .map(str::to_string)
    })
}

fn label(day: DateTime<Utc>) -> String {
    day.with_timezone(&chrono::Local)
        .format("%Y-%m-%d")
        .to_string()
}

/// How a restored item goes in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    Copy,
    Replace,
}

impl Library {
    fn live_doc(&self, id: &str) -> AppResult<bool> {
        Ok(self
            .lock()?
            .index
            .node(id)?
            .is_some_and(|n| n.kind == Kind::Document && n.trashed_at.is_none()))
    }

    /// Copies a snapshot's history for `old` into `new` and indexes it.
    fn bring_history(&self, snap_lib: &Path, old: &str, new: &str) -> AppResult<()> {
        history::merge_from(snap_lib, old, &self.root, new)?;
        let st = self.lock()?;
        for e in history::scan_doc(&self.root, new) {
            st.index.history_insert(&e)?;
        }
        Ok(())
    }

    /// A document, restored as a copy (spec §5): it keeps its id unless that's
    /// taken, and goes next to the current document or in its original folder.
    pub fn restore_doc_copy(
        &self,
        snap_lib: &Path,
        rel: &str,
        taken_on: DateTime<Utc>,
    ) -> AppResult<TreeNode> {
        let abs = inside(snap_lib, rel)?;
        let md = fs::read_to_string(&abs)?;
        let old = front_id(&md);
        let base = front_title(&md).unwrap_or_else(|| super::scan::stem(&abs));
        let current = match &old {
            Some(id) => self.live_doc(id)?,
            None => false,
        };
        let parent = abs.parent().and_then(container_id);
        let parent_live = match &parent {
            Some(p) => self
                .lock()?
                .index
                .node(p)?
                .is_some_and(|n| n.kind != Kind::Document && n.trashed_at.is_none()),
            None => false,
        };
        let (place, title) = match (&old, current) {
            (Some(id), true) => (
                Place::After(id),
                format!("{base} (restored {})", label(taken_on)),
            ),
            _ if parent_live => (Place::In(parent.as_deref().unwrap_or(UNSORTED_ID)), base),
            _ => (Place::In(UNSORTED_ID), base),
        };
        let node = self.doc_insert(place, &title, &md, old.as_deref())?;
        if let Some(old) = &old {
            self.bring_history(snap_lib, old, &node.id)?;
        }
        Ok(node)
    }

    /// A document, restored over the current one after a `before-restore`
    /// snapshot. The rescan reports it as an outside edit, so it counts
    /// toward goals and the editor reloads it.
    pub fn restore_doc_replace(
        &self,
        snap_lib: &Path,
        rel: &str,
        now: DateTime<Utc>,
    ) -> AppResult<TreeNode> {
        let abs = inside(snap_lib, rel)?;
        let md = fs::read_to_string(&abs)?;
        let id = front_id(&md)
            .filter(|id| self.live_doc(id).unwrap_or(false))
            .ok_or_else(|| {
                AppError::new(
                    ErrorCode::NotAllowed,
                    "This document isn't in the library any more. Restore it as a copy.",
                )
            })?;
        self.history_take(&id, Reason::BeforeRestore, None, None, now)?;
        self.mutate(|lib, st| {
            let row = lib.live(st, &id)?;
            safe_write(
                &lib.root.join(&row.rel_path),
                frontmatter::set_id(&md, &id).as_bytes(),
            )?;
            Ok(())
        })?;
        self.bring_history(snap_lib, &id, &id)?;
        self.node_in_tree(&id)
    }

    /// A project, restored as "Name (restored 2026-11-20)", keeping every id
    /// that's still free.
    pub fn restore_project_copy(
        &self,
        snap_lib: &Path,
        rel: &str,
        taken_on: DateTime<Utc>,
    ) -> AppResult<TreeNode> {
        let src = inside(snap_lib, rel)?;
        let name = project_name(&src);
        self.put_project(
            snap_lib,
            &src,
            &format!("{name} (restored {})", label(taken_on)),
        )
    }

    /// A project, restored in place of the current one, which goes to the
    /// Trash first (with new ids, so the restored items keep theirs).
    pub fn restore_project_replace(
        &self,
        snap_lib: &Path,
        rel: &str,
        now: DateTime<Utc>,
    ) -> AppResult<TreeNode> {
        let src = inside(snap_lib, rel)?;
        let id = container_id(&src).ok_or_else(not_in_snapshot)?;
        let live = self
            .lock()?
            .index
            .node(&id)?
            .is_some_and(|n| n.kind == Kind::Project && n.trashed_at.is_none());
        if live {
            self.node_trash(&id, now)?;
            self.reid_trash_entry(&id)?;
        }
        self.put_project(snap_lib, &src, &project_name(&src))
    }

    fn put_project(&self, snap_lib: &Path, src: &Path, name: &str) -> AppResult<TreeNode> {
        let base = names::sanitize(name)
            .ok_or_else(|| AppError::new(ErrorCode::NameInvalid, "That name can't be used."))?;
        let mut taken: HashSet<String> = HashSet::new();
        for n in self.lock()?.index.nodes()? {
            taken.insert(n.id);
        }
        let docs = history::doc_ids_under(src);
        let (project_id, ids) = self.mutate(|lib, _| {
            let dest = lib.root.join(names::unique_name(&lib.root, &base, ""));
            let ids = copy_tree_keeping(src, &dest, |id| !taken.contains(id))?;
            let json = dest.join(PROJECT_FILE);
            let mut value: serde_json::Value = read_json(&json)?;
            value["name"] = name.into();
            write_json(&json, &value)?;
            let id = value["id"].as_str().unwrap_or_default().to_string();
            Ok((id, ids))
        })?;
        for old in docs {
            let new = ids.get(&old).cloned().unwrap_or_else(|| old.clone());
            self.bring_history(snap_lib, &old, &new)?;
        }
        self.node_in_tree(&project_id)
    }

    /// Gives a trashed item, and everything in it, new ids.
    fn reid_trash_entry(&self, id: &str) -> AppResult<()> {
        let (entry, mut info): (PathBuf, TrashFile) = self.trash_entry(id)?;
        self.mutate(|_, _| {
            let item = fs::read_dir(&entry)?
                .flatten()
                .map(|e| e.path())
                .find(|p| p.file_name().is_some_and(|n| n != TRASH_FILE))
                .ok_or_else(not_in_snapshot)?;
            let tmp = entry.join(".reid");
            let ids = copy_tree_keeping(&item, &tmp, |_| false)?;
            fs::remove_dir_all(&item)?;
            fs::rename(&tmp, &item)?;
            if let Some(new) = ids.get(id) {
                info.id = new.clone();
                write_json(&entry.join(TRASH_FILE), &info)?;
            }
            Ok(())
        })
    }
}

fn project_name(dir: &Path) -> String {
    read_json::<serde_json::Value>(&dir.join(PROJECT_FILE))
        .ok()
        .and_then(|v| v.get("name")?.as_str().map(str::to_string))
        .unwrap_or_else(|| {
            dir.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::service::NewDocDefaults;
    use std::sync::Arc;

    const DOC: &str = "7c1e9a52-5a2f-4b8e-9c1d-3f0b2a4e6d81";

    struct F {
        _dir: tempfile::TempDir,
        root: PathBuf,
        lib: Arc<Library>,
        snap: tempfile::TempDir,
    }

    /// A library with one project and document, and a copy of it as a backup.
    fn fixture() -> F {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("lib");
        crate::library::create(&root).unwrap();
        let lib = Library::open(&root, "dev", Arc::new(|_| {})).unwrap();
        let p = lib
            .node_create(
                None,
                Kind::Project,
                "Essays",
                &NewDocDefaults {
                    font: "inter".into(),
                    size: 18,
                },
            )
            .unwrap();
        fs::write(
            root.join("Essays/On Walking.md"),
            format!("---\nid: {DOC}\ntitle: On Walking\n---\n\nOld words\n"),
        )
        .unwrap();
        lib.refresh().unwrap();
        let _ = p;
        lib.history_take(DOC, Reason::Manual, Some("first".into()), None, Utc::now())
            .unwrap();
        let snap = tempfile::tempdir().unwrap();
        crate::backup::files::copy_tree(&root, snap.path()).unwrap();
        F {
            _dir: dir,
            root,
            lib,
            snap,
        }
    }

    fn body(root: &Path, rel: &str) -> String {
        fs::read_to_string(root.join(rel)).unwrap()
    }

    #[test]
    fn a_document_deleted_with_rm_comes_back_with_its_id_and_history() {
        let f = fixture();
        fs::remove_file(f.root.join("Essays/On Walking.md")).unwrap();
        history::remove_doc(&f.root, DOC).unwrap();
        f.lib.refresh().unwrap();
        let node = f
            .lib
            .restore_doc_copy(f.snap.path(), "Essays/On Walking.md", Utc::now())
            .unwrap();
        assert_eq!(node.id, DOC);
        assert_eq!(node.name, "On Walking");
        assert!(body(&f.root, "Essays/On Walking.md").contains("Old words"));
        let h = f.lib.history_list(DOC).unwrap();
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].name.as_deref(), Some("first"));
    }

    #[test]
    fn a_copy_next_to_the_current_document_gets_a_new_id() {
        let f = fixture();
        let node = f
            .lib
            .restore_doc_copy(f.snap.path(), "Essays/On Walking.md", Utc::now())
            .unwrap();
        assert_ne!(node.id, DOC);
        assert!(
            node.name.starts_with("On Walking (restored "),
            "{}",
            node.name
        );
        let project = &f.lib.tree().unwrap()[0];
        let kids: Vec<&str> = project.children.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(kids, vec![DOC, node.id.as_str()]);
        assert_eq!(f.lib.history_list(&node.id).unwrap().len(), 1);
    }

    #[test]
    fn replacing_a_document_keeps_a_before_restore_snapshot() {
        let f = fixture();
        fs::write(
            f.root.join("Essays/On Walking.md"),
            format!("---\nid: {DOC}\ntitle: On Walking\n---\n\nNew words\n"),
        )
        .unwrap();
        f.lib.refresh().unwrap();
        f.lib
            .restore_doc_replace(f.snap.path(), "Essays/On Walking.md", Utc::now())
            .unwrap();
        assert!(body(&f.root, "Essays/On Walking.md").contains("Old words"));
        let h = f.lib.history_list(DOC).unwrap();
        assert!(h.iter().any(|e| e.reason == Reason::BeforeRestore));
        let before = h
            .iter()
            .find(|e| e.reason == Reason::BeforeRestore)
            .unwrap();
        assert!(
            history::read(&f.root, before)
                .unwrap()
                .contains("New words")
        );
    }

    #[test]
    fn a_project_copy_keeps_free_ids_and_renames() {
        let f = fixture();
        let original = f.lib.tree().unwrap()[0].id.clone();
        fs::remove_file(f.root.join("Essays/On Walking.md")).unwrap();
        f.lib.refresh().unwrap();
        let node = f
            .lib
            .restore_project_copy(f.snap.path(), "Essays", Utc::now())
            .unwrap();
        assert!(node.name.starts_with("Essays (restored "), "{}", node.name);
        // The project's id is taken by the current project; the document's isn't.
        assert_ne!(node.id, original);
        assert_eq!(node.children[0].id, DOC);
        assert_eq!(f.lib.history_list(DOC).unwrap().len(), 1);
    }

    #[test]
    fn replacing_a_project_trashes_the_current_one_and_keeps_ids() {
        let f = fixture();
        let original = f.lib.tree().unwrap()[0].id.clone();
        fs::write(f.root.join("Essays/Extra.md"), "Added later\n").unwrap();
        f.lib.refresh().unwrap();
        let node = f
            .lib
            .restore_project_replace(f.snap.path(), "Essays", Utc::now())
            .unwrap();
        assert_eq!(node.id, original);
        assert_eq!(node.name, "Essays");
        assert_eq!(node.children.len(), 1);
        assert_eq!(node.children[0].id, DOC);
        let trash = f.lib.trash_list().unwrap();
        assert_eq!(trash.len(), 1);
        assert_ne!(trash[0].id, original);
        assert_eq!(f.lib.history_list(DOC).unwrap().len(), 1);
    }

    #[test]
    fn paths_outside_the_snapshot_are_refused() {
        let f = fixture();
        for bad in [
            "../lib/Essays/On Walking.md",
            "/etc/passwd",
            "",
            "Essays/../../x",
        ] {
            assert!(
                f.lib
                    .restore_doc_copy(f.snap.path(), bad, Utc::now())
                    .is_err(),
                "{bad}"
            );
        }
    }
}
