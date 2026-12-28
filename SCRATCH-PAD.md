# SCRATCH-PAD.md

A running log of important project discoveries, improvements, and ideas.

## Bug Fixes

<!-- Document discovered bugs and their fixes. -->

- **Found by the Phase 1 property tests, and fixed in the serializer** ([Phase 1 §5.2](docs/specs/phase-1-storage.md)):
  - A footnote reference straight before a link or size span (`[^1][a](u)`) reads as a reference link and the footnote is lost. This includes the spec's own rule for a footnote inside a link (`[a](u)[^1][b](u)`). The reference now moves after the link or span.
  - Sized text starting with `^` wrote `[^1]{.size-sm}`, which reads as a footnote reference; `(` after a reference made a link (`[^1](x)`).
  - A nested numbered list starting at 7 can't interrupt its item's text, and an empty nested item (`  -`) after the parent's text is a setext underline.
  - An unclosed code fence swallowed the footnote definitions written after it.
  - A body opening with `---` … `---` read back as front matter.
  - A duplicate footnote definition kept as `Raw` became the first definition on the next read, once the real one moved to the end.

- **Found by the first weekly fuzz run (2026-12-14), and fixed in the serializer:** U+FEFF that wasn't first in a file (`"\n\u{feff}"`) was kept as text, but serializing put it first, where the next parse stripped it as a byte-order mark. A body that starts with U+FEFF now gets an empty `---`/`---` front matter, the same guard used for a body that looks like front matter. The property tests' input alphabet now includes U+FEFF, so they find this one without the fuzzer.
- **Found by the second weekly run (2026-12-15, run by hand), and fixed in the parser:**
  - A NUL byte kept in raw text came back as U+FFFD, which CommonMark reads it as. The parser now turns NUL into U+FFFD before anything reads the file.
  - Blank-line checks used Rust's `trim()`, which also strips U+000B, U+000C and Unicode spaces such as U+00A0; CommonMark counts only spaces and tabs. A line holding just U+000B was dropped from raw text. `parse::is_blank` now decides.
- **Flaky Rust tests from Phase 4, fixed:** failpoints are global to the test process, so `storage::scan` and `goals::append-words` fired in other tests running at the same time, and the race test's callbacks fired on other tests' calls. Its spawned tick could also outlive its `FailScenario` and meet the next test's `append-words`. Those two failpoints now fire only for the library root given as their argument (`return(<root>)`). The race test acts only on its own thread and joins the threads it starts. Before: 4 of 10 full runs failed; after: 0 of 15. The older backup and history failpoints have the same global pattern but haven't been seen to flake.

- **Found while building Phase 3:**
  - "Back up now" hung in the e2e run. The command read the backup identity from the keyring up front, on an async runtime thread, even with encryption off; the blocking Secret Service call stalled there. The identity is now looked up only when an encrypted snapshot needs checking or opening, on the backup's own thread.
  - Snapshot names have one-second precision, so two backups in the same second (a manual "Back up now" straight after a scheduled run, or the retry after a failed check) collided and the second failed. The writer now moves to the next free second.

- **Found in the first hands-on test of Phase 3** (reproduced with throwaway WebDriver specs before fixing):
  - A whole-library restore made right after a backup emptied the library. The `pre-restore` snapshot took part in GFS rotation, and as the newest in its hour it pushed out the hourly snapshot being restored. `replace_library` then deleted the library's contents (and `.wop/library.json`) before finding the source gone, and the app was left with no library open. Pre-restore snapshots now sit outside the tiers (kept 30 days on their own), and the restore copies the snapshot into `.wop-restore/` first, swapping it in only once the copy is complete. The library is reopened whether the restore worked or not.
  - With `.wop` deleted too, the pre-restore backup failed (no folder for the lock file), and so did its fallback to this computer: after any earlier success, a missing base folder counts as an unplugged drive. The lock now recreates `.wop`, and the fallback's base folder is created first.
  - The "Quit anyway" banner rendered under open dialogs, so a window whose save failed couldn't be closed without killing it. It's now portalled above every dialog.
  - After the library folder was deleted, the first-run screen could only make a new library, with a new id, so the old backups were unreachable. It now says the library is missing and offers "Restore from a backup…", which lists every library's backups and restores into the folder, keeping the library id.
  - Trash entries whose files were deleted outside the app were still listed, and restoring them failed. They're left out of the list now (Empty Trash still removes them), and the window refreshes the tree and Trash when it regains focus, since `.wop/` isn't watched. A failed tree or Trash read no longer leaves the other stale.
  - Daily backups and "Back up now" made a new snapshot even when nothing had changed. They now report "Nothing changed" unless the fingerprint (plus whether encryption is on) differs from the last good snapshot's; pre-restore snapshots are always made.
  - `backup::run` tests failed now and then with `Busy`: a child process forked by another test can hold a copy of a just-released lock until it execs. Taking the backup locks now retries for up to half a second.
  - The file watcher stopped noticing deletions (and new project folders) once the app had been open a little while. notify reports `Access(Open)` whenever a folder is opened, the watcher counted that as a change, and every rescan opens the root: a loop of rescans whose events kept the 300 ms debounce from ever going quiet, so real changes waited (found running QA steps 8–10 against a release build; over 1,000 open events in a minute). Access events are ignored now, and only relevant events restart the debounce. `RUST_LOG=wop_lib::storage::watcher=debug` logs each event.
  - Choosing a new backup folder after any earlier success (QA step 4: a same-disk folder, then a USB drive) gave "The backup folder isn't available": the unplugged-drive rule treated any missing base folder as the wrong drive once the library had ever backed up. The status file now records which folder the last success went to (`success_location`), and only that folder gets the rule.
  - On NVIDIA's proprietary driver (GTX 1080 Ti, Wayland), WebKitGTK's DMA-BUF renderer left bands of the window unpainted whenever it regained focus (Alt+Tab, or the folder dialog closing), which also hid the backup folder messages. `WEBKIT_DISABLE_DMABUF_RENDERER=1` fixed it, so `main` now sets it when `/proc/driver/nvidia/version` exists, unless the user already set it; the log says when it did.
  - With unchanged libraries no longer getting new snapshots, a drive that came back after a day or more with nothing changed left the badge amber or red for good: "overdue" counted only from the last new snapshot. A run that finds the newest snapshot still matching the library now records `current_at`; overdue counts from the later of the two, and the badge says "Backup up to date". A change still waiting for its hourly run doesn't count.
  - **Found by the /ship review of the Phase 3 branch:**
    - A whole-library restore with the drive unplugged recorded its fallback pre-restore copy as a success, so the next run treated the drive's empty mount point as a new folder and backed up onto the system disk. The fallback pre-restore now runs with a throwaway status (`service::pre_restore`).
    - Turning encryption off and on again overwrote the stored identity, stranding earlier archives. `encryption_identity` reuses the stored one.
    - With unchanged libraries skipping their daily snapshot, the weekly test restore (dailies only) almost never ran. It now uses the newest good unencrypted hourly or daily.
    - Rotation applied the encrypted limits (6 months) to old unencrypted snapshots as soon as encryption was turned on. Each format now keeps its own tiers.
    - A backup failing its check twice was retried every minute, writing two full `_FAILED` copies each time. `last_failed` holds the next scheduled try off for an hour.
    - A restore failing mid-swap said "Your library wasn't changed" over a half-replaced library. The current contents now move aside (`.wop-replaced`) and the swap is undone on failure; only an undo that fails is reported as incomplete.
    - Pre-restore copies kept on this computer were pruned by the fallback rules (3 copies, 7 days); they now stay their 30 days.
    - Overlapping runs could write back stale local status: a status lock (`backup-status-<id>.lock`) now covers the read-modify-write.
    - A scheduled backup already running during a whole-library restore could snapshot a half-swapped library. The restore waits for and holds the library's backup lock while it swaps.
    - A failed encrypted archive left its `.sha256` behind; it's renamed along with the archive now.
  - `color-scheme` was always `dark light`, so native controls (the block-style menu) were drawn dark in light mode. The theme controller now sets it to the resolved variant. Checkboxes are drawn in CSS so they use the theme fill with a centred tick.

- **Found while building Phase 4:**
  - `backup::restore` tests failed now and then in a full `cargo test` run (also on `main`) with a "failpoint" error. The mid-swap test turns on `backup::restore-move-in` in-process, and the other two tests that move files through that point ran in parallel. They now hold `fail::FailScenario`'s lock while they run.
  - The e2e test's "+50 within 3 seconds" took 3.7 s: autosave takes 2 s, and the panel's 2-second refresh throttle was already armed by a `goals://changed` that had nothing to do with goals. Every settings save (recent documents, tree state) reset the goal rules and announced a change. Rules now announce only when they differ.
  - Found in Phase 4 QA step 12: a goal event's `tz` label came from `iana_time_zone`, which reads `/etc/localtime` and ignores `TZ`, while `date` comes from chrono, which honours it. Under `TZ=Pacific/Kiritimati` a line said `"date":"2026-12-15","tz":"America/Chicago"`. The label now follows `TZ` when it names a zone (`goals::batch::zone_name`). Only the label was wrong; nothing reads it, and the numbers were right.
  - From the review before the Phase 4 pull request:
    - Edits made while the app was closed counted as outside edits on the day the library was next opened, because the startup scan reported them. A library's first scan now sets a baseline (`State::scan_source` starts as `None`) and keeps it if that scan fails.
    - "Don't count this paste" took the words off net goals only: a negative manual entry is stored as removed words, which gross goals and the writing streak ignore. It now writes `"paste": true`, stored as negative added words, dated the day of the paste.
    - Opening a library that's open in another window saved it as the library to open next time, because the path was saved before the lock was refused. The path is saved after the library starts.
    - A status read could count a batch twice, or miss it, while a tick was writing it: the batch was read and written under separate locks. The batch lock is now held from taking a batch until it's in the cache, and from reading the batch until the cache is read.
    - A minute of writing was lost if appending it to the log failed (a full disk). Batches that couldn't be appended go back in the `Batcher` and are tried first next time.
    - A failed scan after "Replace current" left `scan_source` at `Editor`, so the next outside edit counted as editor writing even with outside edits turned off. It's reset before the scan.
    - Page targets with tenths showed rounded ("/ 3 pages" for 2.5), and the streak threshold box couldn't be emptied to type a new number.
  - Before the Phase 4 change, "Replace current" for a document restored from a backup reached goals as an outside edit. It's an edit made in the app, so its rescan now records `source: "editor"` (`State::scan_source`).

- **Found by CI on the Phase 2 pull request:**
  - Raw text could be read back as part of the block before it: a supported list after a `Raw` list of the same kind (for example a task list then a bulleted list, which another tool wrote with different markers), or indented raw text after a list. Lists are written with their marker at the left edge, so text that sat outside the list in the original file can land inside it. The Phase 1 property test found the second case (`" - a\n\n  \\\n---\n"`). When a raw block is next to another block, the serializer now checks whether the pair reads back as written, and puts an empty `<!-- -->` comment between them if it doesn't. This also lifts the old limit where a list after a raw list stopped being editable.
  - Esc only closed a dialog while focus was inside it, and a tree refresh can take focus back after a dialog opens. Dialogs now take Esc first (`src/app/escape.ts`), wherever focus is, and only the topmost one closes.
  - The tree draws its rows by position, so a refresh that shifts rows rebuilds an open rename box with the old name. The e2e tests now fill in a name and press Enter in one step. In the app, typing in a rename box can be lost only if the library changes on disk at that moment (see Open Questions).
- **Found in the first hands-on test of Phase 2:**
  - Successful moves and trashes were never put on the tree's undo stack, and the refresh after them was skipped. The action helper used `null` to mean "failed", but Tauri commands that return nothing resolve with `null` too. The helper now wraps its result, and the unit test mocks resolve with `null` like the real commands.
  - Ctrl+Shift+Enter did nothing while the tree had focus: the tree claimed every Enter for "open", modifiers included. It now claims plain Enter only.
  - In focus mode the editor didn't reach the bottom of the window. The window was a grid whose first row was sized to its content, and with the status bar and banner gone, the panels landed in that row. It's a flex column now.
- **Found while building Phase 2:**
  - SQLite enforces the index's `parent_id` foreign key (rusqlite's bundled build turns foreign keys on). Rows are inserted in `rel_path` order, so a trashed document (under `.wop/trash/`) came before its parent, and a trashed item can outlive its parent. `Index::sync` now defers the check to commit, and the scan clears the parent of trashed rows whose parent is gone.
  - Modals rendered inside the Projects panel were painted over by the editor, whose scroll area is positioned and comes later in the page. Dialogs, menus and the quick-open palette now render through a portal on `<body>`, with a z-index.
  - Creating a document opened it at once, and the editor took the focus from the tree's rename box, so the default name was submitted. A new document now opens once its name is set.
  - ProseMirror's `liftListItem` merges the selected items into one before lifting, which list items with a single paragraph can't hold, and `wrapInList` can't put two paragraphs in one item. "Paragraph" on several list items lifts them one at a time (one undo step), and the list shortcuts wrap each paragraph on its own and let the merge plugin join them.
  - Splitting a quote paragraph picked `attribution` as the next block, because the content expression allows it there. Enter in a quote splits into a paragraph explicitly.
  - Deleting the last footnote left an empty, id-less footnote, because ProseMirror refills a list that can't be empty. The whole list goes instead.

- **Found by the weekly property run (2026-12-15), and fixed in the serializer:**
  - A footnote definition kept as raw text was only noticed when `[^` started the block. Indented (`   [^1]: >`) or on a later line, its label wasn't avoided, so a real footnote got the same number and the two collided on the next read. Every line of raw text is now checked, after up to three spaces.
  - `absorbs` compared only the first block read back. Raw text that reads alone as a footnote definition has no blocks, so any following block looked absorbed, and `<!-- -->` was added again on every pass. It now compares all the blocks, which also catches text pulled into a footnote definition.

## Performance & Efficiency

<!-- Document performance improvements and optimization opportunities. -->

- **FTS5 has no index on `UNINDEXED` columns,** so `DELETE FROM doc_text WHERE id = ?` scans every document's text. Replacing each document's text that way made a 2,000-document rebuild take 15 s. A `doc_rowid` table (id → FTS rowid) brings it to about 0.9 s on a 12-thread laptop (0.3 s parsing in parallel, 0.6 s writing the index).

- **CI ran every job twice per pull-request push** (a `push` run and a `pull_request` run, in separate concurrency groups and cache scopes), about 10 min of runners each, and pushed the Actions cache past its 10 GB limit. `push` now runs only on `main`. A `plan` job hashes each job's inputs (`git ls-files -s` over a pathspec) and skips any job with a pass marker in the cache for that hash, so a push re-runs only failed jobs and jobs its changes affect. Build's marker is the packages cache, which e2e restores when build is skipped. `workflow_dispatch` with `full` forces every job. `tauri-driver` is pinned and cached instead of compiled each run.

- **Phase 4 goal budgets** (`goals_budget`, release build, 12-thread laptop): replaying 219,000 log lines takes about 0.66 s, and `goals_status` with 10 goals over 5 years about 14 ms. The first version took 1.9 s and 74 ms: every line was parsed twice (to a `Value`, then the event), the upsert was prepared again for each line, and each goal ran its own aggregate back to its creation date for the streak. Lines now parse straight into the event (classifying only failures), the statement is cached, and one query per status loads per-day, per-project totals that every goal buckets in memory.

- **Phase 2 budgets, measured in the debug build under Xvfb:** opening a 100,000-word document takes about 0.7 s, and the 95th-percentile keystroke (transaction, DOM update and forced layout) in a 50,000-word document is about 6 ms. The release build should do better.

## Potential Features

<!-- Document ideas and potential enhancements for future consideration. -->

- **Warn when a library or backup location is inside a git repository.** The app would look for a `.git` folder in the parent folders and ask for confirmation. Discussed for the Phase 0 picker, but not adopted; the README has a warning instead.
- Unofficial Substack draft creation, opt-in and experimental ([Phase 6 §2.5](docs/specs/phase-6-substack-and-instagram.md)).
- Instagram sign-in through OAuth with a loopback or custom-scheme redirect, instead of pasting a token.
- IndieAuth sign-in for Micropub.
- Updating or deleting a post after it's published. Today every publish creates a new post.
- WordPress tags (the API needs numeric tag ids, so they're skipped in v1).
- An APT and RPM repository, so updates can also arrive through the system package manager (the in-app updater already handles `.deb` and `.rpm`).
- A Flatpak and a Flathub listing. Flathub requires `io.github.e_mason03.WriteOfPassage` (underscore), which differs from the app's ID, so the Flatpak would need its own desktop file name, AppStream ID and window ID, and a way to set the window ID without Tauri's `identifier` (for example GLib's `set_prgname`).
- S3 or WebDAV backup targets.
- Tell the user when a save had to simplify bold or italic (`serialize_report` already returns this), so it isn't silent.
- Show the unreferenced footnotes the parser creates from duplicate definitions, with an option to delete them.
- Reopen the last document on launch. Phase 2 starts with nothing open.
- A "restart numbering" alternative for lists, if users ask: today it takes a paragraph between two lists (Phase 2 §2.4).
- **Git mode** ([Phase 3 §9](docs/specs/phase-3-backups.md)), the phase's stretch goal, wasn't built. It may slip to Phase 7 as the spec allows.
- A proper document menu. Phase 3's "Version history…" is a History button on the editor toolbar for now, with Ctrl+Shift+H.
- Show the snapshots' history in the restore screen's tree, so a document can be restored from a version other than the snapshot's.
- **Re-enter the recovery key** in Settings → Backups, to put the backup key back in the secret store. Found in Phase 3 QA step 11: once the key is gone from the keyring (a new machine, a reset keyring, a reinstall), new backups stay encrypted, but every restore needs the key typed in and nothing can take it back. Check the typed key matches `backup.recipient` before storing it.
- **Hide or flag empty snapshots in Restore…** Found in Phase 3 QA: after a whole-library restore of an emptied library, the newest entry is its `pre-restore` copy with 0 documents, so the top of the list is the least useful choice. Maybe point at the newest hourly or daily instead.
- v2: macOS and Windows, multi-device sync (maybe a CRDT layer later), and images in documents.

## Technical Discoveries

<!-- Document important architectural insights, patterns, and implementation details. -->

- **Purple can't be used for text on the dark backgrounds.** The palettes measure 1.7:1 to 3.3:1, below the 4.5:1 minimum, so dark mode uses purple only as a fill. Palette 5's orange accent on its purple measures 2.9:1, so that theme puts white text on purple fills. Lighter tints for links and focus rings are derived from the palette. See [PLAN §3.5](docs/PLAN.md).
- **Markdown has no syntax for text size,** so inline sizes are stored as Pandoc bracketed spans (`[text]{.size-lg}`). Other Markdown tools show the brackets literally.
- **pulldown-cmark emits no events for link reference definitions** (`[ref]: https://…`). Building a document only from block events would silently delete them on save, so the parser checks that every non-blank byte belongs to some block and keeps anything left over as raw text ([Phase 1 §5.1](docs/specs/phase-1-storage.md)).
- **Markdown can't keep two lists of the same kind apart** when they're next to each other; they merge into one. So the editor merges them too, and there's no "restart numbering" in the middle of a list.
- **Substack has no official publishing API.** v1 uses copy as rich text, then paste into Substack's editor.
- **Instagram's API can't post text on its own.** Images must be JPEG and fetched from a public URL, carousels hold up to 10 images, captions are limited to 2,200 characters and 30 hashtags, and links in captions aren't clickable.
- **Tauri's updater supports AppImage, `.deb` and `.rpm` on Linux** (`.deb` since `tauri-plugin-updater` 2.1.0; all Linux formats in later versions; checked November 2026 against 2.10.1). Installing a `.deb` or `.rpm` update shows a `pkexec` password prompt.
- **inotify has a per-user watch limit** (`fs.inotify.max_user_watches`). Very large libraries need the polling fallback in [Phase 1 §7.6](docs/specs/phase-1-storage.md).
- **Tauri system package names (checked November 2026).** The Tauri prerequisites lists are correct for Ubuntu 26.04 and Fedora 45. On Ubuntu 26.04, the WebDriver package is now `webkitgtk-webdriver`, not `webkit2gtk-driver`, which no longer exists. On Fedora 45, `WebKitWebDriver` ships only in `webkitgtk6.0`; neither `webkit2gtk4.1` nor `webkit2gtk4.1-devel` includes it. `libxdo-devel` comes from the `xdotool` source package. GitHub's `ubuntu-26.04` runner label is generally available.
- **WebKitGTK's `prefers-color-scheme` doesn't follow GNOME's dark style.** It reads GTK 3's `gtk-application-prefer-dark-theme`, so a Tauri app reported light on a dark desktop. tao 0.37.3 (18 November 2026) fixes `set_theme(None)` by reading the XDG portal's `color-scheme` (with the `dbus` feature, on by default in `tauri`), and sends theme-changed events to each window. `tauri` 2.12.7 depends on tao `^0.37.0`. An explicit `set_theme(Some(..))` is still overridden by desktop changes (tao #1382, open). The app follows Tauri's window theme instead of the media query ([Phase 0 §7.2](docs/specs/phase-0-foundations.md)).
- **`cargo add` picks crate versions that fit the package's `rust-version`.** With `rust-version = "1.85"` it chose `tauri-plugin-dialog` 2.7, which `tauri build` then refused because the npm package was 2.8 (the CLI requires matching major and minor versions). The manifest has no `rust-version` now.
- **WebKitWebDriver screenshots are unreliable under Xvfb.** `saveScreenshot` returns a stale frame and the next command hangs, and grabbing the X display shows black. The e2e suite checks the DOM; visual checks are manual (`docs/qa/phase-0.md`).
- **Tauri names Linux bundles and the desktop file after `productName`,** so they come out as `Write of Passage_0.1.0_amd64.deb` and `Write of Passage.desktop`. Phase 7 must rename the release files to match the README and the desktop file to `io.github.e-mason03.WriteOfPassage.desktop`.
- **WebdriverIO only logs errors thrown in `onPrepare`,** so a failed app build used to run the e2e tests against a stale dev-mode binary, which loads `localhost:1420` and shows "Connection refused". The config now exits on a failed build.
- **pnpm 12 blocks dependency install scripts until they're approved.** `pnpm-workspace.yaml` allows `esbuild` and denies `edgedriver` and `geckodriver`, which only download browser drivers this project doesn't use.
- **typescript-eslint 8.74 supports TypeScript below 6.1 only,** so the project pins TypeScript `~6.0.3`, as the Tauri template does. pnpm picks TypeScript 7 (the native compiler) by default.
- **The neutral body text for palettes 4–6** wasn't fully specified ("a neutral off-white chosen by the search"). `deriveTokens` starts from OKLCH lightness 0.92 with no chroma (about `#E4E4E4`), and searches lighter only if it misses 4.5:1 on `--wop-surface-2`. Colour mixes (muted text, border) use OKLab, which avoids hue problems with greys.
- **The app ID is `io.github.e-mason03.WriteOfPassage` everywhere** (decided November 2026). Tauri's `identifier` allows only letters, digits, hyphens and periods, so it can't use the underscore form. Flathub, however, requires it: hyphens in the domain part must become underscores, because D-Bus names allow a hyphen only in the last component ([Flathub requirements](https://docs.flathub.org/docs/for-app-authors/requirements), [Flatpak conventions](https://docs.flatpak.org/en/latest/conventions.html)). So a Flathub listing would need a separate ID.
- **Tauri's `identifier` sets the window's ID only with `app.enableGTKAppId`,** which is off by default (checked in `tauri` 2.12.7 and tao 0.37.3). Without it, GTK has no application ID and the Wayland app ID is the binary name. The identifier also sets `~/.config/<identifier>/`, where the window-state plugin saves its file.
- **`.gitignore` ignores `.wop/` folders anywhere** (`**/.wop/`), so a stray library inside the repo never leaks its search index, version history or logs. Its `.md` files would still be tracked.
- **`.gitignore` can't recognise a library by its contents,** so a library created in an uncovered folder inside the repo would be tracked.
- **CommonMark backslash escapes only work on ASCII punctuation,** so a quote paragraph starting with `— ` that isn't an attribution is written with the entity `&#x2014;`, and attribution detection checks the source text ([Phase 1 §5.1](docs/specs/phase-1-storage.md)).
- **A parent page can't attach listeners inside a sandboxed iframe without `allow-same-origin`.** The export preview injects its own link handler that uses `postMessage` instead ([Phase 5 §3.1](docs/specs/phase-5-export-framework.md)).
- **`cosmic-text` (through `fontdb`) can't load WOFF2,** so fonts are bundled as TTF only.
- **SQLite allows NULL in non-integer primary key columns, and treats each NULL as distinct,** so upserts on such keys silently insert duplicates. `daily_stats.doc_id` uses `''` instead.
- **pulldown-cmark 0.13's events, as the parser relies on them:** each unescaped `[` and `]` is a text event of its own; an escaped character's text event starts after its backslash, so "is this bracket real" means counting the backslashes before it; a footnote reference with no definition comes out as plain text; and link reference definitions produce no events at all.
- **CommonMark can't express every bold/italic combination.** `**a.**b` isn't bold (a closing `**` after punctuation needs whitespace or punctuation after it), and overlapping bold and italic inside a word mis-parse. The serializer parses each run it writes and simplifies the marks when they don't read back ([Phase 1 §5.2](docs/specs/phase-1-storage.md) rule 1). In 200,000 generated documents with random marks this kept the words every time.
- **Hand-wrapped Markdown becomes `Raw`.** A soft line break isn't in the closed format and the spec lists no normalization for it, so a paragraph wrapped at 80 columns by another editor is kept as raw text. Joining lines with spaces would be a reasonable normalization if users ask for it.
- **ICU and UAX #29 disagree on Chinese, Japanese and Thai words.** `Intl.Segmenter` uses dictionaries (我们 is one word); Rust's `unicode-segmentation` counts each Han character and Hiragana character, and Thai per grapheme. The TypeScript counter re-splits word segments in those scripts to match Rust, and the shared fixtures cover it.
- **notify's inotify backend watches `.wop/` too if the root is watched recursively.** The watcher watches the root without recursion and each project folder recursively instead, adding a watch when a project folder appears.
- **`tiptap-footnotes` (4.0.1) doesn't fit the AST,** so footnotes are a custom extension (`src/editor/extensions/footnotes.ts`). Its footnotes hold `paragraph+` (ours hold one paragraph of inline content), it deletes unreferenced footnotes straight away without asking, and it writes `referenceNumber` attributes into the document on every renumber, which would set the dirty flag on a document that was only opened.
- **Footnote sync and list merging skip transactions marked `preventUpdate`**, which is how a document is loaded, so opening a file never changes it (the no-op save rule, Phase 1 §5.3).
- **TipTap's autolink can't make the linking its own undo step,** because appended transactions join the typing's history event. Automatic linking is a `handleTextInput` handler that dispatches the link in a transaction of its own, after `closeHistory`.
- **TipTap's `HardBreak` binds Ctrl+Enter,** which Phase 2 uses to open links, so the schema rebinds hard breaks to Shift+Enter only.
- **Search snippets mark matches with U+E000 and U+E001,** not `[` and `]` as in Phase 1, so brackets in the text aren't mistaken for matches.
- **A synchronous Tauri command runs on the main thread,** so a slow one freezes the webview. Phase 2's tree commands are quick, but anything that can take long (like `index_rebuild`) must stay `async`.
- **WebKitWebDriver quirks the e2e tests work around** (WebKitGTK 2.5x under Xvfb):
  - A burst of keys with no gap loses characters, mostly spaces. At 15 ms per key (far faster than anyone types) everything arrives.
  - WebKit reports a selection changed by Shift+Arrow asynchronously, so a shortcut sent straight after can see the old selection.
  - Typed capitals lose Shift after pointer actions such as a right-click.
  - A right-click stalls for about 2 seconds when the app cancels the context menu, and after some sequences never returns. The tests open context menus with Shift+F10.
  - Clicking or pressing keys in a `<select>` can block on GTK's native popup, so the Move dialog uses radio buttons.
  - The tree's rename box isn't "displayed" by WebDriver's rules, so tests wait for focus instead.
  - Killing `tauri-driver` leaves the app it launched running. `wdio.conf.ts` now ends every app started with the run's throwaway HOME.
- **Phase 4 decisions where the spec left room:**
  - The index caches two tables the spec doesn't list: `manual_entries` (the Entries list, and what a revoke has to undo) and `revoked` (so a revoke read before its entry, from another device's log, still applies). `publications` has a `draft` column, so `count_drafts` is a filter rather than a replay.
  - Goals read and write the index through a second SQLite connection (WAL, 5 s busy timeout), so goal calls never wait on the library's lock.
  - The batch still open (up to a minute of writing) is added on top of the cache when goals are evaluated, so progress moves within seconds of a save but the log still gets one line a minute.
  - `remaining` follows §4.3 literally: at −300 net words with a 1,000 target, 1,300 remain. Only the bar stops at 0.
  - A goal's streak counts back only to the period it was created in; writing before then counts toward that first period (§4.3) but can't lengthen the streak.
  - Editing a goal's metric or period starts its target history again; editing only the target adds a `target_changes` entry from the current period. `target` stays the first target.
  - "n/day to go" rounds up to the next 10 words (or 0.1 pages), so following it reaches the target.
  - The writing streak counts manual word additions and follows `count_external_edits`.
  - The large-paste toast is for saves from the editor only; outside edits count without asking.
  - The reminder fires when its time passes while the app is open; opening the app after the time doesn't fire it that day. The day it last fired is kept in the index's `meta` table.
  - A log shorter than its cursor (restored from a backup) or a log that's gone means a full replay. Logs are append-only, so a restored log is always a prefix of the current one, and the length check catches it.
  - The library lock (`.wop/app.lock`, Phase 4 §7) waits up to 3 seconds, because a copy that's closing (or the e2e runner's previous session) can still hold it for a moment. Reopening the library already open keeps the lock.
  - The goal's Pages target accepts tenths; Words and Publications whole numbers.
- **Phase 4 changes from manual QA (not in the spec):**
  - "Adjust words" takes a positive number and a "Take these words away" checkbox, instead of a signed number.
  - `goals.show_streaks` (default on) hides the writing streak and each goal's "×n" streak. Streaks are still worked out; only the display changes, and the daily threshold is greyed out while they're off.
  - `goals.celebrate` (default on) shows a "Goal reached" message in the middle of the window when a goal goes from short to met within the same period. It can be turned off in Settings → Goals or from the message itself. It doesn't fire on launch, for a goal created already met, or twice for one goal in a period, even if deletions take the goal back below its target. It leaves focus in the document, so typing carries on, and closes after 10 s unless hovered or focused. It's in the Shell, not the panel, so it shows with the Goals panel hidden.

- **`tauri-plugin-single-instance` hands a second launch to the running app,** so `--backup-now` must be handled before the plugin is set up ([Phase 3 §6](docs/specs/phase-3-backups.md)).

- **keyring 4 is an all-in-one crate for its CLI.** The library API is `keyring-core` plus a store crate; the app uses `zbus-secret-service-keyring-store` with `rt-tokio-crypto-rust`. Its calls block, so they run on plain threads, never on a Tokio worker (checked November 2026, keyring-core 1.1, store 1.0.1).
- **age's scrypt is very slow in debug builds** (about 20 s for a handful of operations at the default work factor), so the secrets tests lower it with `set_work_factor(10)` under `cfg(test)`. Release builds keep age's default.
- **Failpoints are global to the process,** so a test that turns one on can break unrelated tests running in parallel. The backup crash test does what the safe-write one does: it reruns itself as a child process and aborts there.
- **`std::fs::File::try_lock` is `flock` on Linux** (stable since Rust 1.89), so the backup locks need no extra crate.
- **SQLite's `VACUUM INTO` works from a connection that only reads,** and it's safe while the app writes, so the index snapshot never copies the live file.
- **Phase 3 decisions where the spec left room:**
  - Before the first write to a document with no history, the file as it is on disk is kept as a snapshot, so an imported or outside-edited original isn't lost.
  - History retention buckets hours in UTC (DST never merges or splits them) and days in local time. GFS rotation does the same for hours, and uses local days, ISO weeks and months.
  - Both retention rules keep anything dated after "now", so a clock that jumps back never deletes recent snapshots. Rotation also always keeps the newest valid snapshot.
  - "+120 / −35" in the history list counts words as bags (a word moved isn't counted), from each snapshot's Markdown body.
  - After a first successful backup, a missing `wop-backup-<id>` folder at the location counts as "drive not there" rather than a fresh start. This keeps backups out of an empty mount point when the drive is unplugged.
  - The weekly test restore compares the restored index with the document count recorded when the index was copied (`index_documents` in the manifest). A headless run's index may lag behind the files, so comparing it with the files' count would raise false alarms.
  - Failed (`_FAILED`) snapshots are deleted after 30 days.
  - "Back up now" makes an hourly (incremental) snapshot.
  - Whole-library restore leaves hidden top-level entries other than `.wop` alone (a `.git` folder, a sync tool's marker). If the backup location is unavailable, the pre-restore copy goes to the local fallback folder; if that fails too, nothing is restored.
  - Folders restore like documents: as a copy they keep their name and ids unless the folder is still in the library (then "Name (restored …)", new ids), and go back in their original parent, else their project, else become a project. Replacing one trashes the current folder and puts the restored one in its place.
  - Backup folder messages ("Choose a folder outside the library." and the rest) open in their own small dialog; in the panel's text they were easy to miss. The FAT/exFAT note just says every backup is a full copy, without explaining hard links (asked for in the hands-on test; spec §3.2 asks the screen to say why disk use is higher, which this still does).
  - Ctrl+Q closes the window through the normal close request, so the editor saves first; Ctrl+Shift+Q stays Quote.
  - The first-run "Restore from a backup…" only restores into a folder with nothing in it but a leftover `.wop`, so it can't overwrite anyone's files.
  - Replacing a project gives the copy moved to Trash new ids, so the restored items keep theirs (otherwise the rescan's duplicate-id rule would favour the trashed copy).
  - The scheduler is a plain thread at nice 10, not a Tokio task: it only sleeps and runs blocking file work.

## Blockers & Open Questions

<!-- Document unresolved technical challenges and questions. -->

None of these block Phase 0. Each one needs checking against current documentation or real testing before the phase that depends on it.

**Phase 0**
- Whether Fedora's `WebKitWebDriver` (shipped only in `webkitgtk6.0`) can drive a Tauri app built on webkit2gtk-4.1. Researched November 2026: nobody has reported trying it. WebdriverIO only checked which package ships the binary. Both packages come from the same source at the same version, so it will probably work. Test it as described in [Phase 0 §8](docs/specs/phase-0-foundations.md).
- Whether the window theme follows the KDE and X11 dark-mode settings. Upstream only tested GNOME with Wayland. Covered by step 4 of the Phase 0 §9 manual test, which was carried over to Phase 2's run because Phase 0 was only tested on GNOME. GNOME 50 has no X11 session, so on Ubuntu 26.04 only KDE can answer the X11 half.

**Phase 1**
- The weekly jobs first ran on 2026-12-14; the fuzz job found the U+FEFF bug. A run by hand on 2026-12-15 found the NUL bug (fuzz) and the footnote case below (properties). `cargo fuzz` isn't installed locally, so crashes are reproduced with tests instead.
- Still unstable, found 2026-12-15 and not fixed: more inputs with U+000B: with it in the property tests' alphabet, `"a\u{b}\\\n\u{b}"` still serializes two ways, so it was left out of the alphabet. Rust's `trim()` and `is_whitespace()` still decide in other places. The fuzzer can still find these.

**Phase 2**
- The manual checklist (`docs/qa/phase-2.md`) passes except its X11 steps, which need a VM and are deferred to the end of the project.
- A rename box in the tree resets to the old name if a refresh shifts the rows while it's open, because rows are drawn by position. Worth fixing if it shows up in real use (for example while a sync tool is writing to the library).
- The e2e tests check behaviour in the DOM; hover tooltips, the bubble menu's position and focus-mode dimming are only checked by hand.
- The editor e2e spec failed once in about a dozen release-build runs (December 2026): Ctrl+] didn't size "big", so the saved Markdown lacked `{.size-lg}`. Two reruns passed. Probably a keystroke landing before the editor's handler is ready; worth a wait in the spec if it recurs in CI.

**Phase 3**
- The manual checklist (`docs/qa/phase-3.md`) passes on Ubuntu 26.04 GNOME (Wayland), with the key deleted from the keyring instead of a clean account. KDE Plasma (Wayland and X11) and Fedora haven't been run.
- The keyring, FAT hard-link and `systemd-analyze` tests only run fully in CI (the keyring one is `#[ignore]` locally, so it never touches a real keyring). The new CI step that runs them hasn't run yet.

**Phase 4**
- The manual checklist (`docs/qa/phase-4.md`) passed on Ubuntu 26.04 GNOME Wayland on 2026-12-14, all 15 steps. KDE and Fedora haven't been tried.
- Whether clicking the reminder notification focuses the app (§6) on KDE. It does on GNOME Wayland (QA, 2026-12-14). `tauri-plugin-notification` has no click callback on Linux; GNOME and KDE may raise the app from the notification's desktop entry, which depends on the Phase 7 desktop file name. Check on both desktops.
- `tauri-plugin-single-instance` (§7) isn't added yet. The library lock already refuses a second copy; the plugin would focus the running window instead. It talks over the session bus, so a development or e2e launch could be handed to a copy of the app the developer has open. Worth adding with the Phase 7 packaging work.
- From the pre-PR review, not fixed yet: if opening a second library fails in `Library::open`, `start_library` has already released the first library's lock and stopped its goals, so the first stays on screen without either. Open the new library before swapping the lock and goals.
- From the pre-PR review, for v2 sync: a library synced between two devices would count each word twice, once from the other device's log and once as an outside edit when the synced file arrives. Skipping files whose `last_device` is another device would avoid it.
- Flaky e2e tests, also on the Phase 4 commits before the QA changes: `editor.e2e.ts` sometimes doesn't apply Ctrl+] (text size) to a selection made with `setTextSelection`, which also fails its relaunch test; the restore-then-undo step in `backups.e2e.ts` and the keystroke latency budget in `performance.e2e.ts` each failed once in five runs. All three passed on other runs. The cause isn't known yet.

**Phase 5**
- The value Ghost's Admin API expects in the `Accept-Version` header.
- Whether common Micropub servers accept `post-status: draft`.

**Phase 6**
- Substack's new-post web address, and which formatting survives pasting into its editor: links, nested lists, numbered-list start numbers and endnotes.
- Whether `tauri-plugin-clipboard-manager` can write HTML to the clipboard on Wayland and X11, under both GNOME and KDE.
- Whether Instagram's newer Instagram Login route supports publishing without a linked Facebook Page.
- Whether a Meta app in development mode can publish to its owner's account without app review. If it can't, the Instagram plan needs rethinking.
- Instagram's token refresh endpoint and its current limit on posts per 24 hours.

**Phase 7**
- Whether mammoth keeps the start numbers of numbered lists when importing `.docx` files.
