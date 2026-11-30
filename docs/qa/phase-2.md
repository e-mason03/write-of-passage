# Phase 2 manual test

The manual check from [Phase 2 §6](../specs/phase-2-editor-and-projects.md): the Phase 0 checklist again, plus what the e2e tests can't see. Run it on a real desktop session, not under Xvfb, with a throwaway profile:

```sh
export XDG_CONFIG_HOME="$PWD/.dev/config" XDG_DATA_HOME="$PWD/.dev/data" XDG_STATE_HOME="$PWD/.dev/state"
pnpm tauri build
```

Install the package from `src-tauri/target/release/bundle/` (or run the AppImage) and launch it from a terminal with those variables set. Create the test library inside `.dev/` with "Choose a folder…".

## Checklist

1. **Phase 0, steps 1–7** ([phase-0.md](phase-0.md)). Step 4 is the open question for KDE and X11. For step 6, open a document and switch it through all four fonts in the document settings (⚙), at 100% and with fractional scaling where the desktop offers it.
2. **Formatting by mouse:** select text and use the bubble for Bold, Italic, each size, Link and Note. Use the block dropdown for each style. Headings and Quote are greyed out inside a list.
3. **Tooltips and links:** hovering a footnote number shows its text, and so does selecting it with the arrow keys. Hovering a link shows its URL after half a second. Ctrl+click opens the system browser, and a plain click only places the cursor.
4. **Paste:** copy a page with headings, lists, links, a table and an image from a web browser, and a document with lists from LibreOffice Writer, then paste each. Only supported formatting stays; lists deeper than 4 levels come in at level 4. Ctrl+Shift+V pastes plain text.
5. **Input methods:** with IBus (GNOME) or Fcitx5 (KDE), type accented letters (dead keys or compose), and Chinese or Japanese text. Nothing is doubled or lost, and the word count follows.
6. **Focus mode:** Ctrl+Shift+Enter hides both panels and the bars. Other paragraphs dim (if that's on in Settings → Editor), and typewriter scrolling keeps the line centred when turned on. Esc leaves.
7. **Zoom:** Ctrl+=, Ctrl+- and Ctrl+0 scale the document only, and the file doesn't change.
8. **Drag-and-drop with a real mouse:** reorder within a folder, move into another folder, and hover over a closed folder until it opens. With Sort by Name, reordering is refused but moving into another folder works.
9. **Headings:** in Settings → Headings, change each level and turn on numbering; the sample and open documents follow. From a project's context menu, "Use for this project only" affects only that project.
10. **Quitting:** type, then quit straight away with the window's close button. On relaunch, the words are there.
11. **End to end:** write and organize a 10,000-word project in 3 folders using only the app (acceptance criteria). Log anything that gets in the way.

## Results

Mark each step ✅, ❌ (with a note) or — (not run).

| Configuration | Session | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | 11 | Tester and date | Notes |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| Ubuntu 26.04 LTS, GNOME | Wayland | — | — | — | — | — | — | — | — | — | — | — | | |
| Ubuntu 26.04 LTS, KDE Plasma | Wayland | — | — | — | — | — | — | — | — | — | — | — | | Carried over from Phase 0 |
| Ubuntu 26.04 LTS, KDE Plasma | X11 | — | — | — | — | — | — | — | — | — | — | — | | Carried over from Phase 0 |
| Fedora (current), GNOME | Wayland | — | — | — | — | — | — | — | — | — | — | — | | Carried over from Phase 0 |
| Fedora (current), KDE Plasma | Wayland | — | — | — | — | — | — | — | — | — | — | — | | Carried over from Phase 0 |
