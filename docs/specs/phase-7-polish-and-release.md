# Phase 7 — Polish and 1.0

**Goal:** turn a complete set of features into a product someone can install, learn, move their Google Docs into, and rely on. This means onboarding, import, accessibility, updates, packaging, documentation and a release process. The phase ends with the 1.0 release for Linux.

**Depends on:** Phases 0–6.
**Rough size:** about 3 weeks for one developer (estimate), plus time for release-candidate fixes.
**Plan references:** §1 (principles), §6 (phase 7), §9 (decisions: Ubuntu LTS and Fedora, GNOME and KDE).

---

## 1. Scope

**In scope**

- First-run onboarding.
- Importing from Google Docs (`.docx` and Takeout archives), Markdown and plain text.
- An accessibility pass.
- A performance and reliability pass.
- Opt-in update checks, with updates installed from inside the app for all three package formats.
- Packaging (AppImage, `.deb`, `.rpm`) with desktop integration.
- The user guide.
- The release candidate process and the QA matrix.

**Out of scope:** Flatpak (straight after 1.0; Flathub requires underscores in app IDs, which Tauri can't use, so the Flatpak needs its own ID, see `SCRATCH-PAD.md`), translations (1.0 ships in English; every string already goes through the i18n layer set up in Phase 0 §3.3), and all v2 items (plan §9).

## 2. Onboarding (first run)

This replaces the bare Phase 0 picker with a short four-step flow. Every step can be skipped, and Settings has a "Re-run setup" option.

1. **Welcome:** one sentence about what the app is, and that the user's files stay on their computer as plain Markdown.
2. **Library:** "Create at ~/WriteOfPassage" (the default), "Choose a folder…" or "Open existing library…" (Phase 0 §5).
3. **Look:** a palette picker showing all nine palettes as live mini-previews, plus the dark/light/system choice (Phase 0 §7).
4. **Safety:** choose a backup location. Removable drives detected through `udisks2` over D-Bus are offered as suggestions. Turn on the systemd timer, which is recommended. Skipping shows the gentle reminder from Phase 3 §3.1.
5. **Updates** (part of step 4's screen): "Check for updates?" Off by default (§5).

After onboarding, the app creates a **"Welcome" project** with a short document demonstrating every format: headings, sizes, a bulleted and a numbered list (with one nested level), a link, a quote with an attribution, a footnote, and the keyboard shortcuts. Deleting it is fine. Import is offered right away: "Bring in your Google Docs →".

## 3. Import

### 3.1 Sources

| Source | How the user gets it | Handled by |
|---|---|---|
| A single Google Doc | Google Docs → File → Download → Microsoft Word (.docx) | `.docx` importer |
| All Google Docs | Google Takeout → Drive, exported as `.docx` → a `.zip` or `.tgz` | Archive importer: unpack to a temporary folder, then import every `.docx` and keep the folder structure |
| Markdown files | — | Phase 1 parser. Unsupported constructs become `Raw` blocks. |
| Plain text | — | Paragraphs split at blank lines |

### 3.2 `.docx` importer

- **Converting:** use `mammoth` (JavaScript, run in the webview, no external dependencies) to turn `.docx` into semantic HTML, mapping Word styles to elements:
  - Title and Heading 1–3 become `h1`–`h3`.
  - Heading 4 and below become `h3` with a warning.
  - Quote and Intense Quote become `blockquote`.
  - Footnotes and endnotes become footnotes.
- **Into the AST:** a new backend function `html_to_ast(html)` converts that limited HTML. Inline sizes aren't inferred from Word font sizes, which would be noisy; everything is normal size.
- **Lists:** mammoth turns Word and Google Docs numbering into `<ul>` and `<ol>`, which become AST lists.
  - Levels deeper than 4 are moved up to level 4.
  - Items with several paragraphs are joined into one, with hard breaks between them.
  - If a numbered list's start number isn't kept by mammoth, the list starts at 1.
  - Each of these is noted in the report.
- **Links:** `<a href>` becomes a link mark if the URL passes the Phase 1 §4.4 check.
  - Links within the document (Google Docs heading and bookmark links, which come through as `#…` fragments) are kept as plain text, because the app doesn't support internal links.
  - Links with any other scheme are also kept as plain text.
  - The report lists each link that was turned into text, with its URL, so nothing is lost silently.
- **What gets dropped:** images, tables, comments, suggestions, colours and highlights are dropped. Each import produces a **report**.
- **Document metadata:**
  - The title comes from the `.docx` core properties, or else from the file name.
  - `created` comes from the core properties when available.
  - The font and size are the defaults.
- **Import doesn't count toward goals** (Phase 4 §2.2).

### 3.3 Import UI

- Opened from File → Import… or by **dragging files or folders onto the tree**.
- **Pick a destination:** a new project named after the import, the default, or an existing folder.
- **Progress:** a list with a status per file. Imports run in the background, 4 files at a time.
- **Report:** "Imported 47 documents. 12 images and 3 tables were not imported. 2 files failed." Each row expands to show what was dropped. The report can be saved as Markdown.
- **Undo:** "Undo import" moves everything the import created to Trash, as one operation.
- **Budget:** a Takeout archive of 500 documents imports in under 2 minutes.

## 4. Accessibility

The target is **WCAG 2.2 AA** for the app's own UI.

- **Keyboard:**
  - Every feature can be used without a mouse: the tree (react-arborist keyboard model), dialogs (focus trapped, Esc closes), the export dialog, the card editor and the goal editor.
  - F6 cycles focus between areas (tree → editor → goals → status bar).
  - Settings → Keyboard lists every shortcut.
- **Focus visible:** a 2 px `--wop-focus` outline on everything that can take focus. The Phase 0 contrast test already ensures at least 3:1.
- **Screen readers (Orca on GNOME):**
  - Correct roles: `tree` and `treeitem` with expanded state, `dialog`, `status` for save state, and `progressbar` for goals, with value text such as "1,430 of 2,000 words".
  - The editor is a `textbox` with `aria-multiline`. Footnote references have labels ("Footnote 3"), and size spans aren't announced. Lists are announced with their item count and level, using the native `ul`, `ol` and `li` elements. Links are announced as links, and their URL is available through the link popover (Ctrl+K), which is fully usable from the keyboard.
  - **Known limitation:** WebKitGTK's accessibility support is less mature than Chromium's. Test, record the gaps in `docs/qa/accessibility.md`, and report upstream bugs where they're found.
- **Reduced motion:** `prefers-reduced-motion` turns off smooth scrolling, typewriter scrolling animation and progress animations.
- **Scaling:** the UI works at 200% text scaling (GNOME's large-text setting and KDE font DPI) without clipping. The editor zoom goes from 50% to 300%.
- **Colour isn't the only signal:** pace labels are text, failed states have icons, and warnings have a ⚠ symbol and text.
- **Audit:** `axe-core` runs in the e2e suite on every main screen and fails on serious or critical issues. A manual Orca walkthrough script is part of each release QA.

## 5. Updates

The local-first principle (plan §1) says the network is only used to publish, so **update checks are opt-in**.

- **`tauri-plugin-updater`** handles all three Linux formats: AppImage, `.deb` and `.rpm`.
  - When turned on, it checks a static `latest.json` on the project's GitHub Releases at most once a day. `latest.json` has a separate signed entry for each format, and the app installs the one that matches how it was installed.
  - Updates are signed with the Tauri updater key; the private key is a CI secret and is never kept in the repository.
  - The user is told: "Version 1.0.3 is available — Restart to update". Updates are never installed silently.
  - **`.deb` and `.rpm` updates need administrator rights.** The system shows a password prompt (through `pkexec`) when the update is installed, and the notice says so beforehand. If the user cancels the prompt, nothing changes and the notice stays.
  - Optional: publish an APT and RPM repository after 1.0, so updates can also arrive through the system package manager.
- **What's sent:** only a plain HTTPS GET for `latest.json`. No identifiers, and no telemetry of any kind.

## 6. Performance and reliability pass

Re-measure every budget from earlier phases on a reference machine (a mid-range laptop running Ubuntu 26.04 LTS) and fix any regressions:

| Budget | Target | Set in |
|---|---|---|
| Cold start to editable | < 1.5 s | — |
| Keystroke latency, 50k-word document | < 16 ms | Phase 2 |
| Open a 100k-word document | < 1 s | Phase 2 |
| Index rebuild, 2,000 documents | < 3 s | Phase 1 |
| `goals_status` | < 20 ms | Phase 4 |
| Card render | < 150 ms per card | Phase 6 |
| Idle memory use | < 250 MB | — |

**Soak test:**

- An e2e script writes continuously for 8 hours (simulated typing), with hourly backups and random external edits.
- At the end there must be no memory growth over 20%, no lost words (the final file is compared with the typed text), and no failed backups.

**Crash-recovery drills,** each re-run on a release candidate:

- `kill -9` during a save.
- `kill -9` during a backup.
- Power loss during a save, simulated with a dm-flakey device in a VM.
- Disk full during a save. The save must fail cleanly, the "Couldn't save" state appears, the unsaved mirror is kept, and there's no corruption.

## 7. Packaging and desktop integration

- **Formats:**
  - **AppImage:** works on both distributions. Like the native packages, it updates from inside the app (§5).
  - **`.deb`:** Ubuntu.
  - **`.rpm`:** Fedora.
  - All three are built in CI (Phase 0), signed where the format supports it (an RPM GPG signature, and a detached signature for the AppImage), with SHA256 sums published.
- **App ID:** `io.github.e-mason03.WriteOfPassage`, the same everywhere: the Tauri `identifier`, the desktop file name, the AppStream ID and the window's ID.
  - Tauri doesn't allow underscores in `identifier`, so the GitHub username keeps its hyphen.
  - Turn on Tauri's `app.enableGTKAppId`, which is off by default. Without it the window reports the binary name (`write-of-passage`) as its Wayland app ID, which wouldn't match the desktop file. Check what it does to a second launch: it gives the app a D-Bus name, so GTK may hand a second launch to the running copy. Headless backups (Phase 3 §6) run before Tauri starts, so they aren't affected.
- **Desktop entry:** `io.github.e-mason03.WriteOfPassage.desktop` with `Categories=Office;WordProcessor;`, a `MimeType=text/markdown;` entry (so "Open with Write of Passage" works and imports or opens the file), and `StartupWMClass` set to match the window on X11, so the dock groups it correctly. Tauri names the desktop file after `productName` (`Write of Passage.desktop`), so the packaging step renames it.
- **Icons:** hicolor sizes from 16 to 512 px, plus a symbolic SVG.
- **AppStream metadata** (`io.github.e-mason03.WriteOfPassage.metainfo.xml`, with `<launchable type="desktop-id">io.github.e-mason03.WriteOfPassage.desktop</launchable>`), with screenshots, so the app shows correctly in GNOME Software and KDE Discover, and as preparation for Flatpak.
- **Dependencies:**
  - `.deb` and `.rpm` declare WebKitGTK 4.1, libsecret or a Secret Service provider (recommended, not required, because of the fallback) and the freedesktop notification daemon (recommended).
  - The AppImage bundles everything except the base system libraries.
- **Uninstalling** through the package manager never touches the library, the config or the backups. Removing them is a choice in the app's own uninstall (§7.1); the user guide also explains how to remove them by hand.

### 7.1 Uninstall from Settings

Requested in the Phase 3 hands-on test (December 2026): uninstalling should be one easy step that keeps the user's work if they want it, and leaves nothing behind on the machine if they want that.

- **Button:** "Uninstall Write of Passage…" at the bottom of Settings, with a red background (a destructive-action colour that still passes the contrast rules in Phase 0 §7.3 in every palette).
- **Dialog:** asks "Are you sure you want to uninstall Write of Passage?", then "Do you want to remove your library and backups?" with keeping them as the default. The confirm button is red too.
  - Removing the library needs a second, explicit confirmation that names the folder and its document count, because it can't be undone. Offer an export (Phase 3 `.zip`) first.
  - Backups on a drive that isn't connected can't be removed; say so and list where they are.
- **Always removed (no trace):** the program itself (`pkexec` running `apt remove` or `dnf remove` for the packages, which asks for the password once; deleting the file for an AppImage), the systemd units (Phase 3 §6), the config folder, the state folder (logs, backup status, restore scratch), the data folder (fallback backups, `secrets.age`), the keyring entry (Phase 3 §7), window state, caches, and anything desktop integration added (an AppImage's `.desktop` file and icons).
- **Removed only if chosen:** the library folder and every library's backup folders (`wop-backup-<id>`) in the backup location.
- **Order:** quit the app's own work first (stop the scheduler, release the locks), remove the user's files, then remove the program last, since the running binary does the cleanup. If removing the program fails or is cancelled, say what was already removed.
- **Tests:** a run in a throwaway profile checks that nothing the app created is left under `$HOME` (or in the keyring) afterwards, with and without keeping the library.

## 8. User guide

The guide is in `docs/user-guide/`, written in Markdown and also built into a Help → User guide window that works offline. It covers:

- Getting started: library, theme, backups.
- Writing: every format, shortcuts, focus mode, footnotes, links (which kinds are allowed and how to open them), lists (the 4-level limit, and how to restart numbering), and how inline sizes look in other editors.
- Projects: the tree, trash, search, and editing files outside the app (the app adds an `id` to each file, Phase 1 §7.3).
- Goals: net versus gross, how pages are counted, what counts as writing, manual entries.
- Backups and restore, including the recovery key for encrypted backups, the systemd timer, and how to restore by hand without the app (plain folders plus `manifest.json`).
- Publishing: setup for each target. Substack explains the paste flow and its limits. Instagram covers the Meta app setup, image hosting and tokens.
- Import from Google Docs (single docs and Takeout).
- Privacy: what touches the network (publishing; update checks only if turned on) and what never does.
- Troubleshooting: no Secret Service, inotify watch limits, the Wayland clipboard, where the logs are.

## 9. Release process

1. **Freeze:** feature freeze, then cut `release/1.0` and tag `v1.0.0-rc.1`.
2. **QA matrix:** Ubuntu 26.04 LTS and the current Fedora release × GNOME and KDE Plasma × the native package and the AppImage, which makes 8 runs of `docs/qa/release-checklist.md`. The checklist covers:
   - install and launch;
   - onboarding;
   - writing every format;
   - the tree operations;
   - an external edit conflict;
   - history restore;
   - a backup with a test restore;
   - the systemd timer;
   - a goal progressing;
   - a WordPress or Ghost publish against the Docker instances;
   - a Substack paste;
   - an Instagram carousel on the test account (once per distribution);
   - importing a Takeout sample;
   - an Orca walkthrough (GNOME only);
   - updating from the previous RC, with each package format;
   - uninstalling.
3. **Fixes:** fix blockers and tag new RCs until there are no blocker or critical bugs and the checklist passes on all 8 runs.
4. **Release:** tag `v1.0.0`. CI builds and signs, publishes a GitHub Release with the packages, checksums, `latest.json` and release notes, and the user guide is published.
5. **Afterwards:** set up the Flatpak (Flathub submission) and begin v2 planning (plan §9).

**Versioning:** semantic versioning. The library `format_version` (Phase 0 §5) and the settings `schema_version` are separate from the app version. Every format change comes with a migration and a test.

## 10. Acceptance criteria (plan §6: "1.0 release for Linux")

- [ ] A new user can install, finish onboarding, import a Google Docs Takeout archive, write, set a goal, back up and publish, using only the user guide (one observed session with someone who isn't a developer).
- [ ] The import report accurately lists everything that was dropped or changed, on a test set of 20 real-world `.docx` files. The set includes nested lists deeper than 4 levels, restarted numbering, external links and internal heading links.
- [ ] The `axe-core` checks pass. The Orca walkthrough completes, with known WebKitGTK gaps recorded.
- [ ] Every performance budget in §6 is met. The 8-hour soak test and the crash drills pass.
- [ ] The release checklist passes on all 8 QA runs.
- [ ] Signed AppImage, `.deb` and `.rpm` files are published, with checksums. Updating from inside the app works from RC to final for the AppImage, the `.deb` and the `.rpm`.
- [ ] No network traffic happens with publishing unused and updates off. This is checked by running the e2e suite inside a network namespace with no network and confirming nothing fails.

## 11. Tasks

1. Onboarding flow and the Welcome project.
2. `.docx` importer (mammoth plus `html_to_ast`), the archive importer and the import UI with its report and undo.
3. Accessibility: keyboard paths, ARIA, reduced motion, scaling, the axe-core checks and the Orca script.
4. Performance pass, soak test and crash drills.
5. Updater (AppImage), the update notice for packages, and the signing keys in CI.
6. Packaging: desktop entry, MIME type, icons, AppStream, dependencies and signing.
   - Uninstall from Settings (§7.1).
7. User guide and the in-app help window.
8. Release checklist, QA matrix runs and RC process.
9. 1.0 release.
