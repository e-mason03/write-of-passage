# Write of Passage

A local-first desktop writing app, built to replace Google Docs for personal writing. Write and store documents, track writing goals, and publish your work to blog platforms.

- **Your files stay yours.** Every document is a plain Markdown file in a folder you choose, readable in any editor.
- **Minimal by design.** A few fonts and sizes, headings, bold and italic, quotes, footnotes, links and lists. Nothing else.
- **Goals.** Words, pages or publications per week, month or year, across all projects or one.
- **Publishing.** Preview, then publish to WordPress, Ghost, Micropub, your own API endpoint, Substack (copy and paste) or Instagram (as image cards).
- **Never lose words.** Crash-safe autosave, version history and scheduled backups to a drive you choose.
- **Works offline.** The network is only used when you publish, or to check for updates if you turn that on.

> **Status: in planning.** There's no release yet, and the code described below is being built phase by phase. See the [project plan](docs/PLAN.md) and the [phase specs](docs/specs/). Version 1.0 will support **Linux only** (Ubuntu LTS and Fedora, on GNOME and KDE). macOS and Windows are planned for v2.

---

## Quickstart (for users)

> These steps apply once the first release is published on the [Releases page](../../releases).

1. **Download** one file from the latest release:

   | Your system | File |
   |---|---|
   | Ubuntu | `write-of-passage_<version>_amd64.deb` |
   | Fedora | `write-of-passage-<version>.x86_64.rpm` |
   | Other recent Linux | `write-of-passage_<version>_amd64.AppImage` |

   The AppImage is built on Ubuntu 26.04, so it needs a distribution with libraries at least that new.

2. **Install it:**

   ```sh
   # Ubuntu
   sudo apt install ./write-of-passage_*_amd64.deb

   # Fedora
   sudo dnf install ./write-of-passage-*.x86_64.rpm

   # AppImage (no install needed)
   chmod +x write-of-passage_*_amd64.AppImage
   ./write-of-passage_*_amd64.AppImage
   ```

3. **Launch** "Write of Passage" from your app menu.
4. **Follow the setup screens:** choose where your library lives (by default `~/WriteOfPassage`), pick a theme, and **choose a backup location**, ideally an external drive or a synced folder.
5. **Start writing.** To bring in your Google Docs, use **File → Import…** with a `.docx` download or a Google Takeout archive.

Optional: check your download against the `SHA256SUMS` file in the release with `sha256sum -c SHA256SUMS --ignore-missing`.

The app never deletes your library, settings or backups when you uninstall it.

---

## Building from source

### Requirements

- **Linux:** Ubuntu 26.04 LTS or the current Fedora release. Other distributions will probably work but aren't tested.
- **Rust:** the stable toolchain, installed with [rustup](https://rustup.rs).
- **Node.js:** the current LTS release, with **pnpm** (enable it with `corepack enable`).
- **System libraries for Tauri 2:**

  ```sh
  # Ubuntu
  sudo apt update
  sudo apt install build-essential curl wget file libssl-dev libxdo-dev \
    libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev

  # Fedora
  sudo dnf install webkit2gtk4.1-devel openssl-devel curl wget file \
    libappindicator-gtk3-devel librsvg2-devel libxdo-devel
  sudo dnf group install c-development
  ```

  These names were checked against Ubuntu 26.04 LTS and Fedora 45 in November 2026. If they've changed since, the [Tauri prerequisites page](https://v2.tauri.app/start/prerequisites/) has the current list.

### Build

```sh
git clone https://github.com/e-mason03/write-of-passage.git
cd write-of-passage
pnpm install
pnpm tauri build
```

The packages are written to `src-tauri/target/release/bundle/` (`appimage/`, `deb/` and `rpm/`). Local builds aren't signed; official releases are signed in CI.

---

## Development

### Run the app

```sh
pnpm install
pnpm tauri dev        # starts Vite and the Tauri app, with hot reload for the UI
```

### Keep your real writing out of development

By default, the app uses your real settings in `~/.config/write-of-passage/`. To use a separate, throwaway profile while developing, point the standard XDG folders at `.dev/` in the repository. That folder is in `.gitignore`.

```sh
XDG_CONFIG_HOME="$PWD/.dev/config" \
XDG_DATA_HOME="$PWD/.dev/data" \
XDG_STATE_HOME="$PWD/.dev/state" \
pnpm tauri dev
```

On first run, create the test library inside `.dev/` too (for example `.dev/library`).

In a development profile the closed-app backup timer can't be turned on, because systemd only reads units from your real `~/.config/systemd/user/`.

> **⚠ Don't commit your writing.** This repository is public. `.gitignore` ignores `.dev/`, `WriteOfPassage/`, `library/` and `test-library*/` at the top level, and `.wop/` folders and backup folders anywhere. A library folder created anywhere else inside the repository **will still have its `.md` files picked up by git**. Keep real writing outside the repository (the default `~/WriteOfPassage` is fine), and check `git status` before every commit for `.md` files or `.wop/` folders you didn't mean to add.

**Credentials:** publishing credentials are stored in your **system keyring** (GNOME Keyring or KWallet), even in a development profile. Use test accounts and test sites only, never your real ones.

### Common tasks

| Command | What it does |
|---|---|
| `pnpm lint` | ESLint, Prettier check, `cargo fmt --check` and `cargo clippy` (`pnpm lint:web` or `pnpm lint:rust` for one half) |
| `pnpm format` | Format all TypeScript and Rust code |
| `pnpm test` | Frontend unit tests (Vitest) and backend tests (`cargo test`) (`pnpm test:web` or `pnpm test:rust` for one half) |
| `pnpm test:e2e` | End-to-end tests with WebdriverIO and `tauri-driver` (see below) |
| `pnpm test:budget` | Checks that rebuilding the index of 2,000 documents takes under 3 seconds (release build) |
| `pnpm tauri build` | Build release packages |

### Storage tests

The Markdown round-trip tests live in `src-tauri/tests/`, with fixtures in `tests/fixtures/`:

- **Golden files** (`tests/fixtures/markdown/*/`): each `input.md` must serialize to `expected.md`. After an intended format change, run `UPDATE_GOLDEN=1 cargo test --test storage_golden` in `src-tauri/` and review every changed `expected.md` before committing.
- **Properties:** `storage_properties` checks 10,000 generated documents by default. Set `PROPTEST_CASES` for more; the weekly workflow runs 1,000,000.
- **Fuzzing:** `cargo +nightly fuzz run parse` in `src-tauri/` (needs `cargo install cargo-fuzz`). The weekly workflow runs it for 10 minutes.
- **TypeScript bindings:** `src/storage/ast.ts` is generated from the Rust AST. After changing `ast.rs`, run `UPDATE_BINDINGS=1 cargo test bindings` in `src-tauri/`.

### End-to-end tests

```sh
cargo install tauri-driver --locked
sudo apt install webkitgtk-webdriver         # Ubuntu
sudo dnf install webkitgtk6.0                # Fedora (see the note below)
pnpm test:e2e
```

`pnpm test:e2e` builds a debug binary first and runs it with a throwaway profile in a temporary folder, so your real settings and library are never touched. To run them without a visible window, use `xvfb-run -a pnpm test:e2e`. To test an installed package instead, set `WOP_E2E_APP=/usr/bin/write-of-passage`.

On Fedora, `WebKitWebDriver` only ships in `webkitgtk6.0`, which is built for a newer WebKitGTK API than the 4.1 one the app uses. Whether that driver can control the app is still being checked; see `SCRATCH-PAD.md`.

### Integration tests with real services

The publishing tests run against local Docker containers (WordPress, Ghost and MinIO). Optional tests against real accounts read their credentials from `.env.local`. To set them up, copy `.env.example` to `.env.local` and fill it in. These files are added with the Phase 5 and 6 tests. **`.env*` files are ignored by git; never commit credentials.** CI uses repository secrets.

### Project layout

```
src/            React + TypeScript UI (editor, panels, export)
src-tauri/      Rust backend (storage, backups, stats, publishing)
tests/          end-to-end tests and shared fixtures
docs/           plan and per-phase specs
```

The [plan](docs/PLAN.md) explains the architecture, and each [phase spec](docs/specs/) has detailed designs, test plans and acceptance criteria.

---

## Contributing

Issues and pull requests are welcome. Before opening a pull request:

1. Run `pnpm lint` and `pnpm test`.
2. Check that your change follows the relevant phase spec, or update the spec in the same pull request.
3. Make sure no credentials, personal writing or log files are included. `.gitignore` covers the usual ones, but check `git status` before committing.

## Security

Please **don't open a public issue** for security problems. See [SECURITY.md](SECURITY.md) for how to report them privately.

## License

[MIT](LICENSE)
