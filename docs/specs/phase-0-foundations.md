# Phase 0 — Foundations

**Goal:** an empty but real app. It builds, is tested and packaged in CI, opens a library folder, saves settings and shows the black-and-purple theme. All later phases build on these conventions.

**Depends on:** nothing.
**Rough size:** about 2 weeks for one developer (estimate).
**Plan references:** §2 (stack), §3.5 (theme), §6.

---

## 1. Scope

**In scope**

- Repository scaffold: Tauri 2, React and TypeScript (strict), Vite, pnpm.
- Conventions for Rust and TypeScript: linting, formatting, errors and logging.
- CI on GitHub Actions: lint, test, build the AppImage, `.deb` and `.rpm`, and an end-to-end smoke test.
- App settings store.
- First-run library picker, and creation of the library marker.
- App shell layout with placeholder panels.
- Theme token generator, all nine palettes, and the contrast test.
- Bundled fonts.

**Out of scope:** reading or writing documents (Phase 1), real panel contents (Phases 2 and 4), and onboarding polish (Phase 7).

## 2. Repository layout

The layout follows plan §7, with these concrete additions:

```
write-of-passage/
  package.json, pnpm-lock.yaml, vite.config.ts, tsconfig.json
  .github/workflows/ci.yml
  src/
    app/                # shell layout, routing between panels, error boundary
    theme/
      palettes.ts       # the nine palettes (source of truth)
      tokens.ts         # derives every role from a palette (pure functions)
      contrast.ts       # WCAG luminance and contrast ratio
      theme.test.ts
    settings/           # typed client for the settings commands
    lib/ipc.ts          # typed wrappers around Tauri `invoke`
  src-tauri/
    Cargo.toml, tauri.conf.json, capabilities/
    src/
      main.rs, lib.rs
      error.rs          # AppError and its serialization to the UI
      settings.rs
      library.rs        # library marker, open/create
      logging.rs
    fonts/              # bundled OFL fonts + their licence files
  tests/e2e/            # WebdriverIO + tauri-driver
  docs/
```

## 3. Conventions

### 3.1 Errors across the IPC boundary

- Every Tauri command returns `Result<T, AppError>`.
- `AppError` serializes to `{ code: string, message: string, detail?: unknown }`. `code` is a stable kebab-case value such as `library-not-found` or `settings-invalid`, and the UI matches on it. `message` is readable text for the user. Raw error strings never reach the UI.
- `src/lib/ipc.ts` wraps `invoke` so that every call is typed and rejects with an `AppError`.

### 3.2 Logging

- The backend uses `tracing`, writing to `$XDG_STATE_HOME/write-of-passage/logs/` (by default `~/.local/state/…`). Files rotate daily and are kept for 14 days.
- The frontend forwards `console.error` and uncaught errors to the backend log through a `log_frontend` command.
- Logs never contain document text, secrets or tokens. A `Redacted<T>` wrapper type makes this hard to get wrong.
- Nothing is sent over the network (plan §1).

### 3.3 Code quality

- **TypeScript:** `strict: true`, ESLint (typescript-eslint recommended plus react-hooks), Prettier.
- **Rust:** edition 2021 or later, `cargo fmt`, `cargo clippy -D warnings`.
- **`package.json` scripts:** `lint`, `format`, `test` (Vitest and `cargo test`), `test:e2e` and `tauri`. These are the commands documented in the README; keep the two in step.
- **Frontend state:** Zustand, with one store per area (settings, library, and later editor, goals, export).
- **Strings:** every user-facing string goes through an i18n layer (`i18next` with `react-i18next`) from the start, so translations can be added later. 1.0 ships in English only (Phase 7).
- **Commits:** short imperative subject lines. No other process is required at this stage.

## 4. App settings

Settings are stored at `$XDG_CONFIG_HOME/write-of-passage/settings.json` (by default `~/.config/…`). Later phases add keys; Phase 0 creates the file with these:

```jsonc
{
  "schema_version": 1,
  "device_id": "uuid-v4",            // generated on first run, never changes (plan §4, v2 sync)
  "library_path": "/home/me/WriteOfPassage",
  "theme": { "palette": 1, "variant": "system" },   // variant: "dark" | "light" | "system"
  "editor": { "default_font": "literata", "default_size": 18, "zoom": 1.0 },
  "recent_documents": []
}
```

- Settings are read and written only by the backend, through the `settings_get` and `settings_update` commands. `settings_update` takes a partial patch, validates it, and saves it with the safe-write routine (temporary file, `fsync`, rename).
- A missing key falls back to its default. A file that can't be parsed is renamed to `settings.json.broken-<timestamp>`, defaults are used, and the UI shows a warning. Startup never fails because of bad settings.
- A `schema_version` and a migration function are in place from day one.

## 5. Library marker and picker

- A library is any folder containing `.wop/library.json`:

  ```json
  { "library_id": "uuid-v4", "format_version": 1, "created": "2026-11-27T16:40:00-06:00" }
  ```

- **First run, or `library_path` missing or invalid:** a full-window picker offers:
  - "Create library at ~/WriteOfPassage" (the default).
  - "Choose a folder…", using the native dialog from `tauri-plugin-dialog`. A folder without the marker is offered as a new library. An empty folder is used as is; a folder with existing files gets a confirmation first.
  - "Open existing library…".
- **Commands:**
  - `library_open(path)` returns `{ library_id, path }` or an error with code `library-not-found` or `library-format-too-new`.
  - `library_create(path)` creates the marker.
- A `format_version` newer than the app supports is refused with a clear message. The app never "upgrades" a library it doesn't understand.

## 6. App shell

```
┌──────────────┬──────────────────────────────────┬──────────────┐
│ Projects     │                                  │ Goals        │
│ (placeholder)│        Editor area               │ (placeholder)│
│              │        (empty-state message)     │              │
├──────────────┴──────────────────────────────────┴──────────────┤
│ status bar: library name · (word count later) · backup status   │
└─────────────────────────────────────────────────────────────────┘
```

- Both side panels can be resized (and the width is saved) or collapsed. Ctrl+\ toggles the left panel and Ctrl+Shift+\ toggles the right one.
- The window size and position are saved with `tauri-plugin-window-state`.
- Settings → Appearance is a real screen in this phase. It has a palette picker with live previews of all nine palettes and a dark/light/system choice.

## 7. Theme system

### 7.1 Source of truth

`src/theme/palettes.ts` lists the nine palettes exactly as in plan §3.5: `primary`, `secondary`, `accent`, `group`, and `hasLight`. Palettes 4–6 have `hasLight: false`.

### 7.2 Derived tokens

`tokens.ts` exports `deriveTokens(palette, variant) → Record<TokenName, Hex>`, a pure function. The tokens are:

| Token | Dark variant | Light variant |
|---|---|---|
| `--wop-bg` | primary | accent |
| `--wop-surface` | primary lightened 5% (in OKLCH lightness) | accent darkened 3% |
| `--wop-surface-2` | primary lightened 9% | accent darkened 6% |
| `--wop-text` | accent (palettes 1–3, 7–9); for 4–6, a neutral off-white chosen by the search below | primary |
| `--wop-text-muted` | `--wop-text` mixed 35% toward bg, but only as far as still reaches 4.5:1 | the same rule |
| `--wop-fill` | secondary | secondary |
| `--wop-fill-text` | accent, or `#FFFFFF` if accent on secondary is below 4.5:1 (palette 5) | accent |
| `--wop-link` | secondary lightened step by step in OKLCH until it reaches 4.5:1 on `--wop-surface-2` | secondary darkened step by step in OKLCH until it reaches 4.5:1 on `--wop-surface-2` |
| `--wop-focus` | the same as `--wop-link` | the same as `--wop-link` |
| `--wop-highlight` | accent (4–6), otherwise `--wop-link` | secondary |
| `--wop-border` | the text color mixed toward bg until the contrast is about 1.6:1 (decorative only) | the same rule |

- **The "search" for a derived color:** step the OKLCH lightness up or down by 0.01 until the target contrast is reached, and fail if it never is. This makes the derived tints repeatable and testable.
- **Applying the theme:** tokens go on `:root` as CSS custom properties. The variant can change at runtime without a reload.
- **System variant:** follows Tauri's window theme (`getCurrentWindow().theme()` and `onThemeChanged`), not the `prefers-color-scheme` media query. WebKitGTK takes `prefers-color-scheme` from GTK 3's dark-theme setting, not from the desktop's dark style, so the media query alone reports light on a dark GNOME desktop.
  - tao 0.37.3 and later reads the desktop's colour scheme from the XDG desktop portal (`org.freedesktop.appearance` `color-scheme`) and sends a theme-changed event to each window when it changes. This needs tao's `dbus` feature, which Tauri turns on by default. So the app requires `tauri` 2.12.7 or later with tao 0.37.3 or later in `Cargo.lock`, and keeps Tauri's default features.
  - The app never calls `set_theme(Some(..))` on the window. A desktop change would override it anyway (tao #1382, still open), and the explicit dark and light variants are applied only through the CSS tokens.
  - The portal read blocks the main thread for up to 5 seconds if the portal is slow, so the theme is read once at startup and then followed through events.
  - Upstream only tested this on GNOME with Wayland. KDE and X11 are covered by the manual test in §9, step 4.
- **Palettes 4–6** always use the dark variant, even when the user chooses light. The Appearance screen explains why.

### 7.3 Contrast test (fails the build)

`theme.test.ts` checks every palette × variant. The pairs and minimum ratios are:

| Pair | Minimum |
|---|---|
| text / bg | 4.5 |
| text / surface | 4.5 |
| text / surface-2 | 4.5 |
| text-muted / bg | 4.5 |
| fill-text / fill | 4.5 |
| link / bg | 4.5 |
| link / surface | 4.5 |
| link / surface-2 | 4.5 |
| focus / bg | 3.0 |
| highlight / bg | 3.0 |

- It also asserts the measured facts the plan relies on, so any change to a palette is noticed. For example, secondary on primary must stay below 4.5 (so purple is never used directly as dark-mode text), and palette 5's accent-on-secondary must be about 2.9.

### 7.4 Fonts

- Bundle Literata, Source Serif 4, Inter and JetBrains Mono as TTF files (OFL 1.1). Each font's licence file ships next to it. The same files serve the webview and the Phase 6 card renderer, which can't read WOFF2.
- Only the needed weights are included: 400, 400 italic, 600, 600 italic, 700 and 700 italic for the text fonts. 600 italic is the default H3 style (Phase 2 §3).
- Fonts are referenced with `@font-face` from app assets. Nothing is loaded from the network.

## 8. CI (GitHub Actions)

The workflow is `.github/workflows/ci.yml`. It runs on every push and on pull requests.

| Job | Runner | Steps |
|---|---|---|
| `lint` | ubuntu-26.04 | Install the Tauri system packages, then `pnpm lint` (ESLint, Prettier check, `cargo fmt --check` and `cargo clippy -D warnings`) |
| `test` | ubuntu-26.04 | Install the Tauri system packages, then `pnpm test` (Vitest and `cargo test`) |
| `build` | ubuntu-26.04 | Install the Tauri system packages (the README's Ubuntu list, including `libwebkit2gtk-4.1-dev`), run `pnpm tauri build` → AppImage, `.deb` and `.rpm`, and upload them as artifacts |
| `e2e-ubuntu` | ubuntu-26.04 | Install `webkitgtk-webdriver` (it provides `/usr/bin/WebKitWebDriver` and is built against `libwebkit2gtk-4.1-0`), run the WebdriverIO smoke test under `xvfb-run` against the built binary |
| `e2e-fedora` | ubuntu-26.04 with a `fedora:latest` container | Install the `.rpm` and `webkitgtk6.0`, the only Fedora package that ships `WebKitWebDriver`. Run the same smoke test under Xvfb |

- The **e2e smoke test** checks four things: the app starts, the first-run picker appears, a library is created in a temporary folder, and switching the palette changes `--wop-bg`.
- CI can't test GNOME or KDE themselves; those are covered by the manual check in §9.
- `lint` and `test` need the system packages because `clippy` and `cargo test` compile the Tauri crate. Both e2e jobs depend on `build` (`needs: build`) and download its artifacts.
- **Fedora WebDriver risk:** Fedora doesn't package a WebDriver for the 4.1 API. `webkitgtk6.0` is built from the same source package at the same version as `webkit2gtk4.1` (2.54.1-2.fc45), so its driver will probably work with the 4.1 app, but no one has reported trying it. Check it in the first week of the phase: a `fedora:45` container with `webkit2gtk4.1`, `webkitgtk6.0` and `tauri-driver`, running the built app under Xvfb. If it doesn't work, build `WebKitWebDriver` from Fedora's `webkitgtk` source in the CI image, or make `e2e-fedora` a non-blocking job and rely on the §9 manual test for Fedora.

> **Packaging note:** CI builds all three v1 formats from plan §2 (AppImage, `.deb` and `.rpm`) from the first phase, so packaging problems show up early. Tauri builds the `.rpm` with no extra work.

## 9. Manual test on the four configurations

Run this on Ubuntu 26.04 LTS and the current Fedora release, each on GNOME and on KDE Plasma (Wayland sessions, plus X11 where the desktop still offers it):

1. Install the native package (`.deb` or `.rpm`), launch from the app menu, and check that the icon and name are right.
2. Launch the AppImage too.
3. Create a library, quit, and relaunch. The library reopens.
4. Switch the desktop between dark and light while the app is set to "system". The app follows within a second.
5. Resize and collapse the panels, quit, and relaunch. The layout is restored.
6. Check that text renders crisply with each of the four bundled fonts, including with fractional scaling at 125% or 150% where the desktop offers it.

The results go in `docs/qa/phase-0.md`.

## 10. Acceptance criteria

- [ ] CI is green on all five jobs, and the AppImage, `.deb` and `.rpm` are attached to each run.
- [ ] The contrast test passes for all nine palettes and every variant, and fails if a palette is edited so that any pair drops below its minimum (shown with a deliberately broken palette in a test).
- [ ] First run creates `~/.config/write-of-passage/settings.json`, containing a `device_id`, and `.wop/library.json`.
- [ ] A corrupt `settings.json` doesn't stop the app from starting.
- [ ] A library with an unsupported `format_version` is refused with a message.
- [ ] The manual test in §9 passes on Ubuntu 26.04 GNOME (Wayland). KDE and Fedora are carried over to Phase 2's run of this checklist.

## 11. Tasks

1. Scaffold with `create-tauri-app` (React + TS), add pnpm, ESLint and Prettier.
2. Write `AppError`, `ipc.ts` and logging.
3. Build the settings module, with tests for defaults, patching and corrupt-file recovery.
4. Write the library marker code and the picker screen.
5. Build the shell layout with resizable, collapsible panels.
6. Write the palettes, the `deriveTokens` and contrast functions and their tests, and the Appearance screen.
7. Bundle the fonts and their licence files.
8. Write the CI workflow and the e2e smoke test.
9. Run the manual test on Ubuntu 26.04 GNOME (Wayland).
