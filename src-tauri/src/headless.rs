//! `write-of-passage --backup-now [--kind hourly|daily] --headless` (Phase 3 spec §6).
//! Handled at the very start of `main`, before Tauri and the single-instance
//! plugin, so it runs whether or not the app is open.

use crate::backup::manifest::Kind;
use crate::backup::{run, state};
use crate::settings::{self, Settings};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Args {
    pub kind: Option<Kind>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    BadKind(String),
    Unknown(String),
}

/// `None` unless the arguments ask for a headless backup.
pub fn parse(args: &[String]) -> Option<Result<Args, ParseError>> {
    if !args.iter().any(|a| a == "--backup-now") {
        return None;
    }
    let mut kind = None;
    let mut it = args.iter().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--backup-now" | "--headless" => {}
            "--kind" => match it.next().map(String::as_str) {
                Some("hourly") => kind = Some(Kind::Hourly),
                Some("daily") => kind = Some(Kind::Daily),
                other => return Some(Err(ParseError::BadKind(other.unwrap_or_default().into()))),
            },
            other => return Some(Err(ParseError::Unknown(other.into()))),
        }
    }
    Some(Ok(Args { kind }))
}

/// Runs a headless backup if asked. Returns the process exit code.
pub fn handle(args: &[String]) -> Option<i32> {
    let parsed = parse(args)?;
    let args = match parsed {
        Ok(a) => a,
        Err(e) => {
            eprintln!(
                "write-of-passage: {e:?}\nusage: write-of-passage --backup-now [--kind hourly|daily] --headless"
            );
            return Some(64);
        }
    };
    let _log = crate::logging::default_dir().and_then(|d| crate::logging::init(&d).ok());
    let Some(path) = settings::default_path() else {
        eprintln!("write-of-passage: no config folder (is HOME set?)");
        return Some(2);
    };
    let s = settings::read_only(&path);
    let code = backup(
        &s,
        args.kind,
        state::default_status_dir(),
        state::default_fallback_dir(),
    );
    Some(code)
}

fn backup(
    s: &Settings,
    kind: Option<Kind>,
    status: Option<PathBuf>,
    fallback: Option<PathBuf>,
) -> i32 {
    let Some(root) = s.library_path.as_deref() else {
        println!("No library is set up yet.");
        return 2;
    };
    let info = match crate::library::open(root) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("write-of-passage: {}", e.message);
            return 2;
        }
    };
    let Some(status) = status else {
        eprintln!("write-of-passage: no state folder");
        return 2;
    };
    let id = info.library_id.to_string();
    let env = run::Env {
        root,
        library_id: &id,
        settings: &s.backup,
        status_dir: &status,
        fallback_dir: fallback.as_deref(),
        now: chrono::Utc::now(),
        tz: chrono::Local,
    };
    let outcome = run::run(&env, kind);
    tracing::info!(?outcome, "headless backup");
    println!("{}", serde_json::to_string(&outcome).unwrap_or_default());
    outcome.exit_code()
}

/// For tests: a headless run against explicit folders.
pub fn backup_with(s: &Settings, kind: Option<Kind>, status: &Path, fallback: &Path) -> i32 {
    backup(
        s,
        kind,
        Some(status.to_path_buf()),
        Some(fallback.to_path_buf()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        std::iter::once("write-of-passage")
            .chain(a.iter().copied())
            .map(String::from)
            .collect()
    }

    #[test]
    fn parses_the_documented_flags() {
        assert_eq!(parse(&args(&[])), None);
        assert_eq!(
            parse(&args(&["--backup-now", "--headless"])),
            Some(Ok(Args { kind: None }))
        );
        assert_eq!(
            parse(&args(&["--backup-now", "--kind", "daily", "--headless"])),
            Some(Ok(Args {
                kind: Some(Kind::Daily)
            }))
        );
        assert!(matches!(
            parse(&args(&["--backup-now", "--kind", "weekly"])),
            Some(Err(_))
        ));
        assert!(matches!(
            parse(&args(&["--backup-now", "--nope"])),
            Some(Err(_))
        ));
    }

    #[test]
    fn a_headless_run_backs_up_without_the_app_and_picks_the_kind() {
        let lib = crate::backup::snapshot::tests::library();
        let dest = tempfile::tempdir().unwrap();
        let status = tempfile::tempdir().unwrap();
        let fb = tempfile::tempdir().unwrap();
        let mut s = Settings {
            library_path: Some(lib.path().to_path_buf()),
            ..Default::default()
        };
        s.backup.location = Some(dest.path().to_path_buf());
        assert_eq!(
            backup_with(&s, Some(Kind::Hourly), status.path(), fb.path()),
            0
        );
        // Nothing changed: no new snapshot unless a daily is due.
        let id = crate::library::open(lib.path())
            .unwrap()
            .library_id
            .to_string();
        let base = crate::backup::snapshot::base_dir(dest.path(), &id);
        let before = crate::backup::snapshot::list(&base).len();
        assert_eq!(backup_with(&s, None, status.path(), fb.path()), 0);
        let after = crate::backup::snapshot::list(&base).len();
        assert!(after == before || after == before + 1);
        // A forced run in the same second gets the next free name.
        assert_eq!(
            backup_with(&s, Some(Kind::Hourly), status.path(), fb.path()),
            0
        );
        s.backup.location = None;
        assert_eq!(backup_with(&s, None, status.path(), fb.path()), 2);
    }
}
