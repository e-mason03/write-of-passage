# Phase 1 — Storage

**Goal:** documents are stored as Markdown files that round-trip without loss. Saves are crash-safe, edits made outside the app are noticed, and a SQLite index can always be rebuilt from the files.

**Depends on:** Phase 0.
**Rough size:** about 3 weeks for one developer (estimate). This is the riskiest phase.
**Plan references:** §3.1 (formatting), §4 (storage), §5.1 (safe writes).

---

## 1. Scope

**In scope**

- The document model (AST) shared by the backend and the editor.
- A Markdown parser and a canonical serializer for that model, written in Rust.
- Front matter handling.
- Safe writes.
- The library scanner, the SQLite index (tree, counts, full-text search) and the file watcher.
- Document load and save commands, with conflict detection.
- Word counting.

**Out of scope:** the editor UI (Phase 2), tree operations in the UI (Phase 2), version history and backups (Phase 3), and stats events (Phase 4). Phase 1 only provides the hook those need.

## 2. Key decision: one owner of the format

**The Rust backend owns Markdown.** It parses files into the AST and serializes the AST back to canonical Markdown. The frontend never parses or writes Markdown. It only converts between the AST and the editor's ProseMirror document, which is a near 1:1 mapping.

This means:

- There is one parser and one serializer, so they can't disagree.
- Word counts, search text, export and backups all work from the same AST.
- The editor mapping is small and easy to test.

## 3. Document model (AST)

The model is defined in Rust (`src-tauri/src/storage/ast.rs`) and mirrored in TypeScript (`src/storage/ast.ts`). The TypeScript types are generated with `ts-rs` so the two can't drift apart.

```text
Document   { meta: Meta, blocks: Vec<Block>, footnotes: Vec<Footnote> }
DocBody    { blocks: Vec<Block>, footnotes: Vec<Footnote> }   // a Document without its front matter

Block      = Paragraph   { inlines }
           | Heading     { level: 1..=3, inlines }
           | BlockQuote  { blocks: Vec<Paragraph>, attribution: Option<inlines> }
           | List        (List)
           | Raw         { text: String }          // anything unsupported, kept as is

List       { ordered: bool, start: u32, items: Vec<ListItem> }   // start is 1 for bulleted lists
ListItem   { inlines, sublist: Option<List> }                    // nesting depth ≤ 4 (§4.5)

Inline     = Text        { text, marks: Marks }
           | HardBreak
           | FootnoteRef { id: FootnoteId }

Marks      { bold: bool, italic: bool, size: Normal | Small | Large | XLarge,
             link: Option<Link> }

Link       { href: String }                        // absolute http, https or mailto URL (§4.4)

Footnote   { id: FootnoteId, inlines }             // one paragraph per footnote
```

- Inline formatting is stored as **flat text runs carrying marks**, the way ProseMirror stores it, not as a nested tree. This keeps the editor mapping trivial and makes the canonical form unambiguous.
- **A link is a mark,** like bold, so it maps directly onto ProseMirror's link mark. One link is a sequence of adjacent runs with the same `href`. They may differ in bold, italic or size.
- `FootnoteId` is internal and stable while the document is open. File labels are renumbered to `1..n` when serialized (§5.3).
- Blockquotes contain only paragraphs, at least one, plus the optional attribution. A quote containing anything else, including a list, becomes `Raw`, and so does a quote that would be only an attribution (`> — Name` on its own), because the editor needs at least one paragraph.
- **List items** hold one line of inline content (all marks, links, footnote references and hard breaks allowed) plus at most one nested list. A nested list can be either kind, so a numbered list inside a bulleted one is allowed. An item needs some text, so an item holding only a nested list is `Raw` when read (§4.5).

## 4. File format

### 4.1 Encoding and layout

- UTF-8 without a byte-order mark, LF line endings, and exactly one trailing newline.
- Front matter first, then a blank line, then the body, with one blank line between blocks.
- No hard wrapping: each paragraph is one line, and hard breaks are written as `\` followed by a newline.

### 4.2 Front matter

```yaml
---
id: 7c1e9a52-…          # UUID v4, required (added if missing, see §7.3)
title: On Walking
font: literata          # literata | source-serif-4 | inter | jetbrains-mono
size: 18                # 14 | 16 | 18 | 20 | 24
created: 2026-11-27T16:40:00-06:00
last_device: 3f0b…      # device_id of the last writer (plan §4, v2 sync)
---
```

- **Known keys** are written in exactly the order above.
- **Unknown keys** (for example `tags:` added by another tool) are kept after the known ones, in their original order, using an order-preserving YAML map (`serde_yaml_ng` or `yaml-rust2`). Their formatting may be normalized the first time the app saves the file.
- **Invalid values** (`size: 17`, an unknown font) are kept as they are in the file. The editor falls back to the default and shows a small notice. A known key whose value has the wrong type (`size: big`, a list as `title`) is kept, as source text, with the unknown keys.
- **Front matter that isn't a valid YAML mapping** is treated as part of the body, so it ends up in `Raw` blocks. The scan then adds a new front matter block with an id above it (§7.3).
- **`title`** is the display name. When the app renames a document, it renames the file to match (§7.2). If `title` is missing, the file name without `.md` is used.

### 4.3 Body syntax (the closed set)

| Element | Canonical Markdown |
|---|---|
| Heading 1–3 | `# `, `## `, `### ` (ATX only) |
| Paragraph | A single line |
| Bold | `**text**` |
| Italic | `*text*` |
| Bold and italic | `***text***` |
| Inline size | `[text]{.size-sm}`, `[text]{.size-lg}`, `[text]{.size-xl}`; *normal* has no span |
| Hard break | `\` then a newline |
| Block quote | Each line prefixed `> `, paragraphs separated by `>` lines |
| Quote attribution | The quote's last line, `> — Name`: an em dash followed by a space |
| Footnote reference | `[^1]` |
| Footnote definition | `[^1]: text`, all at the end of the document, in order of first reference |
| Link | `[link text](https://example.com/page)` |
| Link whose text is the URL itself | `<https://example.com/page>`; for email, `<me@example.com>` |
| Bulleted list | `- item`, one item per line |
| Numbered list | `1. item`, `2. item`, … counting up from the list's start number |
| Nested list | Indented to the parent item's text: 2 spaces under `- `, 3 under `1. `, 4 under `10. ` |

Anything outside this set becomes a `Raw` block holding the exact source text of that block. This includes:

- images, code, tables, HTML, setext headings, H4–H6, multi-paragraph footnotes, and spans with any other class;
- a paragraph, quote or list item that continues onto a second line without a hard break (a soft line break, as in hand-wrapped text), because each paragraph is one line;
- the link forms in §4.4 and the list forms in §4.5 that aren't supported.

Raw blocks are written back byte for byte.

### 4.4 Links

**Supported forms:**

- **Inline links:** `[text](destination)`.
- **Autolinks:** `<https://…>`, `<http://…>` and email autolinks such as `<me@example.com>`, which the parser stores as `href: "mailto:me@example.com"`.

**What counts as a valid URL.** Each `href` is checked with the `url` crate when it's parsed and again before it's written:

- It must be an **absolute** URL with the scheme `http`, `https` or `mailto`.
- An `http` or `https` URL must have a host. A `mailto` URL must have something after the colon.
- It must be at most 2,048 bytes long and contain no control characters.
- The `href` is stored **exactly as the parser decodes it** (CommonMark backslash escapes and entities resolved). It isn't normalized further: no lower-casing and no percent-encoding changes. So `parse(serialize(href))` always returns the same string.

**Forms that make the whole paragraph `Raw`:**

| Form | Example | Why it isn't supported |
|---|---|---|
| Relative or fragment link | `[see](../notes.md)`, `[top](#intro)` | No meaning outside the app, and doesn't export well |
| Any other scheme | `javascript:`, `file:`, `ftp:`, `data:` | Unsafe or useless in a published post |
| Link with a title | `[text](https://x.com "Title")` | No place for the title in the editor; dropping it would lose information |
| Reference-style link | `[text][ref]`, `[text][]`, `[text]` + `[ref]: https://…` | Depends on a definition elsewhere in the file |
| Empty link text | `[](https://x.com)` | Can't be shown or edited |
| Link nested in a link | — | Not valid CommonMark anyway |
| Image | `![alt](src)` | Images aren't in v1 |

A failed check doesn't block saving. The paragraph is simply kept as raw text, like any other unsupported formatting.

**Bare URLs:** a URL typed as plain text without `<…>` is ordinary text in the file. CommonMark doesn't link it, and this parser doesn't use the GFM autolink extension. If the editor turns a typed URL into a link (Phase 2 §2.4), it's saved in the `<…>` form when its text is the URL, and as an inline link otherwise.

### 4.5 Lists

**Supported:**

- Bulleted lists (`-`, `*` or `+` markers) and numbered lists (`1.` or `1)` markers), with any start number from 0 to 999,999,999.
- Up to **4 levels** of nesting.
- Items containing a single paragraph of inline content, optionally followed by one nested list.
- Both "tight" lists (no blank lines between items) and "loose" lists (blank lines between items) are read.

**What gets normalized on save** (only when the user has edited the document; the no-op save rule in §5.3 still applies):

| In the file | Written back as | Why |
|---|---|---|
| `*` or `+` bullets | `-` | One canonical bullet |
| `1)` numbering | `1.` | One canonical delimiter |
| Numbers out of sequence (`1. 1. 1.` or `1. 5. 2.`) | Counting up from the first number (`1. 2. 3.`) | Only the start number has meaning in CommonMark; the rest are cosmetic |
| A loose list | A tight list (except before a nested numbered list that doesn't start at 1, §5.2 rule 6) | The editor has no separate "loose" style; both look the same in the app |
| Two lists of the same kind next to each other | One list | Markdown can only keep them apart by changing the marker, which isn't canonical |

**Forms that make the whole top-level list `Raw`:**

| Form | Why it isn't supported |
|---|---|
| An item with more than one paragraph, or containing a heading, quote, code block or any other block | List items hold one line of content |
| An item with two or more nested lists, or a nested list followed by more text | Items hold one paragraph then one nested list |
| Nesting deeper than 4 levels | Kept readable, and matches what the editor allows |
| An item with no text, holding only a nested list | List items hold one line of content. If the editor produces one, its nested items move up a level on save |
| A task list item (`- [ ] item`, `- [x] item`) | No checkbox element in the editor. `ENABLE_TASKLISTS` is turned on only so these are recognised and kept as `Raw`, instead of having their brackets escaped. |
| An empty item | Can't be represented in the editor |

Lists inside quotes or footnotes make that quote or footnote `Raw` (§3).

## 5. Parser and serializer

### 5.1 Parser

The parser is built on `pulldown-cmark` with `ENABLE_FOOTNOTES` and `ENABLE_TASKLISTS` (the latter only to detect task items, §4.5):

1. Split off the front matter (`---` … `---` at the very start).
2. Run pulldown-cmark with offsets turned on. For each top-level block, either map it to an AST block or, if it contains any unsupported event, capture `source[range]` as `Raw`.
   - **Link events:** a `Link` event with link type `Inline`, `Autolink` or `Email`, an empty title, and an `href` that passes the §4.4 check becomes a link mark on every run inside it.
   - **Everything else makes the paragraph `Raw`:** `Reference`, `Collapsed` and `Shortcut` link types, any link with a title, an invalid `href`, an empty link, and any `Image` event.
   - **Gap check:** pulldown-cmark emits no event for link reference definitions (`[ref]: https://…`), so taking text only from block ranges would silently lose them. After mapping, every non-whitespace byte of the body must belong to some block's source range. Any byte that doesn't is kept, with the text around it, as a `Raw` block at its position (one block per run of non-blank lines). The same check also catches any other construct that produces no events.
   - **The gap check also runs inside each block,** because a definition inside a quote or list item produces no events either. Inside a block, every byte not covered by an inline event must be whitespace, a backslash (escapes) or one of the block's markers (`#`, `>`, or `-` `*` `+` `.` `)` and digits for lists). Anything else makes the block `Raw`.
3. **Size spans:** pulldown-cmark doesn't know the `[…]{.size-x}` syntax. Without a matching link definition it emits plain text. A post-pass over each block's inline events looks for a `[` text event, then any inline events, then a text event starting with `]{.size-sm}`, `]{.size-lg}` or `]{.size-xl}` at the same nesting depth. It applies the size mark to the runs in between. Spans can't be nested, and an unmatched or invalid span makes the paragraph `Raw`.
4. **Attribution:** in a quote, a last paragraph whose **source text** starts with `— ` (the U+2014 character itself, then a space) becomes `attribution`. The check is on the source, not the decoded text, so an escaped dash (§5.2 rule 3) stays an ordinary paragraph.
5. **Marks:** nested emphasis and links are flattened into runs with mark sets. Adjacent runs with identical marks are merged.
6. **Links that touch:** two links with the same `href` become one link when parsed if they're next to each other in the file (`[a](u)[b](u)`), or separated only by size-span markup (`[a](u)[[b](u)]{.size-lg}`). This is the only way two links can merge, and the canonical output never writes links next to each other with the same `href`, so P1 still holds.
7. **Lists:** `Start(List(first_number))` and `Start(Item)` events build `List` and `ListItem`, recording the nesting depth. pulldown-cmark wraps item content in `Paragraph` events only for loose lists, so the mapper accepts item content either with or without a single `Paragraph` wrapper. Any unsupported form in §4.5, or a `TaskListMarker` event, makes the whole top-level list `Raw`, captured from the outermost list's source range. Adjacent top-level lists of the same kind are then merged.
8. **Duplicate footnote definitions:** references go to the first definition, as in CommonMark. Later definitions with the same label become unreferenced footnotes, so their text is kept and the editor flags them.

**Fallback (decided):** the post-pass holds up, so there's no hand-written inline parser. pulldown-cmark emits each unescaped `[` and `]` as a text event of its own, and the text event of an escaped bracket starts after its backslash, so a real bracket is one whose source byte is `[` or `]` with an even number of backslashes before it.

### 5.2 Serializer rules (canonical output)

1. **Marks nest in a fixed order,** outermost first: size, then link, then bold, then italic. For example: `[[**word**](https://x.com)]{.size-lg}`.
   - If a link covers text with more than one size, it's written as one link per size segment, each inside its own size span. These are the only touching links with the same `href` the serializer ever writes, and step 6 of the parser merges them back into one link.
   - A footnote reference or hard break inside a link ends that link before it and starts a new one after it, with the same `href`. They aren't adjacent, so they stay separate, and the AST round-trips unchanged.
   - **A footnote reference can't be written straight before a link or size span:** `[^1][a](u)` and `[^1][a]{.size-lg}` read as a reference link, and the footnote is lost. So a reference right before a link or span moves to just after it. (This also applies to the split link above: `[a](u)[^1][b](u)` is written `[ab](u)[^1]`.)
   - **When CommonMark can't express bold or italic,** for example `**a.**b` (a closing `**` after punctuation and before a letter) or bold and italic that overlap inside a word, the serializer notices, because it parses each inline run it writes and compares the marks. It then simplifies them: first by moving punctuation at the inside edge of the mark outside it (`**a**.b`), then by dropping bold and italic from one segment at a time until the run reads back correctly. The words are always kept. Ordinary prose (`un**believ**able`, `**Hello.** Next`, `*“Quoted”*`) needs no simplifying.
2. **Whitespace at a mark boundary goes outside the mark.** For example, `**word **` is written as `**word** `. This avoids CommonMark flanking problems.
3. **Escaping in text:** `\`, `*`, `_`, `` ` ``, `[`, `]`, `<` and `&` are always escaped with a backslash, so text such as `&copy;` is never read back as an entity. These characters are escaped at the start of a line: `#`, `>`, `-`, `+`, `=`, `|`, `~`, and a digit run followed by `.` or `)`.
   - In a quote, a paragraph that isn't the attribution but starts with `— ` has its dash written as `&#x2014;`. A backslash can't escape it, because CommonMark escapes only ASCII punctuation.
   - Also escaped: `!` before a `[` that opens a link, span or footnote reference (it would start an image); `^` straight after an opening `[` (`[\^1]{.size-sm}` would otherwise be a footnote reference); `(` straight after a footnote reference (`[^1](x)` is a link); `:` after a footnote reference at the start of a line (`[^1]:` is a definition); and the trailing `#` run of a heading that would read as a closing sequence (`## Item \#`).
4. **Footnote numbering:** references are numbered `1..n` in order of first appearance. Definitions are written in the same order. Footnotes that are never referenced come after the referenced ones, in their existing order, and the editor flags them.
5. **Link syntax:**
   - **Autolink form** `<…>` is used when the link's text is exactly its `href` (or, for `mailto:`, exactly the address after `mailto:`), the text has no bold or italic, and the `href` contains no space, `<` or `>`. Otherwise the inline form `[text](destination)` is used.
   - **Autolink form** also requires the `href` to contain no `&` or `\`, because autolinks can't escape them.
   - **Destination:** written as it is when it has no spaces, no `<` or `>`, and balanced parentheses. Otherwise it's wrapped in angle brackets: `[text](<https://x.com/a b>)`. Any `\` or `&` in it is escaped with a backslash, and inside angle brackets `<` and `>` are escaped too.
   - **Link text** follows the normal escaping rules in rule 3.
6. **Lists:**
   - **Markers:** bullets use `- `. Numbered items use `N. `, counting up from `start`.
   - **No blank lines** between items (tight form). A blank line comes before and after the whole list, as with any block.
   - **Indentation:** nested lists, and the continuation line after a hard break, are indented to the parent item's text column, which depends on the width of its marker (`- ` is 2, `9. ` is 3, `10. ` is 4).
   - **Escaping:** the start of each item's text gets the same line-start escaping as rule 3. An item reading `- 2026. A year` therefore becomes `- 2026\. A year`.
   - **A list can't be written straight after another list of the same kind,** because they'd merge. The parser has already merged them (§5.1 step 7), and the editor merges them too (Phase 2).
   - **A nested numbered list that doesn't start at 1** is written after a blank line, because CommonMark only lets a list starting at 1 interrupt the item's text. That makes the list loose in the file, which reads back the same.
7. **Empty paragraphs** can't be represented in Markdown and are dropped. Runs of blank lines are reduced to one. **Leading and trailing whitespace** in a paragraph, heading, list item, footnote or attribution is trimmed, because CommonMark ignores it anyway, and so are spaces next to a hard break. Hard breaks in headings become spaces, and line breaks inside text become spaces. Together with the list normalizations in §4.5 and the simplifications in rules 1 and 8, these are the only intended normalizations, and they're documented in the user guide.
8. **Raw text that runs to the end of the document** (an unclosed code fence or HTML comment) would swallow whatever is written after it. An unclosed fence gets its closing fence when anything follows it, and footnote definitions are written before a last raw block that still runs to the end. Raw text next to another block that would be read back as part of it (indented text after a list, say, or a list after a raw list of the same kind) gets an empty `<!-- -->` comment between them. A body with no front matter that would itself read as front matter (`---` … `---` at the top) gets an empty front matter block. CRLF line endings and a byte-order mark are removed.

### 5.3 Round-trip guarantees (the tests enforce these)

| Property | Meaning |
|---|---|
| **P1 (stable)** | `serialize(parse(serialize(doc))) == serialize(doc)` for every AST `doc` |
| **P2 (faithful)** | `parse(serialize(doc)) ≅ doc`, where `≅` ignores the normalizations in §4.5 and §5.2: dropped empty paragraphs, trimmed whitespace, footnote renumbering, merged adjacent same-kind lists, and moved footnote references. Where emphasis had to be simplified (§5.2 rule 1), only the text is compared |
| **P3 (canonical files untouched)** | For a file `f` already in canonical form, `serialize(parse(f)) == f`, byte for byte |
| **P4 (raw preserved)** | The source text of every `Raw` block appears unchanged in the output |

The **no-op save rule** gives the plan's "byte-identical" guarantee even for non-canonical files written by other tools. If the user hasn't edited the document since it was loaded, the app doesn't write the file at all. The editor tracks this with a **dirty flag**: any transaction that changes the document sets it, and a successful save clears it. `doc_save` receives the flag (§9). Files are only rewritten into canonical form when the user actually edits them.

## 6. Safe writes

`storage::safe_write(path, bytes)` does the following:

1. Write to `<dir>/.<name>.wop-tmp-<random>` in the same directory, so the rename happens on the same file system.
2. Copy the original file's permissions if it exists, then `fsync` the file.
3. Call `rename` to replace the target. This is atomic on POSIX.
4. `fsync` the directory.

- On startup, leftover `.wop-tmp-*` files older than 1 minute are deleted.
- The scanner and watcher ignore temporary files.
- Every write to the library goes through this routine: documents, `.project.json` and `.folder.json`. Settings use it too. The append-only event logs (Phase 4 §2.3) are appended and `fsync`ed instead.

## 7. Library structure and index

### 7.1 Folders and ordering

- A **project** is a top-level folder containing `.project.json`:
  `{ "id", "name", "order": [child ids], "header_presets": null }`. Phase 2 fills in the presets.
- A **subfolder** contains `.folder.json`: `{ "id", "order": [child ids] }`.
- Children listed in `order` come first, in that order. Children not listed (for example created outside the app) follow alphabetically. Ids in `order` that no longer exist are dropped the next time the order is saved.
- A top-level folder without `.project.json` is treated as a project: the file is created on first scan, with the folder name as the project name.
- **Unsorted:** `.md` files directly in the library root belong to an *Unsorted* pseudo-project with the fixed id `00000000-0000-0000-0000-000000000000`. It has no folder and no `.project.json`, its documents are listed alphabetically, and it can't be renamed, moved or trashed. It's shown only when it has documents. Documents can be created in it, and moved into and out of it, like any other project. It counts as a project for goal scopes (Phase 4) and can be exported as a whole (Phase 5), compiled in alphabetical order.
- `.wop/` is reserved. Other dot-files and non-`.md` files are ignored and not shown in the tree.

### 7.2 Renames and moves

- Renaming a document writes the new `title` to the front matter, then renames the file to `sanitize(title).md`. Renaming a folder renames it to `sanitize(name)`. Renaming a project does the same and also updates `name` in `.project.json`. `sanitize` works like this:
  - A name made only of dots, slashes and spaces is rejected first.
  - `/` becomes `-` and control characters are removed.
  - Leading dots and spaces are removed, so a name can never become a hidden dot-file or clash with `.wop/`.
  - The name is cut to 200 bytes, on a UTF-8 character boundary.
  - A name that's empty after this (for example only control characters) is rejected.
  - If the name is taken, ` (2)`, ` (3)` and so on are appended.
- Moving a document or folder is a `rename(2)` within the library, plus an update to the `order` of the old and new parents.
- **Nothing in the app refers to a document by path.** Paths are looked up in the index by id.

### 7.3 Ids

- On scan, a `.md` file with no `id` is given one, written into its front matter with the safe-write routine. Only the `id:` line is inserted (creating the front matter if there is none). The body and the other keys are never rewritten.
- If two files have the same `id` (for example a copy made in the file manager), the one whose path matches the index keeps it. If neither does, the file with the older creation time keeps it (from `statx`, where the file system records it), and otherwise the one whose path sorts first. The other file gets a new id, and the event is logged.
- A file at an indexed path that has lost its id (for example, an outside editor dropped the front matter) gets that path's indexed id back, unless another file has it.
- The library folder belongs to the app, so adding ids is acceptable. The user guide says so.

### 7.4 SQLite index

The index lives at `.wop/index.sqlite`. It uses WAL mode, and its version is tracked with `PRAGMA user_version`. Migrations are in `src-tauri/migrations/`, run with `rusqlite_migration`. **It is a cache:** deleting it is always safe.

```sql
CREATE TABLE nodes (
  id          TEXT PRIMARY KEY,
  kind        TEXT NOT NULL CHECK (kind IN ('project','folder','document')),
  parent_id   TEXT REFERENCES nodes(id),
  project_id  TEXT NOT NULL,          -- self for projects
  name        TEXT NOT NULL,
  rel_path    TEXT NOT NULL UNIQUE,   -- relative to library root
  sort_index  INTEGER NOT NULL,
  word_count  INTEGER,                -- documents only
  char_count  INTEGER,
  created     TEXT,
  mtime_ns    INTEGER NOT NULL,
  size_bytes  INTEGER NOT NULL,
  content_hash TEXT,                  -- BLAKE3 of file bytes
  trashed_at  TEXT                    -- used from Phase 2
);
CREATE INDEX nodes_parent ON nodes(parent_id, sort_index);

CREATE VIRTUAL TABLE doc_text USING fts5(id UNINDEXED, title, body, tokenize = 'unicode61 remove_diacritics 2');

-- id is unindexed in doc_text, so rows are found through their rowid.
CREATE TABLE doc_rowid (id TEXT PRIMARY KEY, fts_rowid INTEGER NOT NULL);

CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT);
```

Without `doc_rowid`, replacing a document's text needs `DELETE FROM doc_text WHERE id = ?`, which scans every document's text, so a 2,000-document rebuild took 15 seconds instead of under 1.

### 7.5 Scanning

- **Fast scan, on startup:** walk the library. Files whose `(mtime_ns, size_bytes)` match the index are skipped. Changed files are re-hashed and, if the hash differs, re-parsed and re-indexed. The scan is incremental and runs in the background, so the window shows before it finishes.
- **Full rebuild:** delete and rebuild the whole index. It runs automatically if the index is missing, corrupt (`PRAGMA quick_check` fails) or from a newer schema version, and on demand from Settings → Library → "Rebuild index". A rebuild also restores trash state by reading every `.wop/trash/*/trash.json` (Phase 2 §4.3).
- **Budget:** a full rebuild of 2,000 documents (averaging 2,000 words) takes under 3 seconds on a mid-range laptop.

### 7.6 File watcher

- The watcher uses `notify` (inotify) on the whole library, recursively, with a 300 ms debounce. After the debounce it runs a fast scan (§7.5), which also finds what changed.
- **`.wop/` and temporary files are excluded by the watcher itself,** not just by the scanner, so writes to history, logs and the SQLite WAL produce no events. To do this, it watches the library root without recursion and each project folder recursively, adding a watch when a project folder is created. (v2 sync will watch `.wop/log/` separately.)
- **Own writes are ignored:** the backend remembers the hash of each file it writes. An event for a file whose current hash matches is ignored.
- **Other changes** update the index and emit the events below.
- **Large libraries:** inotify has a per-user watch limit (`fs.inotify.max_user_watches`). If the app hits it, it falls back to polling every 5 seconds and shows a notice explaining how to raise the limit (the `library://watch-polling` event, §9).

## 8. Word counting

- **Words** follow Unicode word segmentation (UAX #29). A word is any segment containing at least one letter or digit.
  - Rust uses `unicode-segmentation`'s `unicode_words()`.
  - The frontend's live count uses `Intl.Segmenter('und', { granularity: 'word' })` with `isWordLike`.
- **What is counted:** headings, paragraphs, list items, quotes, attributions, footnotes and `Raw` blocks (as plain text). Front matter and list markers (`-`, `1.`) aren't counted.
- **Links:** the link text is counted as normal and the `href` isn't. One exception: a link whose text is its own URL (the autolink case in §5.2 rule 5) counts as **one word**. Otherwise word segmentation would split `https://example.com/a/b` into several words.
- **Characters:** Unicode grapheme clusters, excluding line breaks.
- **One shared fixture file,** `tests/fixtures/wordcount.json` (text → expected count), is checked by both the Rust and the Vitest suites. This covers contractions, hyphens, em dashes, numbers, emoji and CJK text. The count from Rust is authoritative for stats. The live count in the editor is for display.

## 9. Commands and events

| Command | Input | Output | Notes |
|---|---|---|---|
| `library_tree` | — | `TreeNode[]` (nested) | Read from the index |
| `doc_load` | `id` | `{ meta, ast, hash, word_count }` | `ast` is a `DocBody`; `hash` is the content hash at load time |
| `doc_save` | `id, meta, ast, base_hash, dirty` | `{ hash, word_count, written: bool }` | See below. From the frontend the arguments are camelCase (`baseHash`), as Tauri expects |
| `doc_create` | `parent_id, title` | `TreeNode` | Writes a new file with an id and defaults |
| `search` | `query, limit` | `{ id, title, project_id, snippet }[]` | FTS5 `MATCH`, using `snippet()`. Matches are wrapped in U+E000 and U+E001 (from Phase 2) |
| `index_rebuild` | — | `{ documents, ms }` | |

**What `doc_save` does:**

1. If `dirty` is false, return `written: false` without serializing. Otherwise serialize the AST (with the `meta` as given), and if the result equals the current file bytes, also return `written: false`.
2. If the current file hash differs from `base_hash`, fail with `doc-conflict` and include the disk version. Phase 2 shows the conflict prompt.
3. Otherwise, do a safe write, update the index, set `last_device`, and call `on_document_saved(old_text, new_text)`. That hook does nothing until Phase 4.

**Events emitted to the UI:**

- `library://changed { node_ids }` — the tree or counts changed.
- `doc://changed-on-disk { id, hash }` — a document changed outside the app.
- `doc://removed { id }` — a document was removed outside the app.
- `library://watch-polling {}` — the inotify watch limit was hit and the watcher now polls (§7.6).

**Errors** (Phase 0 §3.1): `library-not-open`, `doc-not-found`, `doc-conflict` (its `detail` is the disk version, shaped like `doc_load`'s output) and `name-invalid` (a title `sanitize` rejects).

## 10. Testing

- **Golden files:** `tests/fixtures/markdown/`, at least 40 pairs of `input.md` and `expected.md` (the canonical output). They cover every element, every combination of marks, escaping edge cases, Unicode, every kind of `Raw` block, footnote renumbering, orphan footnotes, attributions and unknown front matter keys. Expected files are already canonical, so they also test property P3.
- **Link golden files** (part of the 40+): inline links, autolinks, email autolinks, links combined with every other mark, a link spanning two sizes, links around a footnote reference, destinations with spaces, parentheses, query strings, fragments, Unicode and percent-encoding, and every form in the §4.4 table that must become `Raw`. Includes a file whose only content outside its paragraphs is a link reference definition, to prove the gap check keeps it, and a link spanning normal → large → normal sizes.
- **Escaping golden files** (part of the 40+): `&` in text and in destinations, entity-like text such as `&copy;`, `<` and `>` in destinations, quote paragraphs starting with `— ` that aren't attributions, a quote that is only an attribution (kept as `Raw`), and leading and trailing spaces.
- **Link safety test:** no input, generated or hand-written, ever produces a link mark whose `href` scheme is anything other than `http`, `https` or `mailto`. Covers case and whitespace tricks such as `JaVaScRiPt:`, ` javascript:` and entity-encoded schemes.
- **List golden files** (part of the 40+): bulleted and numbered lists, start numbers 0, 1, 7 and 10 (a marker width change), nesting to 4 levels with mixed kinds, every inline mark inside items, links and footnote references in items, hard breaks in items, item text that needs line-start escaping, and every normalization in §4.5 (the expected file shows the canonical result). Plus every form in the §4.5 `Raw` table, including task lists and a 5-level list.
- **Property-based tests** (`proptest`): generate random ASTs (marks, sizes, links with random valid `href`s, lists up to 4 levels with random start numbers, hard breaks, footnotes, quotes, punctuation-heavy and Unicode text) and check P1, P2 and P4. Each run uses 10,000 cases in CI and 1,000,000 in a weekly scheduled job.
- **Fuzzing** (`cargo-fuzz`): feed arbitrary bytes into `parse`. It must never panic, and P1 must hold for whatever it produces. Run for 10 minutes in the weekly job.
- **Safe-write fault injection:** a test helper kills a child process at each step of `safe_write` (using `fail` crate failpoints). After a kill at any point, the target holds either the complete old content or the complete new content, never anything else.
- **Watcher tests:** an external write, a delete, and a rename into and out of the library are each picked up within 1 second, and neither the app's own writes nor writes inside `.wop/` trigger events.
- **Index tests:** after a rebuild, the result is identical to an incremental build of the same files, including trash state. A corrupt index is rebuilt automatically.
- **Library structure tests:** root-level files appear in Unsorted, `sanitize` handles leading dots and multi-byte characters at the 200-byte cut and rejects names made only of dots, slashes and spaces, and duplicate ids are resolved by the rule in §7.3 whatever the scan order.
- **Frontend:** AST ⇄ ProseMirror mapping tests (the editor schema itself is in Phase 2; the mapping functions and their tests are written here).

## 11. Acceptance criteria

- [ ] All golden-file tests pass, and properties P1–P4 hold over 10,000 generated documents in CI.
- [ ] Loading and closing a non-canonical file without editing it never changes it, including when the window loses focus or another document is opened (checked by hashing the file before and after).
- [ ] Fault injection shows no torn or empty files.
- [ ] Deleting `.wop/index.sqlite` and restarting rebuilds it with identical contents.
- [ ] External edits show up in the index within 1 second.
- [ ] Rust and TypeScript agree on every word-count fixture, including the autolink rule.
- [ ] Every supported link form round-trips. Every unsupported form, including link reference definitions, is kept byte for byte as `Raw`. The link safety test passes.
- [ ] Lists up to 4 levels round-trip. The normalizations in §4.5 happen only on an edited save. Every unsupported list form is kept byte for byte as `Raw`.
- [ ] The rebuild budget (2,000 documents in under 3 seconds) is met.

## 12. Tasks

1. AST types with `ts-rs` export.
2. Front matter split, parse and serialize, with order preserved.
3. Block parser on pulldown-cmark, with `Raw` capture.
4. Inline layer: marks, size spans and links (decide on the hand-written fallback by week 2).
5. Lists: mapping, depth limit, normalizations and `Raw` capture.
6. `href` validation (§4.4) and the gap check for content that produces no events.
7. Canonical serializer, escaping and link output rules.
8. Golden-file suite, proptest generators, fuzz target.
9. `safe_write` and fault-injection tests.
10. Scanner, id assignment, `.project.json` and `.folder.json` handling.
11. SQLite schema, migrations, incremental scan and rebuild.
12. File watcher with own-write suppression and the polling fallback.
13. Word counting with the shared fixtures.
14. Commands, events, and the frontend AST ⇄ ProseMirror mapping functions.

## 13. Open questions

None. The size-span question was settled during the phase: the pulldown-cmark post-pass holds up (§5.1 "Fallback").
