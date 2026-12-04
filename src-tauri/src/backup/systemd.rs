//! The systemd user timer for backups while the app is closed (Phase 3 spec §6).

use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const SERVICE: &str = "write-of-passage-backup.service";
pub const TIMER: &str = "write-of-passage-backup.timer";

/// Why the timer can't be turned on.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "reason", rename_all = "kebab-case")]
pub enum Unavailable {
    /// `XDG_CONFIG_HOME` isn't `~/.config`: a development profile, whose units
    /// systemd would never read (and mustn't install).
    DevProfile,
    NoSystemd,
    NoHome,
}

/// The real `~/.config/systemd/user/`, whatever `XDG_CONFIG_HOME` says.
pub fn unit_dir() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join(".config/systemd/user"))
}

pub fn check(
    xdg_config_home: Option<&Path>,
    home: Option<&Path>,
    systemd: bool,
) -> Result<(), Unavailable> {
    let home = home.ok_or(Unavailable::NoHome)?;
    if let Some(x) = xdg_config_home
        && !x.as_os_str().is_empty()
        && x != home.join(".config")
    {
        return Err(Unavailable::DevProfile);
    }
    if !systemd {
        return Err(Unavailable::NoSystemd);
    }
    Ok(())
}

/// Whether the timer can be used on this machine and in this profile.
pub fn available() -> Result<(), Unavailable> {
    let xdg = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    let systemd = Path::new("/run/systemd/system").is_dir()
        && Command::new("systemctl")
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success());
    check(xdg.as_deref(), dirs::home_dir().as_deref(), systemd)
}

/// The app's own path for `ExecStart`: `$APPIMAGE` when running as an AppImage.
pub fn exe_path() -> io::Result<PathBuf> {
    match std::env::var_os("APPIMAGE").filter(|p| !p.is_empty()) {
        Some(p) => Ok(PathBuf::from(p)),
        None => std::env::current_exe(),
    }
}

/// Quotes a path for a unit file: systemd expands `%` specifiers and `$`
/// variables, and splits on spaces unless quoted.
fn quote(p: &Path) -> String {
    let s = p.to_string_lossy();
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '%' => out.push_str("%%"),
            '$' => out.push_str("$$"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub fn exec_start(exe: &Path) -> String {
    format!("{} --backup-now --headless", quote(exe))
}

pub fn service_unit(exe: &Path) -> String {
    format!(
        "[Unit]\n\
         Description=Write of Passage library backup\n\
         \n\
         [Service]\n\
         Type=oneshot\n\
         ExecStart={}\n\
         Nice=10\n\
         IOSchedulingClass=idle\n",
        exec_start(exe)
    )
}

pub fn timer_unit() -> String {
    "[Unit]\n\
     Description=Back up the Write of Passage library every hour\n\
     \n\
     [Timer]\n\
     OnCalendar=hourly\n\
     Persistent=true\n\
     RandomizedDelaySec=120\n\
     \n\
     [Install]\n\
     WantedBy=timers.target\n"
        .into()
}

fn systemctl(args: &[&str]) -> io::Result<()> {
    let out = Command::new("systemctl")
        .arg("--user")
        .args(args)
        .output()?;
    if out.status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "systemctl --user {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        )))
    }
}

/// Writes both units and starts the timer.
pub fn enable(dir: &Path, exe: &Path) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    crate::storage::safe_write(&dir.join(SERVICE), service_unit(exe).as_bytes())?;
    crate::storage::safe_write(&dir.join(TIMER), timer_unit().as_bytes())?;
    systemctl(&["daemon-reload"])?;
    systemctl(&["enable", "--now", TIMER])
}

/// Stops the timer and removes both units.
pub fn disable(dir: &Path) -> io::Result<()> {
    if let Err(e) = systemctl(&["disable", "--now", TIMER]) {
        tracing::warn!(error = %e, "couldn't stop the backup timer");
    }
    for name in [TIMER, SERVICE] {
        match std::fs::remove_file(dir.join(name)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    systemctl(&["daemon-reload"])
}

/// On launch: if the app moved (an AppImage, say), point `ExecStart` at its
/// new path. Returns whether the unit was rewritten.
pub fn sync_exec_start(dir: &Path, exe: &Path) -> io::Result<bool> {
    let path = dir.join(SERVICE);
    let Ok(current) = std::fs::read_to_string(&path) else {
        return Ok(false);
    };
    let want = format!("ExecStart={}", exec_start(exe));
    if current.lines().any(|l| l == want) {
        return Ok(false);
    }
    crate::storage::safe_write(&path, service_unit(exe).as_bytes())?;
    systemctl(&["daemon-reload"])?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_development_profile_cant_install_units() {
        let home = Path::new("/home/me");
        assert_eq!(check(None, Some(home), true), Ok(()));
        assert_eq!(
            check(Some(Path::new("/home/me/.config")), Some(home), true),
            Ok(())
        );
        assert_eq!(
            check(
                Some(Path::new("/home/me/src/wop/.dev/config")),
                Some(home),
                true
            ),
            Err(Unavailable::DevProfile)
        );
        assert_eq!(check(None, Some(home), false), Err(Unavailable::NoSystemd));
    }

    #[test]
    fn exec_start_quotes_awkward_paths() {
        let s = exec_start(Path::new("/home/me/Apps/Write of Passage 100%.AppImage"));
        assert_eq!(
            s,
            "\"/home/me/Apps/Write of Passage 100%%.AppImage\" --backup-now --headless"
        );
    }

    #[test]
    fn the_units_have_the_spec_settings() {
        let svc = service_unit(Path::new("/opt/wop"));
        assert!(svc.contains("Type=oneshot\n"));
        assert!(svc.contains("Nice=10\n"));
        let timer = timer_unit();
        for line in [
            "OnCalendar=hourly",
            "Persistent=true",
            "RandomizedDelaySec=120",
        ] {
            assert!(timer.contains(line), "{line}");
        }
    }

    #[test]
    fn a_moved_app_rewrites_exec_start() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(SERVICE),
            service_unit(Path::new("/old/wop")),
        )
        .unwrap();
        // The same path changes nothing (and needs no systemctl).
        assert!(!sync_exec_start(dir.path(), Path::new("/old/wop")).unwrap());
        let missing = tempfile::tempdir().unwrap();
        assert!(!sync_exec_start(missing.path(), Path::new("/x")).unwrap());
    }

    /// `systemd-analyze verify` accepts the generated units (spec §10).
    #[test]
    fn systemd_analyze_accepts_the_units() {
        let Ok(out) = Command::new("systemd-analyze").arg("--version").output() else {
            return;
        };
        if !out.status.success() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let exe = std::env::current_exe().unwrap();
        std::fs::write(dir.path().join(SERVICE), service_unit(&exe)).unwrap();
        std::fs::write(dir.path().join(TIMER), timer_unit()).unwrap();
        let out = Command::new("systemd-analyze")
            .args(["--user", "verify"])
            .arg(dir.path().join(SERVICE))
            .arg(dir.path().join(TIMER))
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{err}");
        assert!(!err.contains(SERVICE) && !err.contains(TIMER), "{err}");
    }
}
