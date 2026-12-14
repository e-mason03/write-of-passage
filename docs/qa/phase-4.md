# Phase 4 manual test

The checks from [Phase 4 §8 and §9](../specs/phase-4-goals.md) that the unit, fixture and e2e tests can't make. Use the development profile from [phase-2.md](phase-2.md) and a throwaway library with at least two projects.

## Checklist

1. **Goals panel:** with no goals, the panel says "Set a weekly word goal to start a streak". Click "1,000 a week": a card "Words · this week · All projects" appears at "0 / 1,000". Type a paragraph: within about 3 seconds of the save the bar and numbers move, and the pace, words a day and (once met) "×1 wk" read sensibly. A met goal's bar turns the highlight colour.
2. **Goal editor:** "+ New goal" → Pages, month, 10, one project, Gross. The preview line says "So far this month: …" and "Counting from …" names the 1st. The card shows "x.x / 10 pages (n words)". Edit it to 20: past months in its chart keep 10.
3. **History chart:** click a card. Eight thin columns sit on one baseline with a dashed target over each; the current period is labelled and stronger. Hovering or tabbing to a column names its period, value and target. Check it in light and dark mode and in two palettes.
4. **Archive and delete:** archive a goal (it disappears; "Show archived goals (1)" shows it greyed), unarchive it, then delete it after the confirmation.
5. **Manual entries:** Add entry → "Adjust words…" 200 with "Take these words away" ticked and a note, and "Record a publication…" dated yesterday. Both change the cards. Settings → Goals → Entries lists them; deleting one undoes it.
6. **Large paste:** paste 6,000 words into a document. After the save the status bar offers "Don't count this paste"; clicking it takes them back off the goal, and the entry appears under Entries.
7. **Outside edits:** with the library open, add 100 words to a document in another editor: the goal counts them. Turn off "Count edits made in other apps…" in Settings → Goals: they drop out at once.
8. **Not writing:** duplicate a document, trash and restore it, and restore a document from a backup as a copy: no goal moves. "Restore this version" in Version history does count, as an edit.
9. **Week start:** change "Weeks start on" to Sunday: weekly cards and the chart's periods shift at once.
10. **Index deleted:** quit, delete `.wop/index.sqlite*`, relaunch. Every goal, archived goal, entry and number is as it was.
11. **Second copy:** with the app open, start a second copy with a different `XDG_CONFIG_HOME` pointing at the same library (`XDG_CONFIG_HOME=/tmp/wop2 write-of-passage`, then open the library): it says the library is already open in another window.
12. **Time zone:** write a few words, quit, and relaunch with `TZ=Pacific/Kiritimati` (or another zone where the date differs): today's words stay on the day they were written, and the writing streak still counts that day.
13. **Reminder:** in Settings → Goals, turn on the reminder and set its hour, minute and AM/PM to two minutes from now with a weekly goal behind pace. A desktop notification says how far behind the goal is, once. Set it again for later the same day: nothing more fires. With no goal behind and nothing written today, it nudges instead. Clicking the notification focuses the app (see Notes if it doesn't).
14. **Goal reached:** with a goal a few words short, type enough to meet it. A "Goal reached" message appears in the middle of the window naming the goal; typing carries on into the document. It closes after about 10 seconds, or at once with Close or Escape. Untick "Show this when I reach a goal" in it: the setting in Settings → Goals is off, and meeting another goal shows nothing.
15. **Streaks:** untick "Show streaks" in Settings → Goals: the writing streak line and the cards' "×n" go, and the threshold is greyed out. Tick it again: they come back.

## Results

Mark each step ✅, ❌ (with a note) or — (not run).

| Configuration | Session | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | 11 | 12 | 13 | 14 | 15 | Tester and date | Notes |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| Ubuntu 26.04 LTS, GNOME | Wayland | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | Ethan Mason, 2026-12-14; 10 and 12 by Claude, 2026-12-14 | 13: clicking the notification focused the app. Changes from this run: adjust words takes a number and a "Take these words away" checkbox; streaks can be hidden; a "Goal reached" message; the reminder time is picked by hour, minute and AM/PM (steps 5, 13–15). 10 and 12: release build, driven through the UI with WebDriver in a throwaway profile. 10: five goals (words, pages gross, publications, an archived goal, a target change), +250 and −40 word entries, a revoked entry, a publication, and writing with deletions in two projects, plus a second device's log with three months of history. After deleting `index.sqlite*`, the goals, entries, history and every number in the panel and Settings matched exactly; the rebuild finished within 50 ms of the first request. 12: relaunched with `TZ=Pacific/Kiritimati` (2026-12-15 there): Chicago's 510 words stayed on 2026-12-14, today read 0, and the 1-day streak held; 30 new words were dated 2026-12-15 and made it 2. Bug fixed: the log's `tz` label ignored `TZ` (it said America/Chicago next to a Kiritimati date). |
| Ubuntu 26.04 LTS, KDE Plasma | Wayland | — | — | — | — | — | — | — | — | — | — | — | — | — | — | — | | |
| Ubuntu 26.04 LTS, KDE Plasma | X11 | — | — | — | — | — | — | — | — | — | — | — | — | — | — | — | | |
| Fedora (current), GNOME | Wayland | — | — | — | — | — | — | — | — | — | — | — | — | — | — | — | | |
