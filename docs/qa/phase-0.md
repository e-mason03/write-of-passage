# Phase 0 manual test

The manual check from [Phase 0 §9](../specs/phase-0-foundations.md). Run it on a real desktop session, not under Xvfb. Use a throwaway profile so your real settings aren't touched:

```sh
export XDG_CONFIG_HOME="$PWD/.dev/config" XDG_DATA_HOME="$PWD/.dev/data" XDG_STATE_HOME="$PWD/.dev/state"
pnpm tauri build
```

Then install the package from `src-tauri/target/release/bundle/` (or run the AppImage) and launch it from a terminal with those variables set.

## Checklist

1. Install the native package, launch it from the app menu, and check that the icon and name are right.
2. Launch the AppImage too.
3. Create a library, quit, and relaunch. The library reopens.
4. Switch the desktop between dark and light while the app is set to "Match system". The app follows within a second. (This is the open question for KDE and X11 in `SCRATCH-PAD.md`.)
5. Resize and collapse the panels, quit, and relaunch. The layout is restored.
6. Check that text renders crisply with each of the four bundled fonts, including with fractional scaling at 125% or 150% where the desktop offers it.

## Results

Mark each step ✅, ❌ (with a note) or — (not run).

| Configuration | Session | 1 | 2 | 3 | 4 | 5 | 6 | Tester and date | Notes |
|---|---|---|---|---|---|---|---|---|---|
| Ubuntu 26.04 LTS, GNOME | Wayland | | | | | | | | |
| Ubuntu 26.04 LTS, GNOME | X11 | | | | | | | | |
| Ubuntu 26.04 LTS, KDE Plasma | Wayland | | | | | | | | |
| Ubuntu 26.04 LTS, KDE Plasma | X11 | | | | | | | | |
| Fedora (current), GNOME | Wayland | — | — | — | — | — | — | | Not run yet (Ubuntu first) |
| Fedora (current), KDE Plasma | Wayland | — | — | — | — | — | — | | Not run yet (Ubuntu first) |

## Known issues from automated runs

- The `.deb` installs its desktop file as `Write of Passage.desktop`, and the bundles are named `Write of Passage_<version>_amd64.deb` and so on. Phase 7 wants `io.github.e-mason03.WriteOfPassage.desktop` and the README's lowercase file names.
- WebKitWebDriver screenshots return a stale frame under Xvfb, so the e2e suite checks the DOM, not pictures.
