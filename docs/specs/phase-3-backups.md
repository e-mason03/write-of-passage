# Phase 3 — Version history and backups

**Goal:** words can't be lost. Each document has its own version history, and the whole library is backed up on a schedule to a separate location. Backups are checked after they're made, and the user can restore a document, a project or the whole library from inside the app.

**Depends on:** Phases 1 and 2.
**Rough size:** about 3 weeks for one developer (estimate).
**Plan references:** §5.

---

## 1. Scope

**In scope**

- Per-document version history: snapshots, retention, and a UI with diff and restore.
- Scheduled library backups: hourly hard-linked snapshots, daily independent full copies, GFS rotation, catch-up, and a local fallback.
- Manual export of the library as a `.zip`.
- Verification after each backup, plus a weekly test restore.
- Restore UI.
- A systemd user timer for backups while the app is closed, and a headless backup command in the app binary.
- **The secrets module** (OS keychain with an encrypted-file fallback). It's built here for backup encryption and reused by Phase 5.
- Optional encrypted backups.

**Stretch goal (may slip to Phase 7):** git mode.

**Out of scope:** cloud and S3 or WebDAV backup targets (later), and sync (v2).

## 2. Version history

### 2.1 Storage

- Snapshots are stored at `.wop/history/<doc-id>/<UTC-timestamp>.md.zst`: the canonical Markdown of that version, compressed with zstd level 3.
- Each snapshot has a **sidecar** `<UTC-timestamp>.json` next to it: `{ "reason": "manual", "name": "Before the big cut", "word_count": 1834 }`. It's written with the safe-write routine straight after the snapshot. Retention deletes both files together.
- An index table in SQLite, rebuilt from the snapshot files and their sidecars, so deleting the index loses nothing:

  ```sql
  CREATE TABLE history (
    doc_id TEXT NOT NULL, taken_at TEXT NOT NULL, reason TEXT NOT NULL,
    name TEXT,                                   -- manual snapshots only
    word_count INTEGER NOT NULL, size_bytes INTEGER NOT NULL,
    PRIMARY KEY (doc_id, taken_at)
  );
  ```

- A snapshot without a sidecar (a crash between the two writes) is indexed as `interval`, with its word count computed from the file.

- `reason` is one of `interval`, `close`, `before-restore`, `before-reload`, `before-overwrite` or `manual`.

### 2.2 When snapshots are taken

| Trigger | Condition |
|---|---|
| `interval` | During editing, after a save, if at least 10 minutes have passed since the last snapshot and the content differs from it |
| `close` | When the document is closed or the app quits, if the content differs from the last snapshot |
| `before-reload` / `before-overwrite` | The conflict prompt (Phase 2 §2.6) saves the version that loses before applying the choice |
| `before-restore` | Before restoring any older version over the current one |
| `manual` | "Save a version now" in the history panel. This snapshot can be given a name, and named snapshots are never pruned. |

### 2.3 Retention

The retention rule runs after each new snapshot and on startup:

- Keep every snapshot from the last 48 hours.
- From 48 hours to 7 days, keep the newest snapshot in each hour.
- From 7 to 30 days, keep the newest snapshot in each day.
- After 30 days, keep only named (`manual`) snapshots and the single oldest snapshot, so the document's starting point is never lost.
- History for a document in Trash is kept until the trash entry is purged. Restoring from Trash brings the history back too.

### 2.4 History UI

- Opened from the document menu, "Version history…" (Ctrl+Shift+H). It's a right-side panel that temporarily replaces Goals.
- **The list** is grouped by day. Each entry shows the time, the reason (as an icon), the word count and the change since the previous entry (+120 / −35), and the name if it has one.
- **Selecting an entry** shows a read-only rendered preview. A "Show changes" toggle switches to a word-level diff against the current version, with insertions and deletions highlighted.
- **Actions:**
  - **Restore this version:** takes a `before-restore` snapshot, then replaces the editor content. This counts as an edit, so undo works and the change counts toward goals (Phase 4 §2.2).
  - **Copy text.**
  - **Restore as new document:** created next to the original as "Title (version 2026-11-20 14:05)".

## 3. Scheduled library backups

### 3.1 Configuration

The configuration is in `settings.json`:

```jsonc
"backup": {
  "enabled": true,
  "location": "/media/me/Backup/WriteOfPassage",   // must not be inside the library
  "hourly": true,
  "daily_at": "03:00",          // local time; also runs at first launch after that time
  "encrypt": false,
  "recipient": null,            // age public key (age1…) once encryption is on, §8
  "systemd_timer": false
}
```

- Until a location is set, the app keeps nagging gently: a status-bar badge and a one-time dialog after the first 1,000 words written.
- The location must be outside the library and must be writable. Choosing a folder on the same disk as the library gives a warning, but is allowed.

### 3.2 Snapshot layout

```
<location>/wop-backup-<library_id>/
  2026-11-27T22-00-00Z_hourly/
    library/                 ← copy of the library (excluding .wop/index.sqlite* and the lock files .wop/app.lock and .wop/backup.lock; .wop/trash is included)
    index.sqlite             ← consistent snapshot (VACUUM INTO)
    manifest.json
  2026-11-28T09-00-00Z_daily/
    …
  state.json                 ← last success times, last fingerprint (§3.3), last verify, version
```

**`manifest.json`:**

```json
{
  "format": 1, "app_version": "0.3.0", "library_id": "…", "kind": "hourly",
  "created": "2026-11-27T22:00:00Z", "schema_version": 3,
  "files": [ { "path": "library/Essays/On Walking.md", "size": 1834, "sha256": "…" } ],
  "documents": 41, "words": 52310
}
```

- **Hourly snapshots** are incremental. A file whose `(size, mtime, sha256)` matches the previous snapshot is **hard-linked** to that snapshot's copy instead of copied. Each snapshot is still a complete folder.
- **Daily snapshots** are independent full copies with no hard links. If an inode in the hard-linked chain is damaged, the daily copies are unaffected.
- **Checking for hard links:** at configuration time and on each run, the app tries to create a hard link in the backup location. If that fails (exFAT, FAT32 and some network or FUSE mounts), every snapshot is a full copy, and the settings screen says why disk use is higher.
- **The SQLite snapshot** is made with `VACUUM INTO '<tmp>'` on a read connection, then moved into place. The live database file is never copied directly.
- **Writing a snapshot:**
  1. Write it into `<name>.partial/`.
  2. Write the manifest last.
  3. `fsync`, then rename the folder to its final name.
  4. Delete any `.partial` folders left over on the next run.

### 3.3 Scheduler

- A Tokio task in the backend wakes every minute and checks `state.json`. It runs the hourly backup if 60 minutes or more have passed since the last success and the library changed since then. It runs the daily backup at or after `daily_at` if none has run today.
- **Change detection:** a fingerprint (a BLAKE3 hash of the sorted list of path, size and `mtime_ns`) is compared with the one recorded in `state.json` for the last snapshot. It covers exactly the files a snapshot copies (§3.2), so the index and lock files, which change constantly, are left out. This catches edits, deletions and renames. The fingerprint comes from walking the library, not from the index, so it also works in headless mode when the index is out of date.
- **Catch-up:** on launch, any missed daily backup runs after a 2-minute delay, so it doesn't compete with startup work.
- **One backup at a time:** an advisory lock (`flock` on `<location>/wop-backup-<id>/.lock`, plus `.wop/backup.lock` in the library) stops the app and the systemd timer from running at the same time.
- **Low priority:** the backup runs on a low-priority thread. File copies yield between files, so typing is never affected.
- **Location unavailable** (for example an unplugged drive): the run is skipped and recorded. After 24 hours without a successful backup, the status bar shows a persistent amber "Backup overdue" warning. It turns red after 72 hours.

### 3.4 Local fallback

- If the configured location has been unavailable for more than 24 hours, the app also writes daily snapshots to `$XDG_DATA_HOME/write-of-passage/fallback-backups/`, keeping the last 3.
- These are on the same disk, so they protect against mistakes but not disk failure. The UI says so.
- When the configured location returns, the fallback stops and its snapshots are pruned after 7 days.

### 3.5 Rotation (grandfather-father-son)

After each successful backup, the app prunes:

- **Hourly tier:** keep the newest snapshot in each of the last 24 hours.
- **Daily tier:** keep the newest snapshot in each of the last 7 days.
- **Weekly tier:** keep the newest snapshot in each of the last 4 ISO weeks.
- **Monthly tier:** keep the newest snapshot in each of the last 12 months.

A snapshot is deleted only when no tier keeps it. Both hourly and daily snapshots count toward the higher tiers. Pruning never deletes the newest valid snapshot, even if the clock jumps.

### 3.6 Manual export

- Settings → Backups → "Export library as .zip…" writes the same contents as a snapshot, as one zip file with `manifest.json` at its root, to a location the user chooses.
- These exports are never pruned.

## 4. Verification

- **After every backup:** re-read each file written or linked in the new snapshot and compare it with its SHA-256 in the manifest. Run `PRAGMA integrity_check` on `index.sqlite`. Any mismatch marks the snapshot as failed: it's renamed to `…_FAILED`, kept for diagnosis, and excluded from rotation counts. The run is retried once.
- **Weekly test restore:** copy the newest good unencrypted hourly or daily snapshot to a temporary directory (an unchanged library gets no daily snapshot, so dailies alone could be rare), then:
  1. Verify the manifest.
  2. Parse every `.md` file with the Phase 1 parser. It must not error.
  3. Open the index snapshot and compare its document count with the manifest's.
  4. Delete the temporary directory.

  The result is recorded in `state.json`.
- **Reporting:** failures show a persistent status-bar warning and an entry in Settings → Backups with the details. A failure is never only a log line (plan §5.3).

## 5. Restore

The restore screen is Settings → Backups → "Restore…".

- **The snapshot list** shows the date and time, kind (hourly, daily, export or fallback), document count, word count, size and verification status. Imported `.zip` exports can be added with "Open backup file…".
- **Restore modes:**

| Mode | Behaviour |
|---|---|
| **Single document** | Pick from the snapshot's tree. Choose "Restore as copy" (the default), which is created next to the current document or in its original folder, or "Replace current", which takes a `before-restore` history snapshot first. Replacing counts as an edit toward goals; a copy doesn't (Phase 4 §2.2). |
| **Single project** | Restore as a copy ("Essays (restored 2026-11-20)") or replace. Replacing moves the current project to Trash first. |
| **Whole library** | Always takes a fresh full backup of the current state first (labelled `pre-restore`, exempt from rotation for 30 days). Then the library contents are replaced. Then the index is rebuilt (Phase 1 §7.5) and the app reloads. |

- Restored documents keep their ids. If an id already exists in a copy-restore, the restored item gets new ids (Phase 1 §7.3 rules).
- Restoring brings back version history for the restored documents if the snapshot contains it.

## 6. Closed-app backups (systemd user timer)

- **Headless mode** in the same binary: `write-of-passage --backup-now [--kind hourly|daily] --headless`. It runs the backup and verification without opening a window and exits with 0 on success or a non-zero code otherwise.
  - Without `--kind` (as the systemd unit runs it), the scheduler's rules in §3.3 decide: a daily backup if one is due, otherwise an hourly one if the library changed, otherwise nothing. `--kind` forces that kind.
  - The flag is handled at the very start of `main`, before the Tauri builder and `tauri-plugin-single-instance` are set up. Otherwise the plugin would hand the launch to a running app and exit. So the headless backup runs whether or not the app is open.
  - It walks the library files directly rather than trusting the index, and doesn't take the app's library lock (Phase 4 §7). The backup lock (§3.3) prevents overlapping runs.
- **Enabling** the setting writes two files:
  - `~/.config/systemd/user/write-of-passage-backup.service`, with `Type=oneshot`, `ExecStart=<absolute path to binary> --backup-now --headless` and `Nice=10`.
  - `~/.config/systemd/user/write-of-passage-backup.timer`, with `OnCalendar=hourly`, `Persistent=true` and `RandomizedDelaySec=120`.

  It then runs `systemctl --user daemon-reload` and `systemctl --user enable --now write-of-passage-backup.timer`. Disabling stops and removes both.
- **AppImage path changes:** if the user moves the AppImage, the stored path breaks. On each launch, the app compares `ExecStart` with its current executable path (`$APPIMAGE` when running as an AppImage) and rewrites it if they differ.
- **Systemd not available:** the setting is greyed out with an explanation. This is unlikely on the supported systems.
- **Development profiles:** the systemd user manager only reads units from the real `~/.config/systemd/user/`. If `XDG_CONFIG_HOME` is set to anything other than `~/.config` (the README's development profile), the timer setting is turned off with an explanation, so a development build never installs units.

## 7. Secrets module (`src-tauri/src/secrets.rs`)

- **API:** `get(key) → Option<Secret>`, `set(key, Secret)`, `delete(key)`. Keys are namespaced, for example `backup:age-identity` and `target:<id>:token`.
- **Main path:** the `keyring` crate using Secret Service (through `zbus`, async). This covers GNOME Keyring and KWallet. The service name is `write-of-passage`.
- **Fallback when no Secret Service answers within 2 seconds at startup:** `$XDG_DATA_HOME/write-of-passage/secrets.age`, encrypted with an `age` passphrase recipient (scrypt). The passphrase is asked for once per session.
- **Secret values** use a `Secret` type that zeroes memory on drop (`zeroize`), isn't printable with `Debug` or `Display`, and is never written to logs, settings, the library or backups.

## 8. Encrypted backups (optional)

- **Turning it on** generates an `age` X25519 identity. Its public recipient (`age1…`) is stored in plain text as `backup.recipient` in settings, so encrypting never needs the secret store, and headless runs work without unlocking the keyring or the passphrase file. The identity itself is stored in the secrets module and shown once as a **recovery key**, which the user must confirm having saved: "Without this key your encrypted backups can't be read, even by you."
- **Encrypted snapshots** are single archives, `<timestamp>_<kind>.tar.zst.age`, with `manifest.json` inside and a plain-text `<timestamp>_<kind>.tar.zst.age.sha256` next to them, holding the SHA-256 of the archive, for verification.
- **Hard-link incrementals don't apply** to encrypted backups, so every run is a full archive. The default retention drops to 24 hourly, 7 daily, 4 weekly and 6 monthly for the archives, and the settings screen shows the expected disk use. Unencrypted snapshots already in the folder keep their own limits, so turning encryption on never prunes them early. Turning encryption off and on again reuses the stored identity, so earlier archives still open with it.
- **Verification:** a headless run checks only the archive against its plain-text `.sha256` file. The full check (decrypt, check every file, `integrity_check`) runs the next time the app is open and the identity is available.
- **Restore** asks for the recovery key if the identity isn't in the keychain, for example on a new machine.

## 9. Git mode (stretch goal)

- Settings → Backups → "Keep a git history of the library". This runs `git init` in the library root (through `git2`) and writes a `.gitignore` excluding `.wop/index.sqlite*`, `.wop/history/`, `.wop/trash/`, `.wop/app.lock` and `.wop/backup.lock`.
- Each hourly backup run also makes a commit if anything changed, with the message `Autosave 2026-11-27 16:00`. The author is "Write of Passage <noreply@localhost>".
- An optional remote is configured in the same settings screen, with "Push after each commit". Credentials come from the SSH agent, or an HTTPS token from the secrets module.
- This doesn't replace snapshot backups; it adds to them.

## 10. Testing

- **Unit tests:**
  - The retention algorithms (history and GFS) with an injected clock, across DST changes, a backwards clock jump, and years of simulated hourly runs (snapshot counts must stay bounded).
  - Manifest generation and checking.
  - Hard-link detection on tmpfs and on a FAT-formatted loop image in CI.
- **Crash tests:** kill the backup process at random points (failpoints). Afterwards there are only complete snapshots or `.partial` folders, never a renamed but incomplete snapshot, and the next run recovers.
- **Corruption tests:** flip a byte in a snapshot file. Verification flags it, and a weekly test restore detects it.
- **Restore tests:** document, project and library modes, as copy and as replace, check that ids, history and the index rebuild are right, and that the pre-restore backup exists.
- **Systemd tests:** on the Ubuntu CI runner, `systemd-run --user` checks that the generated units pass `systemd-analyze verify`. The manual checklist covers enabling the timer on all four configurations.
- **Secrets tests:** the keyring path is tested with a mock D-Bus Secret Service (`gnome-keyring-daemon --unlock` in CI). The fallback path is tested by blocking D-Bus.

## 11. Acceptance criteria (plan §6: "a simulated crash or deleted file can be recovered")

- [ ] Killing the app with `kill -9` while typing loses at most the last 10 seconds (Phase 2), and version history has the last 10-minute snapshot.
- [ ] Deleting `.wop/index.sqlite` keeps every history entry, including snapshot names and reasons (rebuilt from the sidecars).
- [ ] Deleting a file outside the app, with no other change, triggers the next hourly backup (fingerprint check), including in headless mode.
- [ ] A headless backup runs while the app is open, and with no `--kind` it picks daily or hourly by the §3.3 rules.
- [ ] With the app open and idle, hourly checks find no change (the index and lock files aren't fingerprinted).
- [ ] A document deleted outside the app (with `rm`) can be restored from the latest hourly backup through the UI, with its id and history.
- [ ] A whole library deleted with `rm -rf` can be restored from a backup to the state of the last hourly backup.
- [ ] With the drive unplugged for 25 hours (simulated), the overdue warning appears and fallback snapshots are written.
- [ ] Rotation keeps exactly the GFS counts over 400 simulated days.
- [ ] Verification catches injected corruption, and the weekly test restore runs and records its result.
- [ ] The systemd timer runs a backup while the app is closed, on all four configurations.
- [ ] An encrypted backup can be restored on a clean user account using only the recovery key.

## 12. Tasks

1. History storage, triggers, retention and SQLite table.
2. History panel: list, preview, word diff and restore actions.
3. Snapshot writer: copy or hard-link, `VACUUM INTO`, manifest, `.partial` handling.
4. Scheduler, catch-up, locking and state file.
5. GFS rotation.
6. Verification and the weekly test restore.
7. Backup settings UI and status-bar states.
8. Restore UI, with document, project and library modes.
9. Local fallback.
10. Headless mode and systemd unit management.
11. Secrets module (keyring, age fallback, `Secret` type).
12. Encrypted backups and the recovery-key flow.
13. Git mode (stretch).
