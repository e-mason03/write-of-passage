# Phase 4 — Goals

**Goal:** the user can set writing goals and trust the numbers. Goals can count words, pages or publications, per week, month or year, across all projects or one project. Progress, streaks and history are computed correctly across period boundaries and time zones.

**Depends on:** Phase 1 (the save hook and word counting) and Phase 2 (the UI shell and tree). Publication counts come from Phase 5, but this phase also adds manually recorded publications, so the metric works before Phase 5 ships.
**Rough size:** about 2 weeks for one developer (estimate).
**Plan references:** §3.3, §4 (append-only logs for v2 sync).

---

## 1. Scope

**In scope**

- Recording writing activity, and the per-device event log.
- The `daily_stats` table, rebuilt from the logs.
- The goal model, stored as events in the per-device log.
- Goal evaluation: progress, pace, streaks and history.
- The Goals panel, the goal editor, and manual entries.
- The optional end-of-day reminder.

**Out of scope:** recording publications automatically (Phase 5 writes those events into the same log), sync (v2), and statistics beyond goals, such as heatmaps or per-document analytics. Those can come later.

## 2. Recording writing activity

### 2.1 Measuring words added and removed

The Phase 1 hook `on_document_saved(old_text, new_text)` runs on every real write (`written: true`). For external edits found by the watcher, `old_text` is the document's indexed text (`doc_text.body`, Phase 1 §7.4), read before the index is updated:

1. Split `old_text` and `new_text` into words with the shared word rule (Phase 1 §8).
2. Diff the two word sequences with the `similar` crate's Myers diff. `added` is the number of inserted words and `removed` the number of deleted words. A replaced word counts as one removed and one added.
3. If both are 0 (only formatting changed), record nothing.

Diffing word sequences, rather than subtracting totals, is what makes the **gross** mode (additions only) possible. Using text from consecutive saves keeps the diffs small, so they're cheap.

### 2.2 Which changes write events

**These write a `words` event:**

- **Saves from the editor** (`source: "editor"`).
- **Restoring a version in place:** "Restore this version" in the history panel (Phase 3 §2.4), and "Replace current" for a single document restored from a backup (Phase 3 §5). A restore counts as an edit: the word diff between the replaced text and the restored text is recorded with `source: "editor"`.
- **External edits:** changes picked up by the watcher are recorded with `source: "external"`. A setting, `goals.count_external_edits`, defaults to true. Turning it off excludes these events from all goals.

**These set a new baseline without writing an event:**

- Creating a document by **duplicating**, **importing** (Phase 7), **restoring as a new document or copy** (Phase 3 §2.4 and §5) or **restoring from Trash**.
- **Replacing a whole project or the whole library** from a backup (Phase 3 §5).
- **Opening** a file for the first time, including files created outside the app.
- **Opening a library:** edits made while it was closed. Its first scan sets the baseline, even when the watcher runs that scan first. Outside edits count only while the library is open.
- **Deleting** a document: no event. Its earlier writing still counts.

### 2.3 Event log (the source of truth)

Events are appended to `.wop/log/<device_id>.jsonl`, one JSON object per line, flushed with `fsync` at least every 30 seconds and on quit. Each device writes only its own file (plan §4).

```jsonc
{"v":1,"id":"5d2c…","type":"words","ts":"2026-11-27T22:41:07Z","date":"2026-11-27","tz":"America/Chicago",
 "doc":"7c1e…","project":"a19f…","added":143,"removed":12,"source":"editor"}

{"v":1,"id":"…","type":"manual_words","ts":"…","date":"2026-11-27","tz":"…","project":"a19f…",
 "delta":-200,"note":"Pasted research notes by mistake"}

{"v":1,"id":"…","type":"manual_publication","ts":"…","date":"…","tz":"…","project":"a19f…",
 "title":"On Walking","url":"https://…","note":"Published from my phone",
 "attempt_id":null}                                    // or the publish attempt it confirms (Phase 5 §8)

{"v":1,"id":"…","type":"goal_set","ts":"…","goal":{ … }}   // the goal's full definition (§3)
{"v":1,"id":"…","type":"goal_deleted","ts":"…","goal_id":"…"}
{"v":1,"id":"…","type":"revoke","ts":"…","event_id":"…"}   // §5, manual entries

{"v":1,"id":"…","type":"publication","ts":"…","date":"…", … }   // written by Phases 5 and 6
```

- **`id`:** every event carries a UUID v4 `id`, assigned when the line is appended. A batched event (below) gets one `id`. Revokes and the publish log refer to events by it.

- **`date`** is the local calendar date when the event happened, worked out from the system time zone at that moment. Goals use `date`, never `ts`. A paragraph written late on Tuesday in Chicago stays on Tuesday after the user travels to Berlin.
- **`project`** is the document's project **at the time of writing**. Moving a document to another project later doesn't move its past words. This keeps history stable, and the goal editor says so.
- **Batching:** events for the same document are combined in memory for up to 60 seconds before being appended, so autosave every 2 seconds doesn't produce thousands of lines. Combined events add their `added` and `removed` values and keep the latest `ts`, but never across a local midnight.
- **Corruption:** a corrupt line (for example from a crash mid-write) is skipped with a warning. The rest of the file is still read.

### 2.4 `daily_stats` (a cache)

```sql
CREATE TABLE daily_stats (
  date TEXT NOT NULL,             -- local YYYY-MM-DD
  project_id TEXT NOT NULL,
  doc_id TEXT NOT NULL DEFAULT '', -- '' for manual entries (NULL would defeat the primary key)
  source TEXT NOT NULL,           -- editor | external | manual
  added INTEGER NOT NULL,
  removed INTEGER NOT NULL,
  PRIMARY KEY (date, project_id, doc_id, source)
);
CREATE TABLE publications (
  id TEXT PRIMARY KEY, date TEXT NOT NULL, ts TEXT NOT NULL, project_id TEXT NOT NULL,
  kind TEXT NOT NULL,             -- manual | target
  target_id TEXT, title TEXT, url TEXT
);
CREATE TABLE goals (
  id TEXT PRIMARY KEY, definition TEXT NOT NULL,   -- JSON, §3
  set_ts TEXT NOT NULL, set_device TEXT NOT NULL, deleted INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE log_cursor (device_id TEXT PRIMARY KEY, byte_offset INTEGER NOT NULL);
```

- New log lines are applied as they're appended. `log_cursor` tracks how far each device's log has been read.
- An index rebuild (Phase 1 §7.5) replays all log files from the start. Five years of daily 2-hour sessions, with events combined per minute (§2.3), is about 250,000 lines, replayed in under 2 seconds.
- A `manual_words` event with a negative delta is stored as `removed`, and a positive one as `added`. The exception is an uncounted paste (`"paste": true`, §7): its negative delta is stored as negative `added`, so it also comes off gross goals and the writing streak.

## 3. Goal model

Goals are defined by events in the per-device log (§2.3), so two devices never write to the same file (plan §4). There's no separate goals file.

- Creating, editing or archiving a goal appends a `goal_set` event holding the goal's full definition. Deleting it appends `goal_deleted`.
- On replay, the `goal_set` with the latest `ts` for each goal id wins, with ties broken by device id. A `goal_deleted` removes the goal for good.
- The current goals are cached in the `goals` table (§2.4) and rebuilt with it.

A goal definition:

```jsonc
{
  "id": "uuid",
  "metric": "words",              // words | pages | publications
  "period": "week",               // week | month | year
  "target": 2000,
  "scope": { "kind": "project", "project_id": "a19f…" },   // or { "kind": "all" }
  "count_mode": "net",            // net | gross; ignored for publications
  "target_changes": [],           // [{ "from_date": "2026-12-07", "target": 2500 }], see §4.3
  "created": "2026-11-27T22:00:00Z",
  "archived": null                // timestamp once archived
}
```

New settings in `settings.json`, under `goals`:

| Setting | Default | Notes |
|---|---|---|
| `week_start` | `"monday"` | Any weekday |
| `default_count_mode` | `"net"` | |
| `count_external_edits` | true | |
| `count_drafts` | false | Whether a successful publish with a draft status counts as a publication (Phase 5 §8). Changing it replays the log (§2.4). Manual entries and "Mark as published" always count. |
| `reminder` | `{ "enabled": false, "time": "20:00" }` | |
| `daily_streak_threshold` | 1 | Words needed for a day to count toward the writing streak |

## 4. Evaluation

### 4.1 Periods

- **Week:** from the most recent `week_start` day up to the day before the next one.
- **Month and year:** calendar months and years.
- Every period is a **closed range of local dates** `[start, end]`. Computing periods on plain dates avoids DST and time-zone problems, because events already carry their local `date`. Use the `chrono` `NaiveDate` type for all period maths.

### 4.2 Metrics

For a goal with scope S and period P:

- **Words:**
  - In net mode, `Σ(added − removed)` over `daily_stats` rows in P and S.
  - In gross mode, `Σ added` over the same rows.
  - `source = 'external'` rows are left out if `count_external_edits` is false.
- **Pages:** `words ÷ editor.words_per_page` (Phase 2 §2.5), using that goal's own net or gross word count. Shown to one decimal place. Progress is compared with the target as a decimal, not rounded.
- **Publications:** count the `publications` rows in P and S.
- **Scope "all":** includes every project, including projects deleted since. Words written in a project that no longer exists still count toward library-wide goals.
- **Negative net totals:** the stored value is kept, but the progress bar stops at 0. The text shows something like "−120 words".

### 4.3 Values derived from each goal

| Value | Definition |
|---|---|
| `progress` | The metric value for the current period |
| `remaining` | `max(0, target − progress)` |
| `expected_now` | `target × (days elapsed including today ÷ days in period)` |
| `pace` | `ahead` if progress ≥ expected_now, `on_track` if within 10% below it, `behind` otherwise |
| `per_day_needed` | `remaining ÷ days left including today` (words and pages only) |
| `streak` | The number of consecutive **completed** periods, counting back from the most recent finished one, where progress ≥ target. The current period adds 1 once it reaches its target. |
| `history` | Progress for each of the last 8 periods, with the target for each |

- **A goal created partway through a period** counts the whole period, including writing done before it was created. The editor shows "Counting from Monday, 23 Nov".
- **Changing a target** applies to the current and future periods. Past periods in `history` are judged against the target in force at the time, so each goal also keeps a list of `target_changes: [{ from_date, target }]`.

**The writing streak** is separate from goal streaks and appears at the top of the panel. It's the number of consecutive local days with at least `daily_streak_threshold` words added, in gross terms, across all projects. Today counts once the threshold is reached. Missing today doesn't break the streak until the day ends.

### 4.4 Where evaluation runs

- The backend command `goals_status(now_local_date)` returns everything the panel needs in one call, as a single SQL aggregate per goal.
- The backend emits `goals://changed` after new events are applied. The panel refreshes, throttled to at most once every 2 seconds.

## 5. Goals panel UI

```
┌ Goals ─────────────────────────────┐
│ 🔥 12-day writing streak            │
│                                     │
│ Words · this week · Essays          │
│ ███████████░░░░░░  1,430 / 2,000    │
│ On track · 190/day to go · ×3 wks   │
│                                     │
│ Publications · this month · All     │
│ ██████░░░░░░░░░░░  1 / 4   Behind   │
│                                     │
│ [+ New goal]        [Add entry ▾]   │
└─────────────────────────────────────┘
```

- **Goal card:**
  - The metric, period and scope, then a progress bar. The fill is `--wop-fill`; it turns `--wop-highlight` once the goal is met.
  - The numbers, the pace label, the amount needed per day, and the streak ("×3 wks").
  - Clicking a card expands it into a history chart: 8 bars for the last 8 periods, a dashed target line, and the current period highlighted. It's drawn as inline SVG with theme tokens, with no chart library.
  - The card menu has Edit, Archive and Delete.
  - Delete asks for confirmation. Archived goals are hidden but can be shown.
- **Goal editor (dialog):**
  - Fields: metric, period, target and scope (All, or a project picker).
  - Net/gross for words and pages, with a help tip: "Net: deleting words lowers your count. Gross: only new words count."
  - A preview line: "So far this week: 1,430 words".
- **Add entry menu:**
  - "Adjust words…" with a ± number, project and note. This becomes a `manual_words` event.
  - "Record a publication…" with a title, URL, project and date (today or earlier). This becomes a `manual_publication` event.
  - Manual entries appear in an "Entries" list under Settings → Goals, where they can be deleted. Deleting one appends a tombstone event `{ "type": "revoke", "event_id": … }`, so the log stays append-only. Every event carries an `id`.
- **Pages scope:** the plan describes pages as derived from words, so a page goal shows both values, for example "6.2 / 10 pages (1,550 words)".
- **Empty state:** "Set a weekly word goal to start a streak", with one-click presets (500 / 1,000 / 2,000 words per week).

## 6. End-of-day reminder

- **When it fires:** at `reminder.time` local time, while the app is running, if either no words have been added today, or any active weekly goal for words or pages is `behind`.
- **How:** a desktop notification through `tauri-plugin-notification`, which works on GNOME and KDE through the freedesktop notification spec. For example: "You're 400 words behind your weekly goal for Essays." Clicking it focuses the app.
- **Limits:** at most one reminder a day. The settings screen says that reminders only fire while the app is open; there's no closed-app reminder in v1.

## 7. Edge cases

| Case | Behaviour |
|---|---|
| Clock or time zone changes during a session | `date` is recomputed for each event at the moment it's recorded, and batching never crosses a midnight (§2.3) |
| User sets the system clock back | Events keep their recorded dates. Periods are computed from today's local date, so "this week" follows the clock. |
| A huge paste (e.g. 20,000 words) | It counts. If one save adds more than 5,000 words, a non-blocking toast offers "Don't count this paste": a `manual_words` entry for the negative amount, with `"paste": true`, dated the day of the paste. It takes the words off net and gross goals and the writing streak. |
| A document moved between projects | Past words stay with the old project; new words go to the new one (§2.3) |
| A project deleted, then restored from Trash | Same project id, so its history reappears |
| Two app instances writing to the same library | Prevented: while a library is open, the app holds an exclusive `flock` on `.wop/app.lock`, and a second instance opening the same library is refused with a message. `tauri-plugin-single-instance` still focuses the running window when the app is launched again normally. Headless backups don't take this lock (Phase 3 §6). |
| Log file deleted by the user | Stats and goals rebuild without it, so goals defined only in that file are lost. Backups keep copies of the log. |

## 8. Testing

- **Property-based tests over periods:** for random dates and every `week_start`, check that every date belongs to exactly one week, month and year period, that periods tile with no gaps, and that the expected number of days in each is right, including leap years.
- **Fixture tests:** hand-written event logs with expected `goals_status` outputs, covering:
  - net versus gross;
  - external edits on and off;
  - goals created mid-period;
  - target changes;
  - streaks across a missed period;
  - negative net totals;
  - deleted projects under scope "all";
  - manual entries and revokes;
  - goal edits, archives and deletes replayed from the log, including two `goal_set` events for one goal.
- **Time-zone tests:** events recorded with `TZ=America/Chicago`, then evaluated with `TZ=Europe/Berlin`, stay on their original dates. A midnight that falls inside the 60-second batching window splits the batch.
- **Word diff tests:** typical edits (insert, delete, replace, moving a paragraph, which counts as removed plus added) give the expected `added` and `removed` values.
- **Performance:** `goals_status` with 10 goals over 5 years of synthetic data returns in under 20 ms.
- **End-to-end:** create a goal, type 50 words, and the progress shows +50 within 3 seconds. Restart, and the progress persists.

## 9. Acceptance criteria

- [ ] All metrics (words, pages, publications) × all periods (week, month, year) × both scopes give correct values on the fixture suite.
- [ ] The boundary and time-zone tests pass, and the period property tests pass over 100,000 cases.
- [ ] Duplicating, importing, restoring as a copy and restoring from Trash don't count as writing. Restoring a version in place does. External edits follow the setting.
- [ ] Deleting `.wop/index.sqlite` and restarting gives identical goals and goal results (rebuilt from the logs).
- [ ] Manual word adjustments and manual publications work, and can be revoked.
- [ ] The reminder fires once a day under the stated conditions on GNOME and KDE.

## 10. Tasks

1. Word-diff hook and event batching.
2. Per-device JSONL log: writer, reader and cursor.
3. `daily_stats` and `publications` tables, plus replay and rebuild.
4. Goal events, model, replay and target-change history.
5. Period maths and the `goals_status` evaluation.
6. Goals panel cards and history chart.
7. Goal editor dialog and empty state.
8. Manual entries and revokes.
9. Large-paste toast.
10. Reminder notification.
11. Test suites (properties, fixtures, time zones, performance).
