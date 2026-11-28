# Write of Passage — Project Plan

Write of Passage is a local-first desktop writing app meant to replace Google Docs for personal writing. It does three things: it writes and stores documents, it tracks writing goals, and it publishes to blog platforms.

This plan covers the proposed stack, the four required features, how documents are stored locally (the options considered and the one chosen), backups, the build order, and the decisions made so far. Each phase in §6 has a detailed spec in [`specs/`](specs/).

**Scope of v1:** Linux only, a single device, no images in documents. macOS, Windows, multi-device sync and images are v2 (§9).

---

## 1. Guiding principles

- **Local-first.** Everything works offline. The network is used only when the user publishes, or for update checks if the user turns them on.
- **The user owns their files.** Documents should be readable without the app, so the user is never locked in.
- **Minimal by design.** Formatting is limited on purpose. Every feature should support writing, not distract from it.
- **Never lose words.** Saves are atomic, autosave is always on, and backups run without the user having to think about them.

## 2. Proposed tech stack

| Layer | Choice | Why |
|---|---|---|
| App shell | **Tauri 2** (Rust backend + webview) | Small binaries (~10 MB vs ~100 MB for Electron) and native file system access. Uses WebKitGTK on Linux. The same code base builds for macOS and Windows in v2. |
| UI | **TypeScript + React** | Large ecosystem; the editor libraries below are built for it |
| Editor | **TipTap** (on ProseMirror) | Lets us whitelist exactly which formatting exists; footnotes, headings and blockquotes are available as extensions |
| Index / metadata | **SQLite** (via `rusqlite`) | Fast queries for goals, stats and search; safe online backups |
| Secrets | Linux Secret Service (GNOME Keyring / KWallet) via the `keyring` crate | API keys for publishing targets never sit in plain text. If no Secret Service is running (e.g. a bare window manager), fall back to a passphrase-encrypted file. |
| Packaging | AppImage, `.deb` (Ubuntu) and `.rpm` (Fedora) for v1; Flatpak afterwards | Native packages for both supported distributions, plus one file that runs anywhere |
| Tests | Vitest (UI), `cargo test` (backend), WebdriverIO with `tauri-driver` (end-to-end on Linux) | |

Alternative: Electron + the same editor stack, if the team prefers a pure-JS backend. The trade-off is binary size and memory use.

## 3. Feature plan

### 3.1 Editor

A single-column, distraction-free writing surface. The formatting set is deliberately closed:

| Feature | Details |
|---|---|
| Fonts | 3–4 bundled open-license fonts, e.g. Literata (serif), Source Serif 4, Inter (sans), JetBrains Mono. **Set per document.** |
| Font sizes | A per-document base size (e.g. 14 / 16 / 18 / 20 / 24 px), plus **inline size changes within the document** from a small named scale: *small*, *normal*, *large*, *x-large*. Inline sizes are relative to the base size, so changing the base rescales everything. A zoom control is separate from both. |
| Headers | H1–H3. "Configurable" means each level has a user-editable style preset (font, size, weight, spacing, numbering on or off) in Settings. Presets apply app-wide or per project. |
| Bold / italic | Standard marks, with Ctrl/Cmd+B and Ctrl/Cmd+I. |
| Links | Absolute `http`, `https` and `mailto` URLs, stored as standard Markdown links (see the [Phase 1 spec](specs/phase-1-storage.md), §4.4). |
| Lists | Bulleted and numbered lists, up to 4 levels deep, with a chosen start number for numbered lists (see the [Phase 1 spec](specs/phase-1-storage.md), §4.5). |
| Quotations | Block quotes (with an optional attribution line) and an automatic smart-quotes toggle. |
| Footnotes | Inserted with a shortcut, numbered automatically, and renumbered when moved. Shown as superscripts with a footnote list at the bottom of the document. Hovering a footnote shows its text. |

Also included:

- A word, character and page count in the status bar.
- Autosave (see §5.2).
- Focus mode, which hides the side panels.
- Black-and-purple color themes, in dark and light variants (§3.5).
- Undo history kept per document while it is open.

Out of scope on purpose: tables, colors, comments, and real-time collaboration. Images inside documents are out of scope for v1 (§9).

> **Design decision: how inline sizes are stored.** Fonts are a document-level setting. Inline sizes are a mark in the editor (a frontend effect, as suggested), but Markdown itself has no syntax for text size, so the stored file needs a small extension. The plan uses **bracketed spans**, a syntax from Pandoc that markdown-it (`markdown-it-attrs`) also reads:
>
> ```markdown
> This sentence has [one very loud phrase]{.size-xl} in it.
> ```
>
> - Only the four named sizes are allowed (`.size-sm`, `.size-lg`, `.size-xl`; *normal* has no span). The serializer rejects anything else, so files stay predictable.
> - The file is still readable as plain text, and Pandoc converts it correctly.
> - Other Markdown editors show the brackets literally. That's the one cost, and it's acceptable.
> - **Headings remain the normal way to make large text.** The inline sizes are for emphasis inside a paragraph.
>
> Rejected alternative: inline HTML (`<span style="font-size:…">`). It works in more tools but is harder to read and makes arbitrary sizes too easy.

### 3.2 Projects panel

A tree in the left sidebar that behaves like a file explorer.

- **Nodes:** Projects (top level), Folders (any depth) and Documents.
- **Actions:** create, rename, delete (moves to Trash), duplicate, drag-and-drop to reorder or move, and "Reveal in file manager".
- **Ordering:** manual order is kept. Optional sort by name or date modified.
- **Extras:**
  - Per-node word counts as an optional badge.
  - Filter and search across the tree.
  - A "Recent" pseudo-folder.
  - A Trash with restore and 30-day auto-purge.
- **Stable IDs:** every node has a UUID, so renaming or moving a document never breaks its goal history or its publication records.

### 3.3 Goals panel

Goals are defined along three axes:

- **Metric:** words written, pages written, publications.
- **Period:** week, month, year. The week start day is configurable.
- **Scope:** all projects, or one specific project.

Example goal: *"2,000 words per week in 'Essays'"* or *"4 publications per month across all projects"*.

How each metric is measured:

- **Words:** every save records the words added and removed in the device's event log, which is summed per document per day into a `daily_stats` table. The user chooses whether goals count **net** words (deletions subtract) or **gross** words (only additions count). The default is net.
- **Pages:** the word count divided by a configurable words-per-page value (default 250, standard manuscript format). This stays stable across fonts and window sizes, unlike pages measured from the layout.
- **Publications:** a successful export (§3.4) creates a publication record. Drafts count only if the user turns that on, and publications made outside the app can be recorded by hand. Failed attempts do not count.

What the panel shows:

- A progress bar for each active goal in the current period.
- A streak counter.
- A small history chart of the last N periods.
- An optional end-of-day reminder (an OS notification).

### 3.4 Export and publish

The flow is: **select a project or document → choose a target → preview → confirm → publish → record the result.**

- **Export unit: one compiled document.** Every export produces exactly one post.
  - Exporting a single document compiles just that document.
  - Exporting a project or folder compiles its documents in tree order into one document. The user chooses a separator (none, a scene break such as `* * *`, or a page break) and whether each document's title becomes a heading.
  - Checkboxes in the export dialog let the user leave individual documents out of the compiled result.
  - Footnotes from all included documents are renumbered into one sequence.
- **Inline sizes on export:** HTML targets get a CSS class or inline style. Targets that can't show sizes (e.g. an Instagram caption) drop them with a warning in the preview.
- **Preview:**
  - The preview pane renders the output exactly as the target's converter produces it, not as the editor shows it.
  - It lists warnings, such as "footnotes will become endnotes", "caption exceeds 2,200 characters" or "3 images required".
- **Publish log:** every attempt is saved with its target, timestamp, status, returned URL and any error. Successful attempts feed the publications goal.

#### Targets

| Target | How it works | Constraints and risks |
|---|---|---|
| **Substack** | Substack has **no official public publishing API**. Plan: (1) **v1:** "Copy as Substack-ready rich HTML" plus "Open Substack editor", which the user pastes into; (2) **later, optional and flagged experimental:** a draft-creation integration based on Substack's unofficial endpoints, using the user's session cookie. | The unofficial endpoints can break without notice and may conflict with Substack's terms. They must never be the only path. |
| **Instagram** | The Instagram Graph API **Content Publishing** endpoint. | Requires a Business or Creator account and a registered Meta app. The older Facebook Login route also needs a linked Facebook Page; the newer Instagram Login route doesn't (to be confirmed in Phase 6). **Text-only posts are not possible.** Text must be rendered into images (a carousel of up to 10 images at 1080×1350) with the rest as the caption (2,200 characters max). The API fetches images from a **public URL**, so the user needs an image host (their own site/S3, or a configured upload endpoint). In practice this means a "quote card / excerpt" exporter, not full-article publishing. (These cards are generated by the exporter from text. This is separate from the v1 decision that documents can't contain images.) |
| **Personal sites** | A **user-defined endpoint**: URL, HTTP method, auth (Bearer token, Basic, API-key header), body format (JSON / form / Markdown / HTML), and a templated payload using variables such as `{{title}}`, `{{html}}`, `{{markdown}}`, `{{tags}}` and `{{slug}}`. | Ships with **presets** for common platforms: **WordPress REST** (`/wp-json/wp/v2/posts`), **Ghost Admin API**, **Micropub** (IndieWeb) and a generic webhook. Includes a "Test connection" button and a dry-run mode that shows the exact request without sending it. |

- **Credentials** are stored in the OS keychain and never in the library folder or in backups.
- **Converters** form one pipeline: editor document → intermediate AST → target format (HTML, Markdown, Instagram images and caption). Each target is a small plugin, so adding Medium or another platform later is a single module.

### 3.5 Color theme

The app ships with nine black-and-purple palettes as built-in themes, chosen in Settings → Appearance. **Palette 1 is the default.**

| # | Group | Primary | Secondary | Accent | Light variant? |
|---|---|---|---|---|---|
| **1** | Monochromatic & neutral | `#1A1A1A` | `#7B1FA2` | `#F5F5F5` | Yes |
| 2 | Monochromatic & neutral | `#0D0D0D` | `#6A0DAD` | `#E8E8E8` | Yes |
| 3 | Monochromatic & neutral | `#212121` | `#8E24AA` | `#D0D0D0` | Yes |
| 4 | Dark mode friendly | `#0A0A0A` | `#4A148C` | `#FFD700` | No (dark only) |
| 5 | Dark mode friendly | `#121212` | `#5E35B1` | `#FF6F00` | No (dark only) |
| 6 | Dark mode friendly | `#0F0F0F` | `#673AB7` | `#FFF59D` | No (dark only) |
| 7 | High contrast | `#000000` | `#9C27B0` | `#FFFFFF` | Yes |
| 8 | High contrast | `#050505` | `#8E24AA` | `#E0E0E0` | Yes |
| 9 | High contrast | `#111111` | `#7B1FA2` | `#FAFAFA` | Yes |

**What each color is used for:**

| Role | Dark variant | Light variant (palettes 1–3, 7–9) |
|---|---|---|
| Primary | Background of the page and panels | Body text |
| Secondary (purple) | Filled surfaces: selected tree row, buttons, text selection, goal progress fill, active tab | The same surfaces, plus links and focus rings |
| Accent | Body text (palettes 1–3, 7–9); a highlight only for palettes 4–6 (cursor, "goal met", streak badge) | Background of the page and panels |

**Contrast rules.** These follow from measuring the WCAG contrast ratio of every palette:

- **Accent on primary is very readable:** 10:1 to 21:1 for every palette except 5 (6.7:1, still above the 4.5:1 minimum for text).
- **Purple on the dark background is too faint for text** (1.7:1 to 3.3:1). In the dark variant, purple is therefore only ever a *fill*, with accent-colored text on top. Light accent text on the purple fills measures 4.6:1 to 8.5:1, except palette 5, whose orange on purple is 2.9:1. Palette 5 therefore uses white text on its purple fills.
- **Where dark mode needs a purple line or text** (links, focus rings, the footnote marker), the theme derives a lighter tint of the secondary color and checks that it reaches 4.5:1.
- **In the light variant, purple is readable as text on the page background** (4.6:1 to 7.9:1), but palette 3 drops below 4.5:1 on its slightly darker raised surfaces. So, as in dark mode, link and focus colors are derived: the secondary is darkened until it reaches 4.5:1 on the darkest surface.
- **Palettes 4–6 have a gold, orange or pale yellow accent,** which is tiring as body text for long sessions. Those themes use a derived neutral off-white for body text and keep the accent for highlights. This is also why they have no light variant.
- **Raised surfaces** such as the sidebar and dialogs are derived by lightening the primary color slightly (about 4–6%), so the palette stays three colors.

**Implementation:**
- Each palette is a set of CSS custom properties (`--wop-bg`, `--wop-text`, `--wop-fill`, `--wop-fill-text`, `--wop-link`, `--wop-highlight`, …), generated from the three palette colors plus the derived tints above.
- A unit test computes the contrast of every role pair in every palette and variant, and fails the build if any falls below its minimum (4.5:1 for text, 3:1 for UI lines).
- The editor and the export preview use the same tokens. Exported posts never carry the app theme: they use the target site's own styles.

## 4. Local storage

**Decision: Option A, plain Markdown files with a SQLite index.** Options B and C are kept below as a record of what was considered.

### Option A — Plain Markdown files + SQLite index (**chosen**)

```
~/WriteOfPassage/                  ← library root (user-chosen)
  Essays/                          ← project = folder
    .project.json                  ← id, name, manual order, header presets
    On Walking.md
    Drafts/
      Untitled.md
  Novel/ …
  .wop/
    library.json                   ← library marker
    index.sqlite                   ← cache: tree, search index (FTS5), and daily_stats, goals and publications rebuilt from log/
    log/<device-id>.jsonl          ← per-device event log: writing activity, goals, publications
    history/                       ← per-document version history
    trash/
```

Each document is Markdown (CommonMark plus footnote syntax `[^1]`) with a YAML header:

```markdown
---
id: 7c1e…            # stable UUID
title: On Walking
font: literata
size: 18
created: 2026-11-27T16:40:00-06:00
---
# On Walking
The first step is the hardest.[^1]

> Not all those who wander are lost.

It was, in a word, [enormous]{.size-xl}.

[^1]: Probably.
```

- **Pros:** it matches the stated formatting set, which maps cleanly to Markdown. Files can be opened in any editor, synced with Dropbox, Syncthing or iCloud, and versioned with git. The SQLite file can always be rebuilt by rescanning the folder.
- **Cons:** the app must watch for edits made outside it and reconcile them. Converting between Markdown and the editor must round-trip losslessly, which needs a strong test suite. Inline sizes need the bracketed-span extension (§3.1), which other Markdown tools show as literal brackets.

### Option B — A single SQLite database (not chosen)

All documents, the tree, goals and stats live in one `library.sqlite`. Documents are stored as ProseMirror JSON, with a plain-text copy for search and counts.

- **Pros:** one file to back up. Transactional, so a crash cannot corrupt it. Simplest code for moves, renames and queries. Supports any future formatting without format constraints. Revision history is a simple `revisions` table.
- **Cons:** documents can't be opened without the app, so lock-in is the very thing we're replacing Google Docs to escape. It doesn't work well with file-sync tools, since syncing a live SQLite file can corrupt it. An export feature is needed just to get files out.

### Option C — JSON document files + SQLite index (hybrid, not chosen)

The folder layout is the same as Option A, but each document is a `.wop.json` file holding the ProseMirror JSON and its metadata.

- **Pros:** saving and loading never loses anything, with no conversion step. Inline fonts and other rich formatting stay possible. It's still file-per-document, so it works with sync tools.
- **Cons:** the files are readable but not pleasant to read or edit by hand. Converting to Markdown or HTML is still needed for portability.

### Why Option A

- With fonts set per document and inline sizes limited to a named scale, all the required formatting fits in Markdown plus one extension.
- Human-readable files are the best guarantee against lock-in.
- One file per document is far easier to sync in v2 than a live database file, which rules out Option B.

**Keeping Markdown lossless.** Since there is no JSON fallback, the serializer is treated as critical code:

- It accepts only the formatting in §3.1. Anything else in a file (for example a table typed in another editor) is kept as raw text and shown in a plain block in the editor, instead of being silently dropped.
- Its output is canonical. Loading and saving an unchanged file produces the same bytes, so the app never rewrites files the user didn't touch, and sync and git diffs stay clean.
- A golden-file test suite, plus generated-document (property-based) tests, checks that every document survives a save-and-load round trip unchanged.

**Preparing for v2 sync now** (cheap to do in v1, expensive to add later):

- Every document and folder has a stable UUID, and nothing refers to documents by path.
- `.wop/index.sqlite` is a cache that can always be rebuilt from the files, so it never needs to be synced.
- Writing activity, goal definitions and publication records are written only to small append-only files in the library (`.wop/log/<device-id>.jsonl`), one per device, so two devices never write to the same file. The SQLite tables built from them are caches.
- Each file records which device last wrote it, so conflicts can be detected later.

## 5. Saving, history and periodic backups

### 5.1 Safe writes

- Every save writes to a temporary file, flushes it to disk (`fsync`), then renames it over the original. A crash mid-save can never leave a half-written file.
- SQLite runs in WAL mode.

### 5.2 Layers of protection

| Layer | Frequency | What it does | Retention |
|---|---|---|---|
| **Autosave** | ~2 s after typing stops, and at most every 10 s during continuous typing, plus on blur and on close | Writes the current document safely (§5.1) | — |
| **Local version history** | On significant changes (every 10 min while editing, or on close) | Snapshots the document's Markdown into `.wop/history/`. Shown as "Version history" in the editor, with diff and restore. | Every snapshot for 48 h, then hourly for 7 days, then daily for 30 days |
| **Periodic library backup** | Hourly (incremental) and daily (full), configurable | Copies the whole library to a **separate backup location**: an external drive, a NAS, or a sync folder. | Grandfather-father-son rotation: 24 hourly, 7 daily, 4 weekly, 12 monthly |
| **Manual export** | On demand | "Export library as .zip" | User-managed |

### 5.3 How the periodic backups work

- **Scheduler:** a background task in the Rust backend.
  - Runs when the app is open, and catches up on launch if a backup was missed.
  - An optional **systemd user timer** (installed from Settings) runs backups even while the app is closed. The launchd and Task Scheduler equivalents come with the v2 platforms.
- **Format:** a timestamped folder or `.zip` containing:
  - The documents.
  - A **consistent snapshot of SQLite**, taken with SQLite's online backup API or `VACUUM INTO`. The database file is never copied raw while it's open.
  - A `manifest.json` listing every file with its SHA-256 checksum, the app version and the schema version.
- **Incremental backups:**
  - Only files changed since the last backup are copied, detected by modified time plus hash.
  - Unchanged files are hard-linked to the previous snapshot where the file system allows it (rsync `--link-dest` style), so each snapshot looks complete but costs little disk space.
- **Optional git mode:** the library becomes a local git repository through `git2`, with an automatic commit each hour. This gives full history and makes pushing to a private remote a one-click off-site backup.
- **Verification:**
  - After each backup, the manifest checksums are checked.
  - Weekly, a test restore is run into a temporary directory.
  - Failures show a persistent warning in the status bar, never a silent log line.
- **Restore UI:** Settings → Backups lists snapshots with date, size and document count. From there the user can restore the whole library, a single project or a single document. A restore never overwrites in place: it first takes a backup of the current state.
- **Encryption (optional):** encrypted backups (e.g. `age`), with the key kept in the OS keychain, for backups stored on cloud or sync folders.
- **Off-site:** the user can point the backup location at any folder, including a synced one (Dropbox, Syncthing, Nextcloud). A built-in S3 or WebDAV target is a later option.

## 6. Milestones

Each phase links to its detailed spec. The rough sizes are estimates for one developer, about 23 weeks in total.

| Phase | Scope | Exit criteria |
|---|---|---|
| **[0. Foundations](specs/phase-0-foundations.md)** | Tauri + React scaffold, CI on Linux (lint, test, build AppImage, `.deb` and `.rpm`), library-root picker, settings store, theme tokens and contrast test (§3.5) | An empty, themed app builds and runs on Ubuntu LTS and Fedora, under both GNOME and KDE |
| **[1. Storage](specs/phase-1-storage.md)** | Markdown serializer (canonical output, footnotes, size spans, raw-text blocks for anything unsupported), safe writes, file watcher, SQLite index rebuilt from the files | Golden-file and property-based round-trip tests pass; reopening and saving an unchanged file leaves it byte-identical |
| **[2. Editor + Projects](specs/phase-2-editor-and-projects.md)** | The full formatting set from §3.1 (including inline sizes), header presets, the Projects tree with drag-and-drop, trash, search | The user can write and organize a real project end to end |
| **[3. Backups](specs/phase-3-backups.md)** | Version history, scheduled backups, rotation, verification, restore UI, closed-app backups (systemd timer), secrets module (OS keychain + encrypted fallback), optional encryption | A simulated crash or deleted file can be recovered |
| **[4. Goals](specs/phase-4-goals.md)** | `daily_stats` tracking, goal CRUD, progress, streaks, history chart | Goals across all scopes and periods are computed correctly (unit tests around week, month and year boundaries and time zones) |
| **[5. Export framework](specs/phase-5-export-framework.md)** | Project compiler (one document, renumbered footnotes), converter pipeline, preview pane, publish log, target credentials (via the Phase 3 secrets module), custom-endpoint target with WordPress, Ghost and Micropub presets | A compiled project is published to a test WordPress or Ghost instance from the preview |
| **[6. Substack + Instagram](specs/phase-6-substack-and-instagram.md)** | Substack copy/open flow; Instagram image-card renderer, image hosting configuration and Graph API publishing | A carousel post is published to a test Instagram Business account |
| **[7. Polish + 1.0](specs/phase-7-polish-and-release.md)** | Onboarding, import from Google Docs (.docx and Takeout via `mammoth`; images are dropped with a notice), accessibility pass, opt-in update checks with in-app updates for every package format, Linux packaging (AppImage, `.deb`, `.rpm`) | 1.0 release for Linux |

## 7. Proposed repository layout

```
write-of-passage/
  src/                  # React UI
    editor/             # TipTap setup, extensions (footnotes, presets)
    panels/projects/
    panels/goals/
    export/             # preview UI, target config forms
  src-tauri/            # Rust backend
    src/storage/        # library, serializer, file watcher, safe write
    src/backup/         # scheduler, snapshots, rotation, restore
    src/stats/          # daily_stats, goal evaluation
    src/publish/        # targets: substack, instagram, http_endpoint
    migrations/         # SQLite schema
  tests/e2e/
  docs/
    PLAN.md
    specs/              # one detailed spec per phase
```

## 8. Risks

| Risk | Mitigation |
|---|---|
| Substack has no official API | Copy/paste flow is the main path. The unofficial integration is opt-in, labeled experimental, and isolated in one module. |
| Instagram is image-first, needs public image URLs, and needs a Meta app registered by the user | Treat it as an "excerpt / quote card" target. Document the setup clearly. Support user-provided image hosting. The user's own app in development mode can publish to their own account, so no Meta app review is needed (confirmed at the start of Phase 6). |
| Markdown round-trip loses information | Serializer only allows the §3.1 formatting; canonical output; golden-file and property-based tests in Phase 1; unsupported Markdown is kept as raw text, never dropped |
| Size spans look odd in other Markdown tools | Only four named sizes; headings remain the main way to make large text; the export pipeline always converts spans properly |
| No Secret Service on some Linux desktops | Detect it at startup and fall back to a passphrase-encrypted credentials file |
| WebKitGTK renders differently from the Chromium-based webviews used on other platforms | Test the editor on WebKitGTK from day one; Linux is the only v1 target anyway |
| Edits made outside the app conflict with an open document | File watcher plus a "file changed on disk — reload / keep mine / compare" prompt |
| Goal maths around time zones and week boundaries | Store UTC timestamps plus the local date; property-based tests |

## 9. Decisions and v2 scope

### Decided

| Question | Decision | Effect on the plan |
|---|---|---|
| Inline fonts and sizes | Fonts are set per document; **sizes can change within a document** | Inline size mark stored as bracketed spans (§3.1) |
| Storage | **Option A: Markdown files + SQLite index** | §4; Phase 1 builds the serializer directly, with no fallback format |
| Export unit | **One compiled document** per export | Project compiler in Phase 5 (§3.4) |
| Pages metric | **Words-per-page conversion** (default 250) | §3.3 unchanged |
| Images in documents | **Not in v1** | Editor, storage and import ignore images; Instagram cards are generated by the exporter |
| Launch platforms | **Linux only**; macOS and Windows in v2 | Linux-only CI, packaging and secret storage (§2) |
| Supported Linux setups for 1.0 | **Current Ubuntu LTS and Fedora, each on GNOME and KDE** | Four test configurations; covers both GNOME Keyring and KWallet |
| Links and lists | **Both supported**: absolute `http`/`https`/`mailto` links; bulleted and numbered lists up to 4 levels | §3.1; Phase 1 spec §4.4–4.5, with matching changes in Phases 2, 5, 6 and 7 |
| Inline size scale | **Four sizes** (small, normal, large, x-large) for now | §3.1 unchanged |
| Multi-device sync | **v2 goal** | v1 storage prepared for sync (§4) |
| Color theme | **Nine black-and-purple palettes**, palette 1 as the default | Theme system and contrast rules (§3.5) |

### v2

- **macOS and Windows:** CI and signed builds for both, OS keychains, launchd and Task Scheduler for closed-app backups. Test the editor in their webviews.
- **Multi-device sync:** first through any sync folder (Syncthing, Dropbox, Nextcloud) with conflict detection and a merge screen. Later, possibly a CRDT layer (Yjs or Automerge) for true merging.
- **Images in documents:** stored as files next to each document (e.g. `On Walking.assets/`) and referenced with standard Markdown image syntax. Uploaded to targets during export.

### Still open

None at the moment.
