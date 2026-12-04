# Phase 3 manual test

The checks from [Phase 3 §10 and §11](../specs/phase-3-backups.md) that the unit and e2e tests can't make. Use the real `~/.config` for steps 6 and 7 (the timer can't be turned on in a development profile), but a throwaway library and backup folder. Otherwise use the development profile from [phase-2.md](phase-2.md).

## Checklist

1. **Crash while typing:** type for a minute, then `kill -9` the app. On relaunch, at most the last 10 seconds are missing, and Version history (Ctrl+Shift+H) has a snapshot from the last 10 minutes.
2. **History panel:** save a named version, write more, select it: the preview shows the old text, and "Show changes" highlights the difference. "Restore this version" replaces the text and Ctrl+Z puts it back. "Restore as new document" adds "Title (version …)" after the original. "Copy text" pastes into another app.
3. **Index deleted:** quit, delete `.wop/index.sqlite*` in the library, relaunch. Every history entry is still there, with its name and reason icon.
4. **Backup folder:** in Settings → Backups, choose a folder inside the library (refused), on the same disk (warning), and on a USB drive formatted exFAT (accepted, with the note that every backup is a full copy). "Back up now" says it's backed up and checked, and the status bar shows "Backed up just now".
5. **Unplugged drive:** with the backup folder on a USB drive, unplug it. "Back up now" says the folder isn't available; the status bar says "Backup drive not found". Set the clock 25 hours ahead (or edit `last_success` in `$XDG_STATE_HOME/write-of-passage/backup-status-<id>.json`): the status bar turns amber, and a copy appears in `$XDG_DATA_HOME/write-of-passage/fallback-backups/`. Plug the drive back in: the next backup goes to it.
6. **Closed-app backups:** turn on "Also back up while the app is closed". `systemctl --user list-timers` shows `write-of-passage-backup.timer`. Quit the app, edit a document with another editor, and run `systemctl --user start write-of-passage-backup.service`: within an hour of the last backup it logs `nothing-to-do` (the hourly rule), otherwise a new snapshot appears. To check the closed-app path straight away, run `write-of-passage --backup-now --kind hourly --headless`: it prints `"outcome":"done"` and the new snapshot has the edit. Turn the setting off: both units are gone.
7. **AppImage moved:** with the timer on, move the AppImage and launch it from its new place. `ExecStart` in `~/.config/systemd/user/write-of-passage-backup.service` points at the new path.
8. **Restore a document deleted with `rm`:** delete a document from a terminal, then in Restore… pick the latest snapshot and the document, "As a copy". It comes back in its folder with its history.
9. **Restore a project and a folder:** restore a project as a copy ("Name (restored …)"), then as a replacement (the current one goes to Trash). Do the same with a folder inside a project; a folder deleted with `rm -rf` comes back in its place under its own name.
10. **Restore the whole library:** `rm -rf` the library's contents (keep the folder), then restore the whole library from the latest hourly snapshot. The window reloads with every document, and a `pre-restore` snapshot exists next to the hourly one. Repeat with `.wop` deleted too. Then quit, delete the whole library folder and relaunch: the first screen says the library is missing and offers "Restore from a backup…", which brings it back with its backups still listed.
11. **Encryption:** turn on "Encrypt backups", save the recovery key, and back up. On a clean user account (or after deleting the key from the keyring with Seahorse or KWalletManager), open the `.tar.zst.age` file with Restore… → "Open backup file…", enter the recovery key, and restore a document.
12. **No keyring:** run with `DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent` and turn on encryption: the app asks for a passphrase for the secrets file, once per session.

## Results

Mark each step ✅, ❌ (with a note) or — (not run).

| Configuration | Session | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | 11 | 12 | Tester and date | Notes |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| Ubuntu 26.04 LTS, GNOME | Wayland | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | Ethan Mason with Claude, 2026-12-04 | NVIDIA GTX 1080 Ti (proprietary driver). Release `.deb` and AppImage. 4–5: FAT32 USB stick, not exFAT; the 25 hours were simulated by editing the backup status file. 6: the timer run within the hour was `nothing-to-do`; a forced `--kind hourly` run backed up the edit. 8–10: driven through the UI with WebDriver in a throwaway profile, including the relaunch restore. 12: development profile; "once per session" seen by the tester. Bugs found and fixed: watcher missed deletions, new backup folders refused, badge stuck amber, unpainted bands (NVIDIA), no Ctrl+Q. |
| Ubuntu 26.04 LTS, KDE Plasma | Wayland | — | — | — | — | — | — | — | — | — | — | — | — | | |
| Ubuntu 26.04 LTS, KDE Plasma | X11 | — | — | — | — | — | — | — | — | — | — | — | — | | |
| Fedora (current), GNOME | Wayland | — | — | — | — | — | — | — | — | — | — | — | — | | |
