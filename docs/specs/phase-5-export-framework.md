# Phase 5 — Export framework and personal-site publishing

**Goal:** the user can pick a document, folder or project, compile it into one document, preview exactly what a target will receive, and publish it to their own site. WordPress, Ghost, Micropub and generic webhook presets are included, and every attempt is logged. This phase builds the pipeline that Phase 6's Substack and Instagram targets plug into.

**Depends on:** Phase 1 (AST), Phase 3 (secrets module), Phase 4 (publication events feed goals).
**Rough size:** about 3 weeks for one developer (estimate).
**Plan references:** §3.4.

---

## 1. Scope

**In scope**

- The compiler: one compiled document from a document, folder or project.
- Converters to HTML, Markdown and plain text.
- The `Target` plugin interface.
- The HTTP-endpoint target with its four presets and payload templating.
- Target configuration UI and credential storage.
- The export dialog, preview pane and dry run.
- Publish confirmation, the publish log and publication events.

**Out of scope:**

- Substack and Instagram (Phase 6).
- Scheduling posts for later.
- Updating or deleting a remote post after it's published. Every publish creates a new post; updating existing posts is a candidate for after 1.0.
- Images (v2).

## 2. Compiler

**Input:**

```text
CompileRequest {
  source_id,                       // document, folder or project id
  excluded_doc_ids: [id],          // unticked in the dialog
  title: String,                   // defaults to the source's name
  doc_titles: None | H1 | H2,      // whether each document's title becomes a heading
  separator: None | SceneBreak | PageBreak,
}
```

**Steps:**

1. Collect the source's documents in tree order (`order` lists, then alphabetical; Phase 1 §7.1), skipping trashed and excluded ones. A document source yields one document.
2. Parse each one into the AST.
3. Join their blocks:
   - If `doc_titles` is set, insert a heading with the document's title before it.
   - Insert the separator between documents. A scene break is a `SceneBreak` block, written as `<hr>` in HTML (the target's stylesheet decides how it looks; the preview stylesheets centre it as `* * *`). A page break is a `PageBreak` block, written as `<hr class="wop-page-break">`. Both are written as `* * *` in Markdown and plain text.
4. **Footnotes:** collect them across documents in order of first reference and renumber them `1..n` for the whole compiled document. Footnote ids are prefixed by document so they can't collide.
5. **Lists across documents:** with no separator, a document ending in a list followed by a document starting with a list of the same kind would merge into one list in Markdown output (Phase 1 §4.5). HTML output keeps them as two lists. The preview warns when this happens for a Markdown target.
6. **Raw blocks** are passed through unchanged, and the preview warns about them: "2 blocks with unsupported formatting will be sent as plain text."
7. **Metadata:** `slug` is a slug of the title (editable), `excerpt` is the first paragraph cut to 300 characters (editable), `tags` is an empty list (editable), and `word_count` is computed. `project_id` is the source's project. Every export unit sits inside a single project, so there's no cross-project compiling.

**Output:** a `CompiledDoc { meta, blocks, footnotes, project_id, included_doc_ids }`, using the same AST plus the two compile-only blocks, `SceneBreak` and `PageBreak`.

## 3. Converters

`src-tauri/src/publish/convert/` holds pure functions, each with golden-file tests.

| Converter | Output |
|---|---|
| `to_html(doc, opts)` | Semantic HTML fragment: `<h1>`–`<h3>` (shifted down one level if `opts.title_as_h1`, with H3 staying H3, so nothing past `<h3>` is ever produced), `<p>`, `<strong>`, `<em>`, `<br>`, and `<blockquote>` (wrapped in `<figure>` with `<figcaption>` when there's an attribution). Lists become `<ul>` or `<ol>` (with `start` when it isn't 1) and `<li>`, nested inside the parent `<li>`. Links become `<a href="…">` (§3.1). Footnote references become `<sup id="fnref-n"><a href="#fn-n">n</a></sup>`, and the notes become `<section class="footnotes"><ol><li id="fn-n">… <a href="#fnref-n">↩</a></li></ol></section>`. Raw blocks become `<p>` with their text escaped. |
| `to_markdown(doc, opts)` | Canonical Markdown (Phase 1 serializer), so links and lists come out in their canonical form. Options: `sizes: keep \| drop`, `footnotes: keep \| endnotes` |
| `to_text(doc, opts)` | Plain text with blank lines between blocks. Footnotes become `[1]` with the notes listed at the end. Lists become lines starting with `• ` or `1. `, indented 2 spaces per level. Links become `text (https://…)`, or just the URL when the text is the URL; `opts.links: inline \| drop` can leave URLs out. |

- **Size handling** is set with `opts.sizes` in the HTML converter:
  - `class` produces `<span class="wop-size-lg">`.
  - `inline` produces `<span style="font-size:1.25em">`.
  - `drop` removes the size.
  - Each target preset chooses a default. Dropping sizes always adds a preview warning (plan §3.4).
- **HTML escaping and sanitizing:** all text is escaped. The output only ever contains the tags above: `h1`–`h3`, `p`, `strong`, `em`, `br`, `blockquote`, `figure`, `figcaption`, `ul`, `ol`, `li`, `a`, `sup`, `section`, `span` and `hr`. A test runs every golden output through `ammonia` with exactly this whitelist and asserts that nothing changes. The allowed attributes are:
  - `href` on `<a>`, with only the `http`, `https` and `mailto` schemes, plus `#fn-…` and `#fnref-…` fragments for footnotes. Also `rel` and `target`, only with the preset's `html_options` values (§3.1).
  - `start` on `<ol>`.
  - `id` on `<sup>` and `<li>`, only of the form `fnref-n` and `fn-n`.
  - `class` on `<section>` (`footnotes`), `<hr>` (`wop-page-break`) and `<span>` (`wop-size-sm`, `wop-size-lg`, `wop-size-xl`).
  - `style` on `<span>`, only `font-size:0.85em`, `font-size:1.25em` or `font-size:1.6em` (checked with an attribute filter).

### 3.1 Links in HTML

- `href` values are written with HTML attribute escaping (`&`, `"`, `<`, `>`). They've already passed the Phase 1 §4.4 check when the document was parsed, and the converter checks the scheme again before writing, so nothing else can get through even if the AST came from somewhere else.
- No `target` or `rel` attributes are added by default. Blog platforms apply their own link policies. Each target preset can set `html_options.link_rel` (for example `"noopener"`) and `html_options.link_target` (`"_blank"`) if the user wants them.
- Links in footnotes are kept. Links in Raw blocks aren't: Raw text is escaped as plain text, as before.
- **Links in the preview:** the iframe uses `sandbox="allow-scripts"` and never `allow-same-origin`, so its content is cross-origin to the app and the parent can't reach into it.
  - The converted HTML never contains scripts (the whitelist above). The only script is a small one the app injects, which calls `preventDefault()` on link clicks and sends `postMessage({ href })` to the parent. Footnote links (`#fn-…` and `#fnref-…`) are handled inside the frame instead: the script scrolls to the target and sends nothing.
  - The parent accepts messages only from the preview frame, checks the scheme again and opens the link with the opener plugin.
  - A CSP in the `srcdoc` allows only that script (by nonce) and the chosen stylesheet.
  - As a second guard, the preview has `<base target="_blank">` and no `allow-popups`, so a click that gets past the script can't navigate the iframe or open a window. The Tauri navigation guard (Phase 2 §2.4) still blocks top-level navigation.

## 4. Target interface

```rust
trait Target {
    fn kind(&self) -> TargetKind;                       // http_endpoint | substack | instagram
    fn validate(&self, cfg: &TargetConfig) -> Vec<ConfigIssue>;
    fn prepare(&self, doc: &CompiledDoc, cfg: &TargetConfig) -> Result<Prepared>;
    //  Prepared { preview: Preview, request: Option<RequestPlan>, warnings: Vec<Warning> }
    async fn publish(&self, prepared: &Prepared, cfg: &TargetConfig, secrets: &Secrets)
        -> Result<PublishResult>;                       // { url: Option<String>, remote_id: Option<String> }
    async fn test_connection(&self, cfg: &TargetConfig, secrets: &Secrets) -> Result<String>;
}
```

- `Preview` is `{ html: String, stylesheet: PreviewStyle }` or, in Phase 6, `{ images: [...], caption: String }`.
- `RequestPlan` is the exact HTTP request that would be sent: method, URL, headers with secrets redacted, and body. It's used for the dry run.
- All network calls go through one `reqwest` client with rustls, a 30-second timeout, a User-Agent of `WriteOfPassage/<version>`, and **no automatic retries** for publish requests, which aren't idempotent.
- **TLS required:** `http://` URLs are refused, except for `localhost`, `127.0.0.1` and `::1`, which allow local development.

## 5. HTTP-endpoint target

### 5.1 Configuration

Target configurations are stored in `$XDG_CONFIG_HOME/write-of-passage/targets.json`, which holds no secrets:

```jsonc
{
  "id": "uuid", "name": "My blog", "kind": "http_endpoint", "preset": "wordpress",
  "url": "https://example.com/wp-json/wp/v2/posts",
  "method": "POST",
  "auth": { "kind": "basic", "username": "me" },        // password lives in secrets: target:<id>:password
  "body_format": "json",                                // json | form | markdown | html
  "template": "{ \"title\": {{ title|json }}, \"content\": {{ html|json }}, \"status\": {{ status|json }} }",
  "extra_headers": { },
  "response_url": { "from": "json", "path": "link" },   // json path | header name (e.g. Location) | none
  "default_status": "draft",                            // draft | publish
  "html_options": { "sizes": "inline", "title_as_h1": false }
}
```

**Authentication kinds:**

| Kind | What's stored in secrets | What's sent |
|---|---|---|
| `none` | — | — |
| `bearer` | `token` | `Authorization: Bearer …` |
| `basic` | `password` | Basic auth with the username |
| `header` | `value` | A user-chosen header name with the stored value |
| `ghost_admin` | `admin_key` (`id:secret`) | `Authorization: Ghost <jwt>`, a JWT minted per request: HS256 with the hex-decoded secret, `kid` = id, `aud` = `/admin/`, expiring after 5 minutes |

### 5.2 Templating

- Templates use `minijinja` with auto-escaping off and strict undefined variables. Every value has to be explicitly passed through a filter such as `|json` or `|urlencode`.
- **Variables:** `title`, `slug`, `html`, `markdown`, `text`, `excerpt`, `tags` (a list), `status`, `date` (ISO 8601), `word_count`, `project_name`.
- **Validation:** the template is rendered with sample data when the configuration is saved. For the JSON body format, the result must parse as JSON.

### 5.3 Presets

Presets fill in the URL pattern, auth kind, template, response mapping and HTML options. The user only enters the site address and credentials.

| Preset | Request | Auth | URL of the result |
|---|---|---|---|
| **WordPress** | `POST {site}/wp-json/wp/v2/posts` with JSON `{title, content, status, excerpt, slug}` | Basic with a WordPress **application password** (the setup text explains how to create one) | JSON `link` |
| **Ghost** | `POST {site}/ghost/api/admin/posts/?source=html` with JSON `{"posts":[{title, html, status, custom_excerpt, tags:[{name}]}]}` and an `Accept-Version` header | `ghost_admin` | JSON `posts.0.url` |
| **Micropub** | `POST {endpoint}` with JSON `{"type":["h-entry"],"properties":{"name":[title],"content":[{"html":html}],"category":tags,"post-status":[status]}}` | Bearer (a token the user pastes in; IndieAuth sign-in is after 1.0) | `Location` header |
| **Generic webhook** | User-defined | Any | User-defined |

- WordPress tags need numeric ids, so in v1 tags aren't sent to WordPress and the preview says so.
- Check the exact Ghost `Accept-Version` value and the Micropub `post-status` support against the current documentation during implementation. Integration tests pin the values that were checked.

### 5.4 Test connection

Test connection sends a request that doesn't change anything:

- **WordPress:** `GET /wp-json/wp/v2/users/me?context=edit`.
- **Ghost:** `GET /ghost/api/admin/site/`.
- **Micropub:** `GET {endpoint}?q=config`.
- **Generic:** an optional user-provided test URL.

It reports "Connected as …" or the HTTP status with a readable explanation, for example "401: the password was rejected. WordPress needs an *application password*, not your login password."

## 6. Export dialog and preview

Opened from a tree node's context menu (Export…) or the document menu (Ctrl+Shift+E):

```
┌ Export "Essays" ─────────────────────────────────────────────────────┐
│ Include                    │  Preview                [Rendered|Request]│
│ ☑ On Walking               │ ┌──────────────────────────────────────┐ │
│ ☑ Drafts/                  │ │  On Walking                          │ │
│   ☐ Untitled               │ │  The first step is the hardest.¹     │ │
│ Title  [Essays          ]  │ │  …                                   │ │
│ Doc titles  (H2 ▾)         │ └──────────────────────────────────────┘ │
│ Separator   (Scene break ▾)│  ⚠ Inline sizes will be removed (Ghost) │
│ Target      (My blog ▾)    │  ⚠ 1 block with unsupported formatting  │
│ Status      (Draft ▾)      │                                          │
│ Slug / Excerpt / Tags …    │      [Copy HTML] [Dry run] [Publish…]   │
└──────────────────────────────────────────────────────────────────────┘
```

- **The left column** has the include tree (only shown for folders and projects), the compile options, the target and per-export overrides (status, slug, excerpt, tags). The settings used for each source node are remembered for next time.
- **Rendered preview:**
  - Shown in an `<iframe sandbox="allow-scripts">` (only the injected link handler, §3.1; no same-origin) with `srcdoc`.
  - Styled with a neutral "blog" stylesheet chosen by `PreviewStyle`: serif article, sans article, or the target's own stylesheet URL if the user provided one. A stylesheet URL is the only network fetch in the preview, and only when the user has set one.
  - Updates 300 ms after any option changes.
- **The Request tab** shows the `RequestPlan`: method, URL, headers (`Authorization: ••••••`) and the pretty-printed body.
- **Warnings** come from the compiler, converter and target. Each one explains what will happen.
- **Actions:**
  - **Copy HTML** and **Copy Markdown** put the output on the clipboard, as an offline export.
  - **Dry run** marks the Request tab as final, without sending anything.
  - **Publish…** opens a confirmation (§7).
  - **Save as file…** writes `.html`, `.md` or `.txt`.

## 7. Publishing

- **Confirmation dialog:** "Publish *Essays* to *My blog* as **Draft**? 4,210 words · 3 documents." If the status is Publish (public), the button is the purple fill colour and reads **Publish publicly**, and there's no "don't ask again" option.
- **While sending:** a progress state. The dialog can't be closed until a response arrives or the 30-second timeout is reached.
- **On success:** shows the returned URL with Open and Copy buttons. A `publication` event is appended (§8).
- **On failure:** shows a readable error built from the HTTP status and any response message, cut to 2 KB with secrets redacted. Failures are logged but never retried automatically. "Try again" is a separate, deliberate click.
- **Unknown outcome:** if the connection drops after the request was sent, the result shows as "Unknown: check your site before trying again", to avoid accidentally posting twice.

## 8. Publish log

- **Every attempt** (success, failure or unknown) is appended to the device's event log (Phase 4 §2.3):

  ```jsonc
  {"v":1,"id":"uuid","type":"publication","ts":"…","date":"…","tz":"…",
   "project":"a19f…","source_node":"…","docs":["…"],"target_id":"…","target_kind":"http_endpoint",
   "target_name":"My blog","status":"success","remote_status":"draft",
   "url":"https://…","remote_id":"123","words":4210,"error":null}
  ```

- **Which attempts count toward goals:** only `status: "success"` creates a row in `publications` (Phase 4 §2.4). By default, drafts **don't count**. A setting, `goals.count_drafts`, defaults to false.
- **Publish log screen** (Settings → Publishing → Log, or from the document menu, filtered to that source): a table of date, title, target, status and link. Failed rows show the error. A "Mark as published" action turns a draft success into a counted publication once the user publishes the draft on the site, by writing a `manual_publication` event linked to the attempt id.

## 9. Credentials

- Configurations store the names of their secrets, never the values. Values are stored with the Phase 3 secrets module under `target:<id>:<field>`.
- The target form shows the field as "Saved ••••" with a Replace button. Values can't be read back into the UI.
- Deleting a target deletes its secrets.
- `targets.json` is in the config folder, outside the library, so it isn't part of library backups. A future "Export settings" feature would leave secrets out.

## 10. Testing

- **Compiler:** golden tests for ordering, exclusions, every `doc_titles` and separator option, footnote renumbering across documents, and raw-block warnings.
- **Converters:** golden HTML, Markdown and text for every AST feature, including nested lists of mixed kinds, a numbered list with `start` 7, links with marks, links with `&` and quotes in the URL, and links inside footnotes and list items. A test confirms that a `javascript:` URL inserted directly into an AST (bypassing the parser) is refused by `to_html`. HTML output must survive the `ammonia` whitelist unchanged, including page breaks, sizes as classes and as inline styles, footnotes, and `title_as_h1` with H3 headings (which stay `<h3>`). A preview test clicks a link and checks that the opener is called and the iframe doesn't navigate. A preview test clicks a footnote reference and its ↩ link and checks that the frame scrolls. Property test: for documents without compile-only blocks, `to_markdown` with sizes and footnotes kept gives the same result as the Phase 1 serializer.
- **Templating:** strict undefined variables, JSON validation, and that the `|json` filter escapes correctly (quotes, newlines, `</script>`).
- **Targets:** `wiremock` servers for each preset check the exact requests (method, path, headers including the Ghost JWT claims, body), the response URL extraction, and the 401, 404, 500, timeout and dropped-connection paths, including the "unknown outcome" state.
- **Real-service integration:** a CI job (manual or nightly, using repository secrets) publishes a draft to a throwaway WordPress instance and a throwaway Ghost instance running in Docker (official images), then deletes the drafts.
- **End-to-end:** export a 3-document project to the mock WordPress, the success URL appears, a log row is written, and a publications goal increases (with drafts counted for the test).

## 11. Acceptance criteria (plan §6: "a compiled project is published to a test WordPress or Ghost instance from the preview")

- [ ] A 3-document project with footnotes, quotes, inline sizes, nested lists and links publishes to both a Dockerized WordPress and a Dockerized Ghost, and the post renders correctly there.
- [ ] The post body in the preview matches the HTML that's sent, byte for byte (tested). Only the preview's own wrapper (the injected script, `<base>` and CSP) is added around it.
- [ ] The dry run shows the exact request with secrets redacted, and no network call is made (asserted with a mock that fails on any call).
- [ ] No secret appears in `targets.json`, logs, the event log or backups (grep test over all of them after an e2e run).
- [ ] Failed and unknown outcomes are shown clearly and never retried automatically.
- [ ] Successful publications update publication goals according to the `count_drafts` setting.

## 12. Tasks

1. Compiler and its compile-only blocks.
2. HTML, Markdown and text converters, plus the sanitizer test.
3. `Target` trait, the HTTP client and the TLS rule.
4. HTTP-endpoint target: auth kinds (including the Ghost JWT) and templating.
5. Presets and test connection.
6. Target configuration UI, with secrets wired up through the Phase 3 module.
7. Export dialog, preview iframe and request view.
8. Publish flow: confirmation, result states and unknown outcome.
9. Publish log events, publications wiring and the log screen.
10. Mock-server tests, Docker integration job and e2e.
