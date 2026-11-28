# Phase 6 — Substack and Instagram targets

**Goal:** publishing to Substack and Instagram within the limits each platform sets (plan §3.4, §8). For Substack, the app hands over ready-made rich text that the user pastes in, because there's no official API. For Instagram, the exporter turns text into on-brand image cards, hosts them where the user chooses, and publishes a carousel through the Instagram Graph API.

**Depends on:** Phase 5 (compiler, converters, `Target` interface, publish log, secrets).
**Rough size:** about 3 weeks for one developer (estimate). Instagram is most of it.
**Plan references:** §3.4 (targets table), §3.5 (palettes for cards), §8 (risks).

---

## 1. Scope

**In scope**

- **Substack target:** rich HTML on the clipboard, a button to open the editor, and confirming the post afterwards.
- **Instagram target:** card renderer, card editor, caption builder, image hosting (S3-compatible, WordPress media, generic upload), Graph API publishing, and token management.

**Out of scope**

- The unofficial Substack API integration. Per the plan it's experimental and "later", so it's post-1.0, behind a flag. §2.5 only sketches its constraints.
- Instagram Reels and Stories.
- Scheduling.
- Hashtag suggestions.

## 2. Substack target

### 2.1 What the target produces

`prepare()` runs `to_html` with options tuned for Substack's editor:

| Content | How it's handled |
|---|---|
| Headings | H1–H3, kept |
| Bold, italic, block quotes | Kept. An attribution becomes an italic paragraph inside the quote, starting with "— ". |
| Links | Kept as `<a href>`, with no `target` or `rel`. Substack's editor keeps pasted links. |
| Lists | Kept as `<ul>` and `<ol>`, including nesting. Substack's editor may flatten deeper levels or ignore a numbered list's start number; the paste-fidelity check (§2.1) records which, and the preview warns about whatever doesn't survive. |
| Inline sizes | **Dropped**, with a warning. Substack's editor has no font sizes. |
| Footnotes | Converted to an **endnotes** section: superscript numbers in the text, and a "Notes" heading followed by a numbered list. Warning: "Substack's own footnotes can't be created by pasting; your notes will appear as a numbered list at the end." |
| Scene breaks | `<hr>`, which Substack renders as a divider |
| Page breaks | Dropped |

- **Preview style:** a stylesheet that resembles Substack's article typography (serif body text, generous spacing). It's built from scratch, not copied from Substack.
- **Paste fidelity:** confirm during implementation which tags survive pasting into Substack's editor in a current browser. Record the results in `docs/qa/substack-paste.md` and tune the converter options to match.

### 2.2 Configuration

```jsonc
{ "id": "…", "kind": "substack", "name": "My newsletter",
  "publication_url": "https://example.substack.com" }
```

There are no credentials, because the copy-and-paste flow doesn't need any.

### 2.3 Flow in the export dialog

The Publish button is replaced by a three-step panel:

1. **Copy for Substack:** writes both `text/html` and `text/plain` to the clipboard with `tauri-plugin-clipboard-manager`. If the HTML clipboard format doesn't work under a desktop or session type (check Wayland and X11 on GNOME and KDE), the fallback opens a local preview window where the user selects all and copies.
2. **Open Substack editor:** opens `publication_url` plus the new-post path in the default browser with `tauri-plugin-opener`. Confirm the path at implementation; if it changes, it falls back to the publication's dashboard.
3. **After publishing on Substack:** "Paste the post URL" (optional) and **Mark as published**. This writes a `publication` event with `target_kind: "substack"` and `status: "success"`, which counts toward goals. If the user closes the dialog without marking, the attempt is logged as `status: "handed_off"`, which doesn't count. The publish log offers "Mark as published" later.

### 2.4 Tests

- Golden HTML for the Substack converter options.
- A clipboard round-trip test (write, then read back the HTML) on the Ubuntu CI runner under Xvfb.
- The manual paste-fidelity check on all four configurations, recorded in the QA file.

### 2.5 Later: unofficial draft creation (sketch only, not built in this phase)

- Opt-in, labelled **Experimental**, and isolated in `src-tauri/src/publish/substack_unofficial.rs` behind a Cargo feature that's **off** in release builds until it's reviewed.
- Requires the user's session cookie (stored with the secrets module). Creates **drafts only**, never published posts.
- The settings screen warns that it may break without notice and may conflict with Substack's terms.
- The copy-and-paste flow always stays available and remains the default.

## 3. Instagram target

### 3.1 Platform constraints (from the plan; recheck at implementation)

- **Account:** publishing needs a professional account (Business or Creator) and a Meta app registered by the user. The newer *Instagram API with Instagram Login* doesn't need a linked Facebook Page, unlike the older Facebook Login path. **Use Instagram Login if it still supports content publishing when implementation starts.**
- **Media:** carousels hold up to 10 items. Images must be **JPEG**, with an aspect ratio from 4:5 to 1.91:1, so 1080×1350 (4:5) is used. Images are fetched by Instagram **from a public URL**.
- **Caption:** at most 2,200 characters and 30 hashtags.
- **Rate limit:** API-published posts are limited per account per 24 hours. Query the `content_publishing_limit` endpoint before publishing and show the remaining quota.
- **App review:** a Meta app in development mode can publish to accounts that hold a role on that app. That's the user's own account in this "bring your own app" model, so **app review shouldn't be needed**. Confirm this before committing to the design; if it's wrong, revisit the scope of this phase.

### 3.2 Setup wizard (Settings → Publishing → Add Instagram)

1. Explain the requirements with links to Meta's documentation: a professional account and a Meta developer app.
2. Get credentials, using the **paste-token** approach. The user generates a long-lived access token in the Meta app dashboard and pastes it in, along with the app id. The wizard calls the `me` endpoint to show the account name and the IG user id.
   - Why not OAuth in v1: OAuth needs a registered HTTPS redirect URI, which a local-only desktop app can't easily provide. A loopback or custom-scheme flow is a later improvement.
3. **Token refresh:** long-lived tokens expire after about 60 days. The backend refreshes the token when it's more than 24 hours old, at most once a day while the app is running, using the refresh endpoint for the chosen login type. The settings screen shows "Token expires on …", and a notice appears 7 days before expiry if refreshing keeps failing.
4. Choose an image host (§3.5) and test it by uploading and then deleting a 1×1 test JPEG.

### 3.3 Cards and captions

**Content modes,** chosen in the export dialog:

| Mode | Cards | Caption |
|---|---|---|
| **Excerpt** (default) | The user selects paragraphs (checkboxes in the include list), which are laid out across cards | Title + excerpt + link (if set) + hashtags |
| **Full text** | The whole compiled text is split into cards (warns and cuts at 10 cards) | Title + hashtags |
| **Quote card** | One card holding a single selected paragraph or quote, displayed large | The rest of the excerpt + hashtags |

**Card editor,** in the preview pane:

- A strip of card thumbnails, plus a large view of the selected card.
- Controls: palette (any of the nine from plan §3.5, defaulting to the app theme's palette, dark variant), font (one of the four bundled fonts), text size (S / M / L), a cover card on or off (the title in large text), page numbers on or off, a handle or footer line (for example `@me`), and alignment (left or centre).
- Changing a control re-renders the thumbnails within 300 ms (§3.4 budget).
- The user can move a card break to an earlier point ("Move to next card") to fix awkward splits.

**Layout rules:**

- Cards are 1080×1350 with 96 px margins.
- Body text uses the chosen size, with a line height of 1.45.
- Paragraphs are never split across cards unless a single paragraph doesn't fit on one card. It's then split at a sentence boundary, and failing that at a word boundary.
- Headings start a new card when there's less than 30% of the card left.
- Inline sizes and bold or italic are **kept** on cards.
- **Lists** are drawn with their bullets or numbers and a hanging indent of 1.2em per level. A list may continue onto the next card, but a single item is never split across cards unless it doesn't fit on one card by itself. A list continued on a new card keeps its numbering.
- **Links** can't be clicked in an image, so cards show only the link text, underlined in the accent colour so the reader knows there's a link. The URL itself isn't drawn, except for links whose text is the URL. Those are drawn as text, shortened to the host and path if longer than 40 characters.
- Footnote references are dropped from cards. Footnote text can optionally go on a final "Notes" card.
- Quote attributions are right-aligned in the accent colour.

**Caption builder:**

- An editable text area, pre-filled according to the mode.
- A live counter (characters out of 2,200, hashtags out of 30). Going over a limit disables Publish.
- No markup: bold and italic are dropped, footnotes are removed, and blank lines between paragraphs are kept.
- **Lists** become one line per item starting with `• ` or `1. `. Nested items are indented with two non-breaking spaces per level, because Instagram removes ordinary leading spaces.
- **Links:** Instagram doesn't make links in captions clickable. The caption keeps the link text only. An option, "List link URLs at the end of the caption" (off by default), adds a "Links:" section with one `text: URL` line per link, within the 2,200-character limit. The preview always warns: "3 links won't be clickable on Instagram."

### 3.4 Card renderer (Rust)

- Lives in `src-tauri/src/publish/instagram/render.rs`. It uses `cosmic-text` for shaping, line breaking and font fallback, with the bundled TTF fonts (Phase 0 §7.4), and `tiny-skia` for drawing. The `image` crate encodes JPEG at quality 90, in sRGB, under 8 MB.
- **Why Rust and not the webview:** identical output every time, no tainted-canvas or `foreignObject` problems in WebKitGTK, and testable with golden images.
- **The same layout engine** produces the low-resolution thumbnails, scaled to 0.25, for the editor.
- **Budget:** under 150 ms per card at full resolution, and under 300 ms for a full set of thumbnails.

### 3.5 Image hosting

```text
trait ImageHost {
  async fn upload(&self, jpeg: &[u8], name: &str) -> Result<HostedImage>;   // HostedImage { public_url, delete_handle }
  async fn delete(&self, handle: &DeleteHandle) -> Result<()>;
}
```

| Host | Configuration | Notes |
|---|---|---|
| **S3-compatible** (AWS S3, Cloudflare R2, Backblaze B2, MinIO) | Endpoint, bucket, region, public base URL, and an access key id and secret (stored with the secrets module) | Signed `PUT` with `rusty-s3`. The objects must be publicly readable through the base URL; the wizard checks this with an anonymous `GET`. |
| **WordPress media** | Reuses an existing WordPress target's site and credentials | `POST /wp-json/wp/v2/media`; the public URL is `source_url` in the response |
| **Generic upload endpoint** | Uses the Phase 5 HTTP-endpoint configuration (URL, auth, multipart field name, response URL path) | For custom hosts |

- **Uploaded file names** are `wop-<random>-<n>.jpg`, so they can't be guessed before publishing.
- **Cleanup:** after Instagram reports the post as published, the uploaded images are deleted if `delete_after_publish` is on (the default). Instagram stores its own copy. If deletion fails, the publish log records "manual cleanup needed" with the URLs.

### 3.6 Publishing sequence

1. **Check the quota** with `content_publishing_limit`. Abort with a message if the account has no posts left.
2. **Render** the full-resolution JPEGs.
3. **Upload** them in parallel, at most 3 at a time. If any upload fails, delete the ones that succeeded and stop.
4. **Create containers:**
   - For one card: `POST /{ig-user-id}/media` with `image_url` and `caption`.
   - For several: one container per image with `is_carousel_item=true`, then a `CAROUSEL` container with `children` set to the ids and the `caption`.
5. **Wait for processing:** check each container's `status_code` every 2 seconds, for up to 2 minutes, until it's `FINISHED`. `ERROR` or a timeout aborts with Meta's error message.
6. **Publish** with `POST /{ig-user-id}/media_publish` and `creation_id`. This is the one step that can't be undone, and it's never retried automatically.
7. **Get the link** by requesting the published media's `permalink`, then log a `publication` event with the permalink as `url`.
8. **Clean up** the hosted images (§3.5).

- **Progress:** the publish dialog shows each step ("Uploading 3/7", "Instagram is processing images", …).
- **Failures:** a failure before step 6 publishes nothing and cleans up after itself. If step 6 itself times out, the result is reported as **unknown**, like in Phase 5 §7, with a link to the account's profile so the user can check.

### 3.7 Configuration

```jsonc
{ "id": "…", "kind": "instagram", "name": "@me",
  "login_kind": "instagram",               // instagram | facebook
  "app_id": "…", "ig_user_id": "…", "token_obtained": "…",
  "image_host": { "kind": "s3", "endpoint": "…", "bucket": "…", "region": "auto",
                  "public_base_url": "https://img.example.com/", "delete_after_publish": true },
  "card_defaults": { "palette": 1, "font": "literata", "size": "M", "cover": true,
                     "page_numbers": true, "footer": "@me", "align": "left" } }
```

Secrets: `target:<id>:access_token`, plus `target:<id>:s3_secret` or the WordPress target's existing credentials.

## 4. Testing

- **Renderer golden images:** a fixture set covering each mode, palette, font and size, long words, very long paragraphs, CJK text, emoji fallback, quotes with attribution, and a notes card. Compared with a per-pixel tolerance (`image-compare`, at least 0.995 similarity), because font rasterization can differ slightly between FreeType versions. Golden images are regenerated deliberately with `UPDATE_GOLDEN=1`.
- **Pagination tests:** a property test checks that no card overflows its text box, that all selected text appears exactly once in order across the cards, and that the 10-card limit is enforced. Generated documents include nested lists and links, and the test also checks that list items are only split when they don't fit on one card and that numbering continues across cards.
- **Caption tests:** the counters, hashtag counting (`#` followed by word characters), the markup removal, list lines with non-breaking indentation, and the optional "Links:" section, including when it would push the caption over 2,200 characters (the section is cut short with a warning).
- **Graph API mock:** a `wiremock` server simulating quota, container creation, processing (`IN_PROGRESS` followed by `FINISHED` or `ERROR`), publish, permalink, and expired-token errors. Cleanup is checked on every failure path.
- **Image host tests:** MinIO in Docker for S3, the Phase 5 WordPress Docker instance for media, and a mock for the generic endpoint. The public-readability check passes and fails as expected.
- **Real account (manual, documented):** a test professional account and a Meta app in development mode. Publish a single image and a 5-card carousel, and record the results in `docs/qa/instagram.md`, including confirming the assumptions in §3.1.

## 5. Acceptance criteria (plan §6: "a carousel post is published to a test Instagram Business account")

- [ ] A 5-card carousel built from a compiled project, with the default palette and the cover card, publishes to the test account. The permalink appears in the publish log and counts toward publication goals.
- [ ] The uploaded images are deleted from the host afterwards (when cleanup is on).
- [ ] Every failure path before the final publish step leaves no Instagram post and no leftover hosted images (checked against the mock).
- [ ] Card previews match the published JPEGs (same renderer, checked against the golden images).
- [ ] Substack's copy flow keeps headings, bold, italic, links, lists, quotes, dividers and endnotes when pasted (manual QA on GNOME and KDE). "Mark as published" counts toward goals.
- [ ] Token refresh works with a simulated nearly-expired token, and the expiry notice appears when refreshing fails.

## 6. Tasks

1. Substack converter options, preview style and golden tests.
2. Substack three-step flow, clipboard handling and "handed off" log status.
3. Substack paste-fidelity QA.
4. Confirm the Instagram platform assumptions (§3.1) **before** building the rest.
5. Card layout engine and renderer, with golden images.
6. Card editor UI and thumbnails.
7. Caption builder.
8. Image hosts: S3, WordPress media and generic.
9. Instagram setup wizard and token refresh.
10. Publishing sequence, progress UI and cleanup.
11. Mock Graph API tests and real-account QA.
