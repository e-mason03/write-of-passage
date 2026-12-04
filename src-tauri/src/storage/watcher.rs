//! Notices edits made outside the app (Phase 1 spec §7.6).

use super::is_temp_name;
use super::service::{Library, LibraryEvent};
use notify::{Config, Event, EventKind, PollWatcher, RecommendedWatcher, RecursiveMode, Watcher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const DEBOUNCE: Duration = Duration::from_millis(300);
pub const POLL_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// inotify, falling back to polling every 5 seconds at the watch limit.
    Native,
    Polling(Duration),
}

enum Backend {
    Native(Arc<Mutex<RecommendedWatcher>>),
    Polling(#[allow(dead_code)] PollWatcher),
}

/// Stops watching when dropped.
pub struct LibraryWatcher {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    _backend: Backend,
    pub polling: bool,
}

impl Drop for LibraryWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn hidden(name: &str) -> bool {
    name.starts_with('.')
}

/// Watches the root itself and each project folder, so `.wop/` is never watched.
fn watch_native(w: &mut RecommendedWatcher, root: &Path) -> notify::Result<()> {
    w.watch(root, RecursiveMode::NonRecursive)?;
    for entry in std::fs::read_dir(root)?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
        if is_dir && !hidden(&name) {
            w.watch(&entry.path(), RecursiveMode::Recursive)?;
        }
    }
    Ok(())
}

/// Whether a changed path can affect the library: not in `.wop/`, not a temp file.
fn relevant(root: &Path, path: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(root) else {
        return false;
    };
    let first = rel
        .components()
        .next()
        .map(|c| c.as_os_str().to_string_lossy().into_owned());
    if first.as_deref() == Some(crate::library::MARKER_DIR) {
        return false;
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    !is_temp_name(&name)
}

pub fn start(lib: Arc<Library>, mode: Mode) -> notify::Result<LibraryWatcher> {
    let root = lib.root().to_path_buf();
    let (tx, rx) = mpsc::channel::<notify::Result<Event>>();
    let polling = |interval: Duration, tx| -> notify::Result<Backend> {
        let mut w = PollWatcher::new(tx, Config::default().with_poll_interval(interval))?;
        w.watch(&root, RecursiveMode::Recursive)?;
        Ok(Backend::Polling(w))
    };
    let backend = match mode {
        Mode::Polling(interval) => polling(interval, tx)?,
        Mode::Native => {
            let mut w = RecommendedWatcher::new(tx.clone(), Config::default())?;
            match watch_native(&mut w, &root) {
                Ok(()) => Backend::Native(Arc::new(Mutex::new(w))),
                Err(e) if matches!(e.kind, notify::ErrorKind::MaxFilesWatch) => {
                    tracing::warn!("inotify watch limit reached; polling every 5 seconds");
                    drop(w);
                    let b = polling(POLL_INTERVAL, tx)?;
                    lib.notify(LibraryEvent::WatchPolling);
                    b
                }
                Err(e) => return Err(e),
            }
        }
    };
    let is_polling = matches!(backend, Backend::Polling(_));
    let native = match &backend {
        Backend::Native(w) => Some(w.clone()),
        Backend::Polling(_) => None,
    };
    let stop = Arc::new(AtomicBool::new(false));
    let thread = {
        let stop = stop.clone();
        std::thread::Builder::new()
            .name("library-watcher".into())
            .spawn(move || run(lib, root, rx, stop, native))
            .map_err(notify::Error::io)?
    };
    Ok(LibraryWatcher {
        stop,
        thread: Some(thread),
        _backend: backend,
        polling: is_polling,
    })
}

fn run(
    lib: Arc<Library>,
    root: PathBuf,
    rx: mpsc::Receiver<notify::Result<Event>>,
    stop: Arc<AtomicBool>,
    native: Option<Arc<Mutex<RecommendedWatcher>>>,
) {
    let handle = |ev: notify::Result<Event>| -> bool {
        let Ok(ev) = ev else { return false };
        // Opening or reading isn't a change, and every rescan opens the
        // folders, so counting it would rescan forever.
        if matches!(ev.kind, EventKind::Access(_)) {
            return false;
        }
        tracing::debug!(kind = ?ev.kind, paths = ?ev.paths, "watch event");
        if let (Some(w), EventKind::Create(_)) = (&native, &ev.kind) {
            for p in &ev.paths {
                let top_level = p.parent() == Some(root.as_path());
                let name = p
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if top_level
                    && p.is_dir()
                    && !hidden(&name)
                    && let Ok(mut w) = w.lock()
                    && let Err(e) = w.watch(p, RecursiveMode::Recursive)
                {
                    tracing::warn!(error = %e, "couldn't watch a new project folder");
                }
            }
        }
        ev.paths.iter().any(|p| relevant(&root, p))
    };
    while !stop.load(Ordering::Relaxed) {
        let pending = match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(ev) => handle(ev),
            Err(RecvTimeoutError::Timeout) => false,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        if !pending {
            continue;
        }
        // Wait until things go quiet, so one save or copy is one scan. Only
        // relevant events restart the wait (`.wop/` writes don't).
        let mut quiet_at = Instant::now() + DEBOUNCE;
        loop {
            let wait = quiet_at.saturating_duration_since(Instant::now());
            if wait.is_zero() {
                break;
            }
            match rx.recv_timeout(wait) {
                Ok(ev) => {
                    if handle(ev) {
                        quiet_at = Instant::now() + DEBOUNCE;
                    }
                }
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        if let Err(e) = lib.refresh() {
            tracing::warn!(error = %e, "rescan after a file change failed");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::ast::{Block, DocBody, Inline, Paragraph};
    use crate::storage::service::NewDocDefaults;
    use std::fs;
    use std::time::Instant;

    type Events = Arc<Mutex<Vec<LibraryEvent>>>;

    fn setup() -> (tempfile::TempDir, Arc<Library>, Events) {
        let dir = tempfile::tempdir().unwrap();
        crate::library::create(dir.path()).unwrap();
        fs::create_dir(dir.path().join("Essays")).unwrap();
        fs::write(dir.path().join("Essays/a.md"), "One\n").unwrap();
        let events: Events = Arc::default();
        let sink = events.clone();
        let lib = Library::open(
            dir.path(),
            "dev",
            Arc::new(move |e| sink.lock().unwrap().push(e)),
        )
        .unwrap();
        lib.refresh().unwrap();
        events.lock().unwrap().clear();
        (dir, lib, events)
    }

    /// Waits up to `limit` for an event matching `pred`.
    fn wait_for(events: &Events, limit: Duration, pred: impl Fn(&LibraryEvent) -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed() < limit {
            if events.lock().unwrap().iter().any(&pred) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    const SECOND: Duration = Duration::from_secs(1);

    fn changed(e: &LibraryEvent) -> bool {
        matches!(e, LibraryEvent::Changed { .. })
    }

    #[test]
    fn external_writes_deletes_and_renames_show_up_within_a_second() {
        let (dir, lib, events) = setup();
        let _w = start(lib.clone(), Mode::Native).unwrap();
        let root = dir.path();

        fs::write(root.join("Essays/b.md"), "Two words\n").unwrap();
        assert!(wait_for(&events, SECOND, changed), "write");
        assert!(lib.search("words", 5).unwrap().len() == 1);

        events.lock().unwrap().clear();
        fs::write(root.join("Essays/a.md"), "One changed\n").unwrap();
        assert!(
            wait_for(&events, SECOND, |e| matches!(
                e,
                LibraryEvent::ChangedOnDisk { .. }
            )),
            "edit"
        );

        events.lock().unwrap().clear();
        fs::remove_file(root.join("Essays/b.md")).unwrap();
        assert!(
            wait_for(&events, SECOND, |e| matches!(
                e,
                LibraryEvent::Removed { .. }
            )),
            "delete"
        );

        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("in.md"), "Moved in\n").unwrap();
        events.lock().unwrap().clear();
        fs::rename(outside.path().join("in.md"), root.join("Essays/in.md")).unwrap();
        assert!(wait_for(&events, SECOND, changed), "rename in");

        events.lock().unwrap().clear();
        fs::rename(root.join("Essays/in.md"), outside.path().join("out.md")).unwrap();
        assert!(
            wait_for(&events, SECOND, |e| matches!(
                e,
                LibraryEvent::Removed { .. }
            )),
            "rename out"
        );

        events.lock().unwrap().clear();
        fs::create_dir(root.join("Novel")).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        fs::write(root.join("Novel/ch1.md"), "Chapter\n").unwrap();
        assert!(wait_for(&events, SECOND, changed), "new project");
        assert!(
            lib.tree()
                .unwrap()
                .iter()
                .any(|p| p.name == "Novel" && p.children.len() == 1)
        );
    }

    #[test]
    fn reading_the_library_isnt_a_change_and_doesnt_starve_real_ones() {
        let (dir, lib, events) = setup();
        let _w = start(lib.clone(), Mode::Native).unwrap();
        let root = dir.path().to_path_buf();
        fs::write(root.join("Essays/b.md"), "Two\n").unwrap();
        assert!(wait_for(&events, SECOND, changed), "write");
        // Something keeps opening the folders, as every rescan does.
        let stop = Arc::new(AtomicBool::new(false));
        let reader = {
            let (root, stop) = (root.clone(), stop.clone());
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let _ = fs::read_dir(&root).map(|d| d.count());
                    let _ = fs::read_to_string(root.join("Essays/a.md"));
                    std::thread::sleep(Duration::from_millis(50));
                }
            })
        };
        events.lock().unwrap().clear();
        fs::remove_file(root.join("Essays/b.md")).unwrap();
        let seen = wait_for(&events, SECOND, |e| {
            matches!(e, LibraryEvent::Removed { .. })
        });
        stop.store(true, Ordering::Relaxed);
        reader.join().unwrap();
        assert!(seen, "delete while the folder is being read");
    }

    #[test]
    fn a_project_made_with_mkdir_p_is_watched_all_the_way_down() {
        let (dir, lib, events) = setup();
        let _w = start(lib.clone(), Mode::Native).unwrap();
        let root = dir.path();
        // A project and a folder in one go, with a document straight after.
        fs::create_dir_all(root.join("Novel/Part One")).unwrap();
        fs::write(root.join("Novel/Part One/ch1.md"), "Chapter\n").unwrap();
        assert!(wait_for(&events, SECOND, changed), "new project");
        std::thread::sleep(Duration::from_millis(300));
        events.lock().unwrap().clear();
        fs::remove_file(root.join("Novel/Part One/ch1.md")).unwrap();
        assert!(
            wait_for(&events, SECOND, |e| matches!(
                e,
                LibraryEvent::Removed { .. }
            )),
            "delete inside the new folder"
        );
    }

    #[test]
    fn own_writes_and_wop_writes_produce_no_events() {
        let (dir, lib, events) = setup();
        let _w = start(lib.clone(), Mode::Native).unwrap();
        let defaults = NewDocDefaults {
            font: "inter".into(),
            size: 16,
        };
        let project = lib.tree().unwrap()[0].id.clone();
        let doc = lib.doc_create(&project, "Mine", &defaults).unwrap();
        let loaded = lib.doc_load(&doc.id).unwrap();
        let body = DocBody {
            blocks: vec![Block::Paragraph(Paragraph {
                inlines: vec![Inline::plain("Saved by the app")],
            })],
            footnotes: vec![],
        };
        lib.doc_save(&doc.id, loaded.meta, body, &loaded.hash, true)
            .unwrap();
        events.lock().unwrap().clear();
        fs::create_dir_all(dir.path().join(".wop/history")).unwrap();
        fs::write(dir.path().join(".wop/history/x.md"), "history\n").unwrap();
        std::thread::sleep(SECOND);
        let got = events.lock().unwrap();
        assert!(got.is_empty(), "{got:?}");
    }

    #[test]
    fn polling_also_notices_changes() {
        let (dir, lib, events) = setup();
        let w = start(lib.clone(), Mode::Polling(Duration::from_millis(100))).unwrap();
        assert!(w.polling);
        fs::write(dir.path().join("Essays/c.md"), "Polled\n").unwrap();
        assert!(wait_for(&events, SECOND, changed));
    }
}
