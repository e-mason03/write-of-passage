# Phase 2 — Editor and Projects panel

**Goal:** the user can write, format and organize a real project from start to finish. This means the full formatting set from plan §3.1, header presets, autosave, and a Projects tree with drag-and-drop, trash and search.

**Depends on:** Phase 1 (AST, load/save commands, index, watcher).
**Rough size:** about 4 weeks for one developer (estimate).
**Plan references:** §3.1, §3.2, §3.5, §5.2 (autosave).

---

## 1. Scope

**In scope**

- The TipTap editor and its schema, toolbar and shortcuts.
- Document settings (font and base size).
- Header presets.
- Smart quotes, footnotes, inline sizes, links, lists, raw blocks and the status bar.
- Autosave and the disk-conflict prompt.
- Focus mode.
- The Projects tree: CRUD, drag-and-drop, sorting, duplicate, reveal in file manager, filter, Recent and Trash.
- The full-text search UI.

**Out of scope:** version history (Phase 3), goals (Phase 4), export (Phase 5), and tabs or several documents open at once (one document at a time in v1).

## 2. Editor

### 2.1 TipTap schema

Only these extensions are registered. Anything not registered can't be pasted or typed in.

| Kind | Name | Source | Maps to AST |
|---|---|---|---|
| node | `doc`, `paragraph`, `text`, `hardBreak` | TipTap core | Paragraph / Text / HardBreak |
| node | `heading` (levels 1–3) | `@tiptap/extension-heading` | Heading |
| node | `blockquote` (content: `paragraph+ attribution?`) | Custom: extended Blockquote | BlockQuote |
| node | `attribution` | Custom | `BlockQuote.attribution` |
| node | `footnoteRef` (inline, atom, attr `fid`) | Custom | FootnoteRef |
| node | `footnotes` / `footnote` (at the end of the doc, not draggable) | Custom | `Document.footnotes` |
| node | `rawBlock` (atom, attr `text`) | Custom | Raw |
| node | `bulletList`, `orderedList` (attr `start`) | `@tiptap/extension-bullet-list`, `-ordered-list` | List |
| node | `listItem` (content: `paragraph (bulletList \| orderedList)?`) | `@tiptap/extension-list-item`, with its content rule narrowed | ListItem |
| mark | `link` (attr `href`) | `@tiptap/extension-link`, configured as in §2.4 | `Marks.link` |
| mark | `bold`, `italic` | TipTap | `Marks.bold` / `italic` |
| mark | `size` (attr `sm` \| `lg` \| `xl`) | Custom | `Marks.size` |
| ext | `history`, `placeholder`, `dropcursor`, `gapcursor` | TipTap | — |
| ext | `smartQuotes` | Custom input rules (not TipTap Typography, which also turns `->` into arrows and so on) | Stored as Unicode “ ” ‘ ’ |

- **AST mapping:** `src/storage/prosemirror.ts` (written in Phase 1) converts between the AST and this schema's JSON, and fixes the attribute names: `heading.level`, `orderedList.start`, `rawBlock.text`, `footnoteRef.fid`, `footnote.id`, `link.href`, and `size.size` (`sm`, `lg` or `xl`). A `footnote` holds inline content directly, and the `footnotes` node is left out when there are none. If the schema needs different names, change the mapping and its tests with it.
- **Footnotes:** first evaluate the community package `tiptap-footnotes`. If its model doesn't fit the AST (a single trailing list with stable ids), write a custom one of about 300 lines.
- **Paste handling:**
  - HTML from other apps is passed through the schema, so unsupported formatting is dropped and the text kept.
  - Pasted links are kept if their `href` passes the Phase 1 §4.4 check. Others become plain text.
  - Pasted lists are kept. Levels deeper than 4 are moved up to level 4, and items with several paragraphs are joined into one, with hard breaks between them.
  - Pasting a bare URL over selected text turns the selection into a link.
  - `Shift+Ctrl+V` pastes plain text.
  - Pasting from the app's own copy keeps all formatting.

### 2.2 Formatting UI

- **Selection bubble menu:** Bold, Italic, Size (S / N / L / XL), Link, Footnote.
- **Block style dropdown** in a slim top bar: Paragraph, Heading 1, Heading 2, Heading 3, Quote, Bulleted list, Numbered list.
- **Document settings popover** (gear icon in the top bar): font (four choices, previewed in their own typeface) and base size (14 / 16 / 18 / 20 / 24). The values are written to front matter.
- **Shortcuts (Linux):**

| Action | Keys |
|---|---|
| Bold / Italic | Ctrl+B / Ctrl+I |
| Paragraph / H1 / H2 / H3 | Ctrl+Alt+0 / 1 / 2 / 3 |
| Quote | Ctrl+Shift+Q (inside a quote, Enter on an empty line leaves it; Ctrl+Shift+A adds an attribution) |
| Size smaller / larger | Ctrl+[ / Ctrl+] (steps through S, N, L, XL; with nothing selected, sets the size of what's typed next) |
| Add or edit link | Ctrl+K |
| Open link under cursor | Ctrl+Enter, or Ctrl+click |
| Bulleted / numbered list | Ctrl+Shift+8 / Ctrl+Shift+7 (also typing `- ` or `1. ` at the start of a paragraph) |
| Indent / outdent list item | Tab / Shift+Tab (inside a list only; elsewhere Tab moves focus, for accessibility) |
| Insert footnote | Ctrl+Alt+F |
| Plain-text paste | Ctrl+Shift+V |
| Focus mode | Ctrl+Shift+Enter (Esc leaves it) |
| New document | Ctrl+N (in the folder currently selected in the tree) |
| Search library | Ctrl+Shift+F |
| Quick open by title | Ctrl+P |
| Zoom in / out / reset | Ctrl+= / Ctrl+- / Ctrl+0 |

### 2.3 Rendering

- **Base styles:** document text uses `font-family: var(--doc-font)` and `font-size: var(--doc-size)`, with a line height of 1.6 and a measure of about 68 characters. The column is centred.
- **Inline sizes** are relative: S is 0.85em, L is 1.25em and XL is 1.6em, so changing the base size rescales them.
- **Headings** use the preset variables `--h{n}-font`, `--h{n}-size`, `--h{n}-weight` and so on (§3).
- **Footnotes:**
  - A reference shows as a superscript number in `--wop-link`.
  - Hovering or focusing it shows a tooltip with the footnote text.
  - Clicking it scrolls to the footnote. The footnote has a ↩ back-link.
  - Numbering is computed live from reference order and matches what the serializer writes.
  - Deleting the last reference to a footnote deletes the footnote, after a confirmation if it isn't empty. Deleting one of several references to the same footnote leaves the footnote alone.
- **Raw blocks:**
  - Shown in monospace on a `--wop-surface` background, labelled "Unsupported formatting, kept as is".
  - Double-click edits them as plain text in place.
  - A menu offers "Convert to paragraph", which strips the formatting.
- **Links** are shown in `--wop-link`, underlined. Hovering a link shows its URL after 500 ms.
- **Lists** use the document font, with hanging indents of 1.5em per level. Bullets change shape by level (•, ◦, ▪, ▫). Numbered lists show `start` and count up.
- **Zoom** scales the editor view only. It's not saved to the document.

### 2.4 Links and lists

**Links:**

- **Link popover:** Ctrl+K or the bubble-menu button opens a small popover by the selection. It has a URL field, plus **Open**, **Copy** and **Remove link** buttons when the cursor is in an existing link. With no selection, the popover also asks for link text.
- **Validation:** the URL is checked with the same rule as Phase 1 §4.4, ported to TypeScript, with the shared fixtures in `tests/fixtures/urls.json` checked by both Rust and Vitest.
  - `example.com` with no scheme gets `https://` added, and the change is shown before applying.
  - An address with an `@` and no scheme gets `mailto:` added.
  - Anything still invalid shows an inline error, for example "Only web (https://) and email links are supported", and the link isn't applied.
- **Automatic links:** a URL typed in plain text becomes a link when followed by a space or punctuation (`autolink: true`, limited to `http`, `https` and `mailto` with `protocols` and `isAllowedUri`). Ctrl+Z straight afterwards undoes only the linking. This can be turned off with `editor.autolink`, on by default.
  - A URL typed with its scheme is saved in the `<…>` form (Phase 1 §4.4).
  - One typed without a scheme, such as `www.example.com`, gets `https://` added (`defaultProtocol: 'https'`). Its text and `href` then differ, so it's saved as `[www.example.com](https://www.example.com)`.
- **Opening links:**
  - A plain click places the cursor (`openOnClick: false`), so writing is never interrupted.
  - Ctrl+click, Ctrl+Enter or **Open** passes the URL to the system browser or mail client with `tauri-plugin-opener`, after checking the scheme again.
  - The webview never navigates away from the app. A navigation guard in the Tauri window blocks every top-level navigation and logs it.

**Lists:**

- **Changing levels:**
  - Tab indents an item under the one above it, up to 4 levels. At level 4, Tab does nothing and the status bar shows "Lists can be nested 4 levels deep".
  - Shift+Tab outdents. Outdenting a top-level item turns it into a paragraph.
- **Leaving a list:** Enter on an empty item outdents it, or ends the list at the top level. Backspace at the start of an item joins it to the previous item, or turns it into a paragraph if it's the first.
- **Numbering:** right-clicking a numbered list offers "Start at…" to set `start`. There's no "restart numbering" in the middle of a list, because Markdown can only store two numbered lists in a row if something separates them. To restart, the user ends the list, writes a paragraph, and starts a new list, setting its start number if needed.
- **Merging:** a ProseMirror plugin merges two lists of the same kind that end up next to each other (for example after deleting the paragraph between them). This matches what Phase 1 does on save, so what's on screen is always what's stored.
- **Converting:** choosing Bulleted or Numbered list with several paragraphs selected makes one item per paragraph. Choosing Paragraph on list items turns them back into paragraphs, flattening any nesting. Headings and quotes can't go inside list items, so the dropdown disables those options inside a list.

### 2.5 Status bar

The status bar shows: words · characters · pages · save state.

- **A selected project or folder:** while a project or folder has focus in the tree, the status bar shows its words and pages instead, until the editor is used again. `view.folder_count` decides what counts: the sum of its documents (the default), its largest or smallest document, or a document chosen for it (stored as `count_doc` in its `.folder.json` or `.project.json`; the sum when none is chosen).
- **Shortcuts:** a Shortcuts button in the status bar, and Ctrl+/, list every keyboard shortcut.

- **Pages** = words ÷ `words_per_page`. A new setting, `editor.words_per_page`, defaults to 250 and is shown to one decimal place. Page goals (Phase 4) use the same setting.
- **Words** are counted live with the shared rule from Phase 1 §8, recomputed 300 ms after typing stops. When a selection exists, the bar shows "123 of 4,560 words".
- **Save state** is one of: "Saved", "Saving…", "Unsaved changes" or "Couldn't save — retrying". Clicking the last one shows the error.

### 2.6 Autosave and conflicts

- **When it saves:** 2 seconds after the last change, and at most every 10 seconds while typing continues without a pause. Also when the window loses focus, when switching documents, and on quit. In every case it saves only if the document is dirty (Phase 1 §5.3). Quitting waits for the save, up to 5 seconds, then shows a dialog.
- **How it saves:** the editor sends the AST, the `base_hash` from the last load or save, and the dirty flag to `doc_save` (Phase 1 §9).
- **Failed saves:** retried with backoff at 2, 4, 8 and then every 30 seconds. The editor content is also mirrored to `$XDG_STATE_HOME/write-of-passage/unsaved/<id>.json` after each failure, so a crash during an outage loses nothing. On launch, any mirror files are offered for recovery.
- **Change on disk (`doc://changed-on-disk`):**
  - With no unsaved edits, the app reloads silently and keeps the cursor as close as possible (same block index and offset).
  - With unsaved edits, a banner reads: "This document changed on disk." The options are **Reload** (discard my changes), **Keep mine** (overwrite the disk version) and **Compare**.
  - **Compare** opens a side-by-side diff of the two canonical Markdown texts (using the `diff` package), read-only, with the same two buttons.
  - Phase 3 adds an automatic history snapshot of the losing version before either choice is applied.
- **Removed on disk (`doc://removed`):** a banner offers "Save as new file" or "Close".

### 2.7 Focus mode

- Hides both panels, the top bar and the status bar.
- The current paragraph stays at full contrast and the others drop to `--wop-text-muted`. This dimming can be turned off.
- Typewriter scrolling (the current line stays centred vertically) is optional.

### 2.8 Performance budgets

- Keystroke to paint takes under 16 ms in a 50,000-word document on WebKitGTK.
- Opening a 100,000-word document takes under 1 second.
- If the budgets are missed, profile first. Known fixes: debounce the live word count, use a virtualized `footnotes` view, and avoid re-rendering whole decorations on each keystroke.

## 3. Header presets

- **Model:** a preset is `{ font: FontId | "inherit", size_em: number, weight: 400|600|700, italic: bool, case: "normal"|"uppercase"|"small-caps", space_before_em, space_after_em, numbered: bool }`, with one each for H1, H2 and H3.
- **Defaults:**
  - H1: inherit font, 2.0em, weight 700.
  - H2: 1.5em, weight 600.
  - H3: 1.2em, weight 600, italic.
  - None are numbered.
- **Where they're stored:**
  - App-wide presets are in `settings.json` under `editor.header_presets`.
  - A project override is in `.project.json` under `header_presets` (`null` means use the app-wide ones).
  - An override replaces all three levels at once, which keeps the UI simple.
- **Numbering:** when on, numbers are shown with CSS counters (1., 1.1, 1.1.1). Presentation only; nothing is written to the file.
- **Settings → Headings:** an editor for the three levels with a live sample, and "Use for this project only" when opened from a project's context menu.

## 4. Projects panel

### 4.1 Tree component

- **Component:** `react-arborist`, which has virtualization, keyboard navigation, drag-and-drop and inline rename.
- **Node rows:** an icon (project, folder or document), the name, and an optional word-count badge (toggled under View → Show word counts). A folder or project badge shows the sum of its subtree, from the index.
- **Selection:** a single click opens the document. Expanded and collapsed state is saved per library, in the settings under `tree_state`.
- **Sort:** View → Sort by offers **Manual** (the default, using `order`), **Name** and **Date modified**. Name and Date modified change only the view and leave `order` alone, so drag-and-drop reordering is turned off until Manual is chosen again (moving into another folder still works). The choice is saved per library in `tree_state`.
- **Unsorted** (Phase 1 §7.1) appears below the projects when the library root has documents.

### 4.2 Operations

Each operation is a backend command that updates the files first, then the index, then emits `library://changed`.

| Operation | Command | Behaviour |
|---|---|---|
| New project / folder / document | `node_create(parent_id, kind, name)` | Placed last in the parent's `order` |
| Rename | `node_rename(id, name)` | Phase 1 §7.2 rules; the document `title` is updated |
| Move / reorder (drag-and-drop) | `node_move(id, new_parent_id, index)` | Rename on disk plus updates to the old and new `order`. A project dropped into a folder becomes a folder (its heading styles go, since only projects have them), and a folder moved to the top level (`new_parent_id` empty) becomes a project. Ids stay the same either way. Nothing can be dropped into its own subtree, and only documents go in Unsorted. |
| Duplicate | `node_duplicate(id)` | Deep copy with **new ids** throughout, named "Name (copy)". Doesn't count as written words (Phase 4). |
| Delete | `node_trash(id)` | Moves to Trash (§4.3) |
| Reveal in file manager | `node_reveal(id)` | `tauri-plugin-opener`'s reveal-in-dir; falls back to `xdg-open` on the parent folder |

- **Undo:** the last tree operation can be undone with Ctrl+Z while the tree has focus. The undo stack keeps up to 20 operations for the session.
- **Context menu:** New document, New folder, Rename, Duplicate, Move to…, Count this for “Folder” (documents, §2.5), Reveal in file manager, Heading styles… (projects) and Delete. "Move to…" lists the folders a node can go to, plus the top level for folders, so moving works without a mouse.
- **Restoring by drag:** a Trash entry dragged into the tree is restored where it's dropped. Ctrl+Z puts it back in Trash.
- **New documents without the panel:** with the Projects panel hidden (or in focus mode), Ctrl+N makes "Untitled" in the selected or open document's folder and opens it.
- **Keyboard:** Enter opens a document and moves into the editor (a click opens it and keeps the focus in the tree), F2 renames, Delete moves to Trash, Ctrl+D duplicates, Alt+Up and Alt+Down reorder (Manual sort only), and Shift+F10 or the Menu key opens the context menu.
- **Other commands added in this phase:** `trash_list`, `trash_restore`, `trash_delete`, `trash_empty`, `project_presets_get` and `project_presets_set`, `link_open` (checks the scheme again, then uses the opener), `doc_markdown` (canonical Markdown for the Compare view), `raw_to_paragraphs` ("Convert to paragraph"), and `unsaved_write`, `unsaved_list` and `unsaved_discard` (the mirror in §2.6).

### 4.3 Trash

- **Deleting a node** moves it to `.wop/trash/<ISO-timestamp>__<id>/`, with a `trash.json` holding `{ id, kind, original_rel_path, original_parent_id, original_index, trashed_at }`.
- **The Trash pseudo-folder** sits at the bottom of the tree. It offers Restore (back to the original parent, or to the project root if that parent is gone), Delete permanently (with a confirmation), and Empty trash.
- **Auto-purge:** on startup and every 24 hours, entries older than 30 days are permanently deleted.
- **Trashed documents** are left out of the index tree and search, but kept in the index with `trashed_at` set. Phase 4 stats stay valid.

### 4.4 Recent

- **Recent** is a pseudo-folder at the top of the tree with the last 10 opened documents, from `recent_documents` in the settings.
- Entries whose documents were deleted are hidden.

### 4.5 Filter and search

- **Filter box** above the tree: as the user types, the tree narrows to nodes whose names match (case- and accent-insensitive), plus their ancestors.
- **Library search** (Ctrl+Shift+F): a results panel that replaces the tree view until it's closed. It uses the Phase 1 `search` command and shows the title, the project, and a snippet with matches highlighted. Enter opens the document and highlights the first match in it.
- **Quick open** (Ctrl+P): a fuzzy title match over the index, in a command-palette style overlay.

## 5. Edge cases

- **Two documents in one folder with the same title:** allowed. File names get ` (2)`.
- **Renaming to an empty name, or to only dots or slashes:** rejected inline with a message.
- **A very deep tree:** supported, but the UI warns at depth 10 because file paths grow long.
- **A drop onto a collapsed folder:** after hovering 600 ms, the folder expands.
- **An operation fails halfway,** for example a rename succeeds but the `order` write fails: the backend re-scans the affected folders, so the index matches the disk, and shows an error. The index never claims a state the disk doesn't have.
- **A link typed with a scheme the app doesn't allow** (for example `ftp://…`): stays plain text; automatic linking ignores it.
- **A file opened from disk contains a link the app doesn't support** (for example a relative link): the paragraph is a `Raw` block (Phase 1 §4.4), and "Convert to paragraph" keeps the link text but drops the link.
- **Deleting everything between two lists of the same kind:** the lists merge on screen straight away (§2.4), matching what's saved.
- **External changes during a drag:** the tree refreshes from `library://changed` after the drop. If the dragged node vanished, the drop is cancelled with a notice.

## 6. Testing

- **Unit (Vitest):**
  - Every schema node and mark ⇄ AST mapping, including unknown content dropped on paste.
  - Smart-quote input rules (opening and closing, apostrophes in contractions, quotes after an em dash).
  - Footnote numbering and delete behaviour, including a footnote with several references.
  - Autosave timing: the 2-second pause, the 10-second maximum during continuous typing, and no save when the document isn't dirty.
  - Link validation against the shared `urls.json` fixtures, the `https://` and `mailto:` completion, automatic linking (and its undo), and pasting a URL over a selection.
  - List keyboard behaviour: Tab and Shift+Tab, the 4-level limit, Enter on an empty item, Backspace at the start of an item, and merging adjacent same-kind lists.
  - Paste of nested lists deeper than 4 levels and of multi-paragraph items.
  - Header preset → CSS variable generation.
- **Backend (`cargo test`):** each tree command against a temporary library (files, `order` and index are checked after each), sorting by name and date without changing `order`, trash restore to a missing parent, the 30-day purge, and duplicate assigning fresh ids throughout.
- **End-to-end (WebdriverIO):**
  - Create a project with folders and documents, type text using every format, quit and relaunch: everything is restored.
  - Edit a file externally while it's open, with and without unsaved changes: the conflict prompt appears.
  - Drag and drop across folders.
  - Trash and restore.
  - Search finds a word typed 3 seconds earlier.
  - Ctrl+click on a link calls the opener with the right URL (mocked), and a plain click doesn't. A `javascript:` link pasted from HTML arrives as plain text.
  - The webview can't be navigated away from the app (the navigation guard is tested by injecting a `location.href` change).
- **Performance:** a scripted test typing into a 50,000-word fixture records keystroke latency on the Ubuntu CI runner. It fails if the 95th percentile exceeds 25 ms (CI headroom above the 16 ms budget).
- **Manual:** the GNOME/KDE checklist from Phase 0 §9, including the KDE and Fedora runs carried over from Phase 0 and step 6 for all four fonts, plus input-method checks (IBus on GNOME, Fcitx5 on KDE) for typing accents and CJK in the editor.

## 7. Acceptance criteria

- [ ] Every element in plan §3.1 can be created from both the keyboard and the mouse, and survives a save and reload unchanged.
- [ ] Pasting from a web page or LibreOffice keeps only supported formatting, including allowed links and lists up to 4 levels.
- [ ] Links open only in the system browser or mail client, never inside the app.
- [ ] Autosave never loses more than the last 10 seconds of typing, even if the app is killed during continuous typing (checked with `kill -9` in e2e).
- [ ] Changes made outside the app are always noticed, and the conflict prompt covers both choices.
- [ ] All tree operations work by drag-and-drop, the context menu and the keyboard, and the file system always matches the tree.
- [ ] Trash restore works, and purge happens after 30 days (tested with an injected clock).
- [ ] The performance budgets in §2.8 are met.
- [ ] "Write and organize a real project end to end" (plan §6): one tester writes a 10,000-word, 3-folder project using only the app. Issues found are fixed or logged.

## 8. Tasks

1. TipTap schema and AST mapping integration.
2. Custom nodes: attribution, `rawBlock`, footnotes (evaluate `tiptap-footnotes` first).
3. Size mark, smart quotes and paste sanitizing.
4. Link mark: popover, validation (shared fixtures), automatic linking, opening through the opener plugin, and the navigation guard.
5. Lists: schema, keyboard behaviour, depth limit, merge plugin and conversions.
6. Bubble menu, block dropdown, document settings popover and shortcuts.
7. Status bar and live word count.
8. Autosave, retry and the unsaved-mirror recovery.
9. Conflict banner and the diff view.
10. Focus mode.
11. Header presets: model, CSS variables and the settings UI.
12. Tree component, its commands, sorting and drag-and-drop.
13. Trash and purge.
14. Recent, filter, search panel and quick open.
15. Performance profiling on WebKitGTK.
