//! The per-device event logs in `.wop/log/<device_id>.jsonl` (Phase 4 spec §2.3).
//! Each device appends only to its own file.

use super::event::{Event, Unreadable, parse_line};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

pub const DIR: &str = "log";
pub const EXT: &str = "jsonl";

pub fn dir(root: &Path) -> PathBuf {
    root.join(crate::library::MARKER_DIR).join(DIR)
}

pub fn path(root: &Path, device_id: &str) -> PathBuf {
    dir(root).join(format!("{device_id}.{EXT}"))
}

/// Every device's log, by device id.
pub fn all(root: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir(root)) else {
        return Vec::new();
    };
    let mut out: Vec<(String, PathBuf)> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == EXT) && p.is_file())
        .filter_map(|p| Some((p.file_stem()?.to_str()?.to_string(), p)))
        .collect();
    out.sort();
    out
}

pub struct Writer {
    file: File,
    unsynced: bool,
}

impl Writer {
    /// Opens the log for appending. A torn last line (a crash mid-write) is
    /// ended first, so the next event doesn't run into it.
    pub fn open(path: &Path) -> io::Result<Writer> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut file = OpenOptions::new()
            .create(true)
            .read(true)
            .append(true)
            .open(path)?;
        let len = file.metadata()?.len();
        if len > 0 {
            let mut last = [0u8; 1];
            file.seek(SeekFrom::Start(len - 1))?;
            file.read_exact(&mut last)?;
            if last[0] != b'\n' {
                file.write_all(b"\n")?;
                file.sync_data()?;
            }
        }
        Ok(Writer {
            file,
            unsynced: false,
        })
    }

    /// Appends one line in a single write. Durable after the next `sync`.
    pub fn append(&mut self, event: &Event) -> io::Result<()> {
        let mut line = serde_json::to_vec(event).map_err(io::Error::other)?;
        line.push(b'\n');
        self.file.write_all(&line)?;
        self.unsynced = true;
        Ok(())
    }

    pub fn sync(&mut self) -> io::Result<()> {
        if self.unsynced {
            self.file.sync_data()?;
            self.unsynced = false;
        }
        Ok(())
    }
}

#[derive(Debug, Default)]
pub struct Chunk {
    pub events: Vec<Event>,
    /// Where the next read starts: after the last complete line.
    pub offset: u64,
    pub corrupt: usize,
}

/// Reads the complete lines from `offset` on. A last line with no newline may
/// still be being written, so it's left for the next read.
pub fn read_from(path: &Path, offset: u64) -> io::Result<Chunk> {
    let mut file = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Ok(Chunk {
                offset,
                ..Chunk::default()
            });
        }
        Err(e) => return Err(e),
    };
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let complete = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
    let mut out = Chunk {
        offset: offset + complete as u64,
        ..Chunk::default()
    };
    for (n, raw) in bytes[..complete].split(|b| *b == b'\n').enumerate() {
        let Ok(line) = std::str::from_utf8(raw) else {
            out.corrupt += 1;
            continue;
        };
        if line.trim().is_empty() {
            continue;
        }
        match parse_line(line) {
            Ok(e) => out.events.push(e),
            Err(Unreadable::Unknown) => {}
            Err(Unreadable::Corrupt) => {
                out.corrupt += 1;
                tracing::warn!(log = %path.display(), line = n + 1, "skipped a damaged goal log line");
            }
        }
    }
    Ok(out)
}

pub fn len(path: &Path) -> u64 {
    std::fs::metadata(path).map_or(0, |m| m.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::goals::event::Body;

    fn ev(id: &str) -> Event {
        Event {
            v: 1,
            id: id.into(),
            ts: "2026-11-27T22:41:07Z".into(),
            body: Body::GoalDeleted {
                goal_id: "g".into(),
            },
        }
    }

    #[test]
    fn appends_and_reads_back_from_an_offset() {
        let dir = tempfile::tempdir().unwrap();
        let p = path(dir.path(), "dev");
        let mut w = Writer::open(&p).unwrap();
        w.append(&ev("a")).unwrap();
        w.sync().unwrap();
        let first = read_from(&p, 0).unwrap();
        assert_eq!(first.events, vec![ev("a")]);
        w.append(&ev("b")).unwrap();
        let next = read_from(&p, first.offset).unwrap();
        assert_eq!(next.events, vec![ev("b")]);
        assert_eq!(next.offset, len(&p));
        assert_eq!(all(dir.path()), vec![("dev".to_string(), p)]);
    }

    #[test]
    fn damaged_lines_are_skipped_and_the_rest_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x.jsonl");
        let good = serde_json::to_string(&ev("a")).unwrap();
        std::fs::write(
            &p,
            format!("{good}\n{{\"v\":1,\"id\n\u{0}\u{0}\n{good}\n\n"),
        )
        .unwrap();
        let r = read_from(&p, 0).unwrap();
        assert_eq!(r.events.len(), 2);
        assert_eq!(r.corrupt, 2);
    }

    #[test]
    fn a_line_still_being_written_waits_for_the_next_read() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x.jsonl");
        let good = serde_json::to_string(&ev("a")).unwrap();
        std::fs::write(&p, format!("{good}\n{}", &good[..10])).unwrap();
        let r = read_from(&p, 0).unwrap();
        assert_eq!(r.events.len(), 1);
        assert_eq!(r.offset as usize, good.len() + 1);
    }

    #[test]
    fn a_torn_line_from_a_crash_is_ended_before_appending() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x.jsonl");
        std::fs::write(&p, "{\"v\":1,\"id\":\"torn").unwrap();
        let mut w = Writer::open(&p).unwrap();
        w.append(&ev("b")).unwrap();
        let r = read_from(&p, 0).unwrap();
        assert_eq!(r.events, vec![ev("b")]);
        assert_eq!(r.corrupt, 1);
    }

    #[test]
    fn a_missing_log_reads_as_empty() {
        let dir = tempfile::tempdir().unwrap();
        let r = read_from(&dir.path().join("none.jsonl"), 0).unwrap();
        assert!(r.events.is_empty());
        assert!(all(dir.path()).is_empty());
    }
}
