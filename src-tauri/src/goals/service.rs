//! Goals for an open library: records writing, appends events to this
//! device's log, keeps the cache current and evaluates goals (Phase 4 spec).

use super::batch::{Batcher, Change, Pending, Stamp};
use super::diff::word_diff;
use super::eval::{self, Extra, Rules, Status};
use super::event::{Body, CountMode, Event, Goal, Metric, Scope, Source, VERSION};
use super::periods::Period;
use super::{log, reminder, stats};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::storage::hooks::Activity;
use chrono::{NaiveDate, NaiveDateTime, NaiveTime};
use rusqlite::{Connection, OptionalExtension};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

/// A save adding more than this offers "Don't count this paste" (spec §7).
pub const LARGE_PASTE: u32 = 5000;
const TICK: Duration = Duration::from_secs(2);
const SYNC_EVERY: Duration = Duration::from_secs(30);
const REMINDER_FIRED: &str = "goals_reminder_fired";

#[derive(Debug, Clone, PartialEq)]
pub enum Notice {
    Changed,
    LargePaste {
        project_id: String,
        added: u32,
        date: NaiveDate,
    },
    Reminder(String),
}

impl Notice {
    pub fn name(&self) -> &'static str {
        match self {
            Notice::Changed => "goals://changed",
            Notice::LargePaste { .. } => "goals://large-paste",
            Notice::Reminder(_) => "goals://reminder",
        }
    }

    pub fn payload(&self) -> serde_json::Value {
        match self {
            Notice::Changed => serde_json::json!({}),
            Notice::LargePaste {
                project_id,
                added,
                date,
            } => serde_json::json!({
                "project_id": project_id,
                "added": added,
                "date": date.to_string(),
            }),
            Notice::Reminder(text) => serde_json::json!({ "text": text }),
        }
    }
}

pub type Notify = Arc<dyn Fn(Notice) + Send + Sync>;
pub type Names = Arc<dyn Fn() -> HashMap<String, String> + Send + Sync>;

/// A goal from the editor: no id for a new one.
#[derive(Debug, Clone, Deserialize)]
pub struct GoalInput {
    pub id: Option<String>,
    pub metric: Metric,
    pub period: Period,
    pub target: f64,
    pub scope: Scope,
    pub count_mode: Option<CountMode>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReminderRule {
    pub enabled: bool,
    pub at: NaiveTime,
}

struct Reminder {
    rule: ReminderRule,
    last_check: NaiveDateTime,
}

pub struct Goals {
    root: PathBuf,
    device: String,
    db: Mutex<Connection>,
    writer: Mutex<log::Writer>,
    batch: Mutex<Batcher>,
    rules: Mutex<Rules>,
    reminder: Mutex<Reminder>,
    names: Mutex<Option<Names>>,
    last_sync: Mutex<Instant>,
    notify: Notify,
}

fn internal() -> AppError {
    AppError::new(ErrorCode::Internal, "Internal state is unavailable.")
}

fn lock<T>(m: &Mutex<T>) -> AppResult<MutexGuard<'_, T>> {
    m.lock().map_err(|_| internal())
}

fn invalid(message: &str) -> AppError {
    AppError::new(ErrorCode::GoalInvalid, message)
}

impl Goals {
    /// Opens goals for a library whose index is already open. Call
    /// `catch_up` (in the background) to read what the logs gained.
    pub fn open(root: &Path, device: &str, rules: Rules, notify: Notify) -> AppResult<Arc<Goals>> {
        let db = crate::storage::index::connect_existing(root)?;
        db.busy_timeout(Duration::from_secs(5))?;
        let writer = log::Writer::open(&log::path(root, device))?;
        Ok(Arc::new(Goals {
            root: root.to_path_buf(),
            device: device.to_string(),
            db: Mutex::new(db),
            writer: Mutex::new(writer),
            batch: Mutex::new(Batcher::default()),
            rules: Mutex::new(rules),
            reminder: Mutex::new(Reminder {
                rule: ReminderRule {
                    enabled: false,
                    at: NaiveTime::from_hms_opt(20, 0, 0).expect("valid time"),
                },
                last_check: chrono::Local::now().naive_local(),
            }),
            names: Mutex::new(None),
            last_sync: Mutex::new(Instant::now()),
            notify,
        }))
    }

    /// Ticks every 2 seconds until the last other handle is dropped.
    pub fn start_ticker(self: &Arc<Self>) {
        let weak: Weak<Goals> = Arc::downgrade(self);
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(TICK);
                let Some(goals) = weak.upgrade() else { break };
                if let Err(e) = goals.tick(Instant::now()) {
                    tracing::warn!(error = %e, "goal bookkeeping failed");
                }
            }
        });
    }

    /// Settings are saved for many reasons; the panel only hears of changes to these.
    pub fn set_rules(&self, rules: Rules) {
        let changed = match self.rules.lock() {
            Ok(mut r) if *r != rules => {
                *r = rules;
                true
            }
            _ => false,
        };
        if changed {
            (self.notify)(Notice::Changed);
        }
    }

    pub fn set_reminder(&self, rule: ReminderRule) {
        if let Ok(mut r) = self.reminder.lock() {
            r.rule = rule;
        }
    }

    /// Project names for the reminder's text.
    pub fn set_names(&self, names: Names) {
        if let Ok(mut n) = self.names.lock() {
            *n = Some(names);
        }
    }

    pub fn catch_up(&self) -> AppResult<stats::CaughtUp> {
        let out = stats::catch_up(&mut *lock(&self.db)?, &self.root)?;
        if out.corrupt > 0 {
            tracing::warn!(
                lines = out.corrupt,
                "goal log lines were damaged and skipped"
            );
        }
        if out.applied > 0 || out.rebuilt {
            (self.notify)(Notice::Changed);
        }
        Ok(out)
    }

    pub fn rebuild(&self) -> AppResult<()> {
        stats::rebuild(&mut *lock(&self.db)?, &self.root)?;
        (self.notify)(Notice::Changed);
        Ok(())
    }

    /// The activity sink: words added and removed by one write (spec §2.1).
    pub fn record(&self, a: &Activity) {
        let d = word_diff(a.old_text, a.new_text);
        if d.is_empty() {
            return;
        }
        let change = Change {
            doc: a.doc_id.to_string(),
            project: a.project_id.to_string(),
            added: d.added,
            removed: d.removed,
            source: a.source,
        };
        let stamp = Stamp::now();
        let date = stamp.date;
        if let Err(e) = self.record_change(change, stamp, Instant::now()) {
            tracing::warn!(error = %e, "couldn't record writing for goals");
        }
        if a.source == Source::Editor && d.added > LARGE_PASTE {
            (self.notify)(Notice::LargePaste {
                project_id: a.project_id.to_string(),
                added: d.added,
                date,
            });
        }
    }

    pub fn record_change(&self, change: Change, stamp: Stamp, now: Instant) -> AppResult<()> {
        {
            let mut batch = lock(&self.batch)?;
            if let Some(p) = batch.add(change, stamp, now) {
                self.write_words(&mut batch, vec![p])?;
            }
        }
        (self.notify)(Notice::Changed);
        Ok(())
    }

    /// Appends batches and brings the cache up to date. The caller holds the
    /// batch lock throughout, so a status read finds each batch in exactly one
    /// place. Batches that couldn't be appended go back to be tried again.
    fn write_words(&self, batch: &mut Batcher, batches: Vec<Pending>) -> AppResult<()> {
        if batches.is_empty() {
            return Ok(());
        }
        let mut written = 0;
        let appended = (|| -> AppResult<()> {
            let mut w = lock(&self.writer)?;
            for p in &batches {
                // Only for the library a test names: tests run side by side.
                #[cfg(feature = "failpoints")]
                if fail::eval("goals::append-words", |arg| {
                    arg == Some(self.root.display().to_string())
                }) == Some(true)
                {
                    return Err(internal());
                }
                w.append(&Event {
                    v: VERSION,
                    id: uuid::Uuid::new_v4().to_string(),
                    ts: p.stamp.ts_string(),
                    body: p.body(),
                })?;
                written += 1;
            }
            Ok(())
        })();
        if let Err(e) = appended {
            batch.put_back(batches.into_iter().skip(written).collect());
            return Err(e);
        }
        self.catch_up()?;
        Ok(())
    }

    /// Writes batches a minute old, syncs the log every 30 seconds, and
    /// checks the reminder.
    pub fn tick(&self, now: Instant) -> AppResult<()> {
        {
            let mut batch = lock(&self.batch)?;
            let due = batch.due(now);
            fail::fail_point!("goals::batch-taken");
            self.write_words(&mut batch, due)?;
        }
        {
            let mut last = lock(&self.last_sync)?;
            if now.saturating_duration_since(*last) >= SYNC_EVERY {
                lock(&self.writer)?.sync()?;
                *last = now;
            }
        }
        self.check_reminder(chrono::Local::now().naive_local())
    }

    /// Writes everything waiting and syncs the log (on quit, or closing the library).
    pub fn flush(&self) -> AppResult<()> {
        {
            let mut batch = lock(&self.batch)?;
            let all = batch.drain();
            self.write_words(&mut batch, all)?;
        }
        lock(&self.writer)?.sync()?;
        Ok(())
    }

    fn check_reminder(&self, now: NaiveDateTime) -> AppResult<()> {
        let (rule, prev) = {
            let mut r = lock(&self.reminder)?;
            let prev = std::mem::replace(&mut r.last_check, now);
            (r.rule, prev)
        };
        if !rule.enabled {
            return Ok(());
        }
        let fired_on: Option<NaiveDate> = lock(&self.db)?
            .query_row(
                "SELECT value FROM meta WHERE key = ?1",
                [REMINDER_FIRED],
                |r| r.get::<_, String>(0),
            )
            .optional()?
            .and_then(|d| d.parse().ok());
        if !reminder::due(prev, now, rule.at, fired_on) {
            return Ok(());
        }
        lock(&self.db)?.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [REMINDER_FIRED, &now.date().to_string()],
        )?;
        let status = self.status(now.date())?;
        let names = lock(&self.names)?.clone();
        let names = names.map(|n| n()).unwrap_or_default();
        if let Some(text) = reminder::message(&status, &names) {
            (self.notify)(Notice::Reminder(text));
        }
        Ok(())
    }

    /// What's waiting to be written. Read it under the same batch lock as the
    /// cache, so a batch being written isn't counted twice or missed.
    fn extra(batch: &Batcher) -> Vec<Extra> {
        batch
            .pending()
            .map(|p| Extra {
                date: p.stamp.date,
                project: p.change.project.clone(),
                external: p.change.source == Source::External,
                added: i64::from(p.change.added),
                removed: i64::from(p.change.removed),
            })
            .collect()
    }

    fn rules(&self) -> AppResult<Rules> {
        Ok(lock(&self.rules)?.clone())
    }

    /// Everything the Goals panel shows (spec §4.4).
    pub fn status(&self, today: NaiveDate) -> AppResult<Status> {
        let batch = lock(&self.batch)?;
        let extra = Self::extra(&batch);
        fail::fail_point!("goals::status-read-batch");
        let rules = self.rules()?;
        let db = lock(&self.db)?;
        let goals = stats::goals(&db)?;
        Ok(eval::status(&db, &goals, &rules, today, &extra)?)
    }

    /// The goal editor's "So far this week" line.
    pub fn preview(&self, input: &GoalInput, today: NaiveDate) -> AppResult<f64> {
        let goal = Goal {
            id: String::new(),
            metric: input.metric,
            period: input.period,
            target: input.target,
            scope: input.scope.clone(),
            count_mode: input.count_mode.unwrap_or_default(),
            target_changes: vec![],
            created: String::new(),
            archived: None,
        };
        let batch = lock(&self.batch)?;
        let extra = Self::extra(&batch);
        let rules = self.rules()?;
        Ok(eval::preview(
            &*lock(&self.db)?,
            &goal,
            &rules,
            today,
            &extra,
        )?)
    }

    fn append(&self, ts: &Stamp, body: Body) -> AppResult<Event> {
        let event = Event {
            v: VERSION,
            id: uuid::Uuid::new_v4().to_string(),
            ts: ts.ts_string(),
            body,
        };
        {
            let mut w = lock(&self.writer)?;
            w.append(&event)?;
            // Edits and entries are rare and deliberate: durable straight away.
            w.sync()?;
        }
        // Catching up applies it and tells the panel.
        self.catch_up()?;
        Ok(event)
    }

    fn existing(&self, id: &str) -> AppResult<Goal> {
        stats::goal(&*lock(&self.db)?, id)?
            .ok_or_else(|| AppError::new(ErrorCode::NotAllowed, "This goal no longer exists."))
    }

    /// Creates or edits a goal. A new target applies from the current period on.
    pub fn save_goal(&self, input: GoalInput, stamp: &Stamp) -> AppResult<Goal> {
        if !(input.target.is_finite() && input.target > 0.0 && input.target <= 1e9) {
            return Err(invalid("The target must be a number above 0."));
        }
        let goal = match &input.id {
            Some(id) => {
                let mut g = self.existing(id)?;
                let start = eval::period_start(stamp.date, input.period, &self.rules()?);
                if g.period != input.period || g.metric != input.metric {
                    // A different kind of goal: earlier targets don't compare.
                    g.target = input.target;
                    g.target_changes.clear();
                } else {
                    g.change_target(&start.to_string(), input.target);
                }
                g.metric = input.metric;
                g.period = input.period;
                g.scope = input.scope;
                g.count_mode = input.count_mode.unwrap_or(g.count_mode);
                g
            }
            None => Goal {
                id: uuid::Uuid::new_v4().to_string(),
                metric: input.metric,
                period: input.period,
                target: input.target,
                scope: input.scope,
                count_mode: input.count_mode.unwrap_or_default(),
                target_changes: vec![],
                created: stamp.ts_string(),
                archived: None,
            },
        };
        self.append(stamp, Body::GoalSet { goal: goal.clone() })?;
        Ok(goal)
    }

    pub fn archive_goal(&self, id: &str, archived: bool, stamp: &Stamp) -> AppResult<Goal> {
        let mut g = self.existing(id)?;
        g.archived = archived.then(|| stamp.ts_string());
        self.append(stamp, Body::GoalSet { goal: g.clone() })?;
        Ok(g)
    }

    pub fn delete_goal(&self, id: &str, stamp: &Stamp) -> AppResult<()> {
        self.existing(id)?;
        self.append(
            stamp,
            Body::GoalDeleted {
                goal_id: id.to_string(),
            },
        )?;
        Ok(())
    }

    pub fn adjust_words(
        &self,
        delta: i64,
        project_id: &str,
        note: &str,
        stamp: &Stamp,
    ) -> AppResult<Event> {
        if delta == 0 || delta.abs() > 10_000_000 {
            return Err(invalid("Enter a number of words to add or take away."));
        }
        self.append(
            stamp,
            Body::ManualWords {
                date: stamp.date.to_string(),
                tz: stamp.tz.clone(),
                project: project_id.to_string(),
                delta,
                note: note.trim().to_string(),
                paste: false,
            },
        )
    }

    /// "Don't count this paste" (spec §7): takes the words off on the day they
    /// were pasted, gross goals and the writing streak included.
    pub fn uncount_paste(
        &self,
        added: u32,
        project_id: &str,
        date: NaiveDate,
        stamp: &Stamp,
    ) -> AppResult<Event> {
        if added == 0 || date > stamp.date {
            return Err(invalid("That paste can't be taken off."));
        }
        self.append(
            stamp,
            Body::ManualWords {
                date: date.to_string(),
                tz: stamp.tz.clone(),
                project: project_id.to_string(),
                delta: -i64::from(added),
                note: "Didn't count a paste".into(),
                paste: true,
            },
        )
    }

    pub fn record_publication(
        &self,
        title: &str,
        url: Option<&str>,
        project_id: &str,
        date: NaiveDate,
        note: &str,
        stamp: &Stamp,
    ) -> AppResult<Event> {
        if date > stamp.date {
            return Err(invalid("A publication can't be dated in the future."));
        }
        if title.trim().is_empty() {
            return Err(invalid("Give the publication a title."));
        }
        self.append(
            stamp,
            Body::ManualPublication {
                date: date.to_string(),
                tz: stamp.tz.clone(),
                project: project_id.to_string(),
                title: title.trim().to_string(),
                url: url
                    .map(str::trim)
                    .filter(|u| !u.is_empty())
                    .map(str::to_string),
                note: note.trim().to_string(),
                attempt_id: None,
            },
        )
    }

    pub fn entries(&self) -> AppResult<Vec<stats::Entry>> {
        Ok(stats::entries(&*lock(&self.db)?)?)
    }

    pub fn revoke(&self, event_id: &str, stamp: &Stamp) -> AppResult<()> {
        self.append(
            stamp,
            Body::Revoke {
                event_id: event_id.to_string(),
            },
        )?;
        Ok(())
    }

    pub fn device(&self) -> &str {
        &self.device
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::goals::eval::Pace;
    use crate::storage::index::Index;

    struct F {
        _dir: tempfile::TempDir,
        root: PathBuf,
        goals: Arc<Goals>,
        seen: Arc<Mutex<Vec<Notice>>>,
    }

    fn fixture() -> F {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::create_dir(root.join(".wop")).unwrap();
        Index::open(&root).unwrap();
        let seen: Arc<Mutex<Vec<Notice>>> = Arc::default();
        let sink = seen.clone();
        let goals = Goals::open(
            &root,
            "dev",
            Rules::default(),
            Arc::new(move |n| sink.lock().unwrap().push(n)),
        )
        .unwrap();
        F {
            _dir: dir,
            root,
            goals,
            seen,
        }
    }

    fn stamp(date: &str) -> Stamp {
        Stamp {
            ts: format!("{date}T12:00:00Z").parse().unwrap(),
            date: date.parse().unwrap(),
            tz: "UTC".into(),
        }
    }

    fn words_goal(target: f64) -> GoalInput {
        GoalInput {
            id: None,
            metric: Metric::Words,
            period: Period::Week,
            target,
            scope: Scope::All,
            count_mode: None,
        }
    }

    fn change(added: u32) -> Change {
        Change {
            doc: "d".into(),
            project: "p".into(),
            added,
            removed: 0,
            source: Source::Editor,
        }
    }

    const TODAY: &str = "2026-11-27";

    fn today() -> NaiveDate {
        TODAY.parse().unwrap()
    }

    #[test]
    fn writing_shows_before_its_batch_is_written_and_survives_a_restart() {
        let f = fixture();
        f.goals.save_goal(words_goal(100.0), &stamp(TODAY)).unwrap();
        let t0 = Instant::now();
        f.goals.record_change(change(50), stamp(TODAY), t0).unwrap();
        // Still in the batch, but already counted.
        assert_eq!(f.goals.status(today()).unwrap().goals[0].progress, 50.0);
        assert_eq!(
            log::read_from(&log::path(&f.root, "dev"), 0)
                .unwrap()
                .events
                .len(),
            1
        );
        f.goals.tick(t0 + crate::goals::batch::WINDOW).unwrap();
        assert_eq!(
            log::read_from(&log::path(&f.root, "dev"), 0)
                .unwrap()
                .events
                .len(),
            2
        );
        assert_eq!(f.goals.status(today()).unwrap().goals[0].progress, 50.0);
        f.goals.record_change(change(5), stamp(TODAY), t0).unwrap();
        f.goals.flush().unwrap();
        assert!(f.seen.lock().unwrap().contains(&Notice::Changed));

        // Deleting the index gives the same results from the log.
        let before = f.goals.status(today()).unwrap();
        let root = f.root.clone();
        drop(f.goals);
        std::fs::remove_file(crate::storage::index::path(&root)).unwrap();
        Index::open(&root).unwrap();
        let again = Goals::open(&root, "dev", Rules::default(), Arc::new(|_| {})).unwrap();
        again.catch_up().unwrap();
        assert_eq!(again.status(today()).unwrap(), before);
        assert_eq!(before.goals[0].progress, 55.0);
    }

    #[test]
    fn editing_a_target_keeps_the_old_one_for_past_periods() {
        let f = fixture();
        let g = f
            .goals
            .save_goal(words_goal(1000.0), &stamp("2026-11-01"))
            .unwrap();
        let edited = f
            .goals
            .save_goal(
                GoalInput {
                    id: Some(g.id.clone()),
                    ..words_goal(2000.0)
                },
                &stamp(TODAY),
            )
            .unwrap();
        assert_eq!(edited.target, 1000.0);
        assert_eq!(edited.target_for("2026-11-23"), 2000.0);
        assert_eq!(edited.target_for("2026-11-16"), 1000.0);
        let s = f.goals.status(today()).unwrap();
        assert_eq!(s.goals[0].target, 2000.0);
        assert_eq!(s.goals[0].history[6].target, 1000.0);
    }

    #[test]
    fn only_a_real_change_of_rules_tells_the_panel() {
        let f = fixture();
        f.goals.set_rules(Rules::default());
        assert!(f.seen.lock().unwrap().is_empty());
        f.goals.set_rules(Rules {
            words_per_page: 300,
            ..Rules::default()
        });
        assert_eq!(*f.seen.lock().unwrap(), vec![Notice::Changed]);
    }

    #[test]
    fn archive_and_delete() {
        let f = fixture();
        let g = f.goals.save_goal(words_goal(10.0), &stamp(TODAY)).unwrap();
        f.goals.archive_goal(&g.id, true, &stamp(TODAY)).unwrap();
        assert!(
            f.goals.status(today()).unwrap().goals[0]
                .goal
                .archived
                .is_some()
        );
        f.goals.archive_goal(&g.id, false, &stamp(TODAY)).unwrap();
        assert!(
            f.goals.status(today()).unwrap().goals[0]
                .goal
                .archived
                .is_none()
        );
        f.goals.delete_goal(&g.id, &stamp(TODAY)).unwrap();
        assert!(f.goals.status(today()).unwrap().goals.is_empty());
        assert!(f.goals.delete_goal(&g.id, &stamp(TODAY)).is_err());
    }

    #[test]
    fn manual_entries_count_and_can_be_revoked() {
        let f = fixture();
        f.goals
            .save_goal(words_goal(1000.0), &stamp(TODAY))
            .unwrap();
        let e = f
            .goals
            .adjust_words(-200, "p", " Pasted notes ", &stamp(TODAY))
            .unwrap();
        f.goals.adjust_words(300, "p", "", &stamp(TODAY)).unwrap();
        assert_eq!(f.goals.status(today()).unwrap().goals[0].progress, 100.0);
        let entries = f.goals.entries().unwrap();
        assert_eq!(entries.len(), 2);
        assert!(entries.iter().any(|x| x.note == "Pasted notes"));
        f.goals.revoke(&e.id, &stamp(TODAY)).unwrap();
        assert_eq!(f.goals.status(today()).unwrap().goals[0].progress, 300.0);
        assert!(f.goals.adjust_words(0, "p", "", &stamp(TODAY)).is_err());

        let publ = GoalInput {
            metric: Metric::Publications,
            period: Period::Month,
            ..words_goal(4.0)
        };
        f.goals.save_goal(publ, &stamp(TODAY)).unwrap();
        let p = f
            .goals
            .record_publication(
                "On Walking",
                Some(""),
                "p",
                "2026-11-20".parse().unwrap(),
                "",
                &stamp(TODAY),
            )
            .unwrap();
        let pubs = |f: &F| {
            f.goals
                .status(today())
                .unwrap()
                .goals
                .iter()
                .find(|g| g.goal.metric == Metric::Publications)
                .unwrap()
                .progress
        };
        assert_eq!(pubs(&f), 1.0);
        assert!(
            f.goals
                .record_publication(
                    "Later",
                    None,
                    "p",
                    "2026-11-28".parse().unwrap(),
                    "",
                    &stamp(TODAY)
                )
                .is_err()
        );
        f.goals.revoke(&p.id, &stamp(TODAY)).unwrap();
        assert_eq!(pubs(&f), 0.0);
    }

    #[test]
    fn an_uncounted_paste_comes_off_gross_goals_and_the_writing_streak() {
        let f = fixture();
        let net = f
            .goals
            .save_goal(words_goal(1000.0), &stamp(TODAY))
            .unwrap();
        let mut gross = words_goal(1000.0);
        gross.count_mode = Some(CountMode::Gross);
        let gross = f.goals.save_goal(gross, &stamp(TODAY)).unwrap();
        let progress = |g: &Goals, id: &str| {
            let s = g.status(today()).unwrap();
            let p = s.goals.iter().find(|x| x.goal.id == id).unwrap().progress;
            (p, s.written_today)
        };
        let t0 = Instant::now();
        f.goals
            .record_change(change(300), stamp(TODAY), t0)
            .unwrap();
        f.goals
            .record_change(change(6000), stamp(TODAY), t0)
            .unwrap();
        let undo = f
            .goals
            .uncount_paste(6000, "p", today(), &stamp("2026-11-28"))
            .unwrap();
        // Dated the day of the paste, even when clicked after midnight.
        assert!(
            matches!(&undo.body, Body::ManualWords { date, paste: true, delta: -6000, .. } if date == TODAY)
        );
        assert_eq!(progress(&f.goals, &net.id), (300.0, 300));
        assert_eq!(progress(&f.goals, &gross.id), (300.0, 300));
        assert_eq!(f.goals.status(today()).unwrap().writing_streak, 1);
        assert_eq!(f.goals.entries().unwrap()[0].kind, "paste");

        f.goals.revoke(&undo.id, &stamp(TODAY)).unwrap();
        assert_eq!(progress(&f.goals, &gross.id), (6300.0, 6300));
        f.goals
            .uncount_paste(6000, "p", today(), &stamp(TODAY))
            .unwrap();
        f.goals.flush().unwrap();

        // A replay agrees.
        let before = f.goals.status(today()).unwrap();
        f.goals.rebuild().unwrap();
        assert_eq!(f.goals.status(today()).unwrap(), before);
        assert_eq!(progress(&f.goals, &gross.id), (300.0, 300));
        assert!(
            f.goals
                .uncount_paste(0, "p", today(), &stamp(TODAY))
                .is_err()
        );
        assert!(
            f.goals
                .uncount_paste(10, "p", "2026-11-29".parse().unwrap(), &stamp(TODAY))
                .is_err()
        );
    }

    #[cfg(feature = "failpoints")]
    #[test]
    fn writing_waits_in_its_batch_when_the_log_cant_be_written() {
        let f = fixture();
        f.goals.save_goal(words_goal(100.0), &stamp(TODAY)).unwrap();
        let t0 = Instant::now();
        f.goals.record_change(change(40), stamp(TODAY), t0).unwrap();
        let scenario = fail::FailScenario::setup();
        let at = format!("return({})", f.root.display());
        fail::cfg("goals::append-words", &at).unwrap();
        assert!(f.goals.tick(t0 + crate::goals::batch::WINDOW).is_err());
        assert!(f.goals.flush().is_err());
        assert_eq!(f.goals.status(today()).unwrap().goals[0].progress, 40.0);
        scenario.teardown();
        f.goals.flush().unwrap();
        assert_eq!(f.goals.status(today()).unwrap().goals[0].progress, 40.0);
        let words = log::read_from(&log::path(&f.root, "dev"), 0)
            .unwrap()
            .events
            .into_iter()
            .filter(|e| matches!(e.body, Body::Words { .. }))
            .count();
        assert_eq!(words, 1);
    }

    #[cfg(feature = "failpoints")]
    #[test]
    fn status_counts_a_batch_once_while_it_is_written() {
        use std::sync::mpsc;
        let f = fixture();
        f.goals
            .save_goal(words_goal(1000.0), &stamp(TODAY))
            .unwrap();
        let t0 = Instant::now();
        let t1 = t0 + crate::goals::batch::WINDOW;
        let t2 = t1 + crate::goals::batch::WINDOW;
        let scenario = fail::FailScenario::setup();
        // Failpoints are global: act only on this test's own calls.
        let me = std::thread::current().id();
        let mine = move || std::thread::current().id() == me;
        let spawned = Arc::new(Mutex::new(Vec::new()));

        // A status read while a tick holds a batch it hasn't written yet.
        f.goals.record_change(change(10), stamp(TODAY), t0).unwrap();
        let (tx, rx) = mpsc::channel();
        let (g, tx, s) = (Arc::downgrade(&f.goals), Mutex::new(tx), spawned.clone());
        fail::cfg_callback("goals::batch-taken", move || {
            if !mine() {
                return;
            }
            let (g, tx) = (g.upgrade().unwrap(), tx.lock().unwrap().clone());
            s.lock().unwrap().push(std::thread::spawn(move || {
                tx.send(g.status(today()).unwrap().goals[0].progress)
                    .unwrap()
            }));
            std::thread::sleep(Duration::from_millis(100));
        })
        .unwrap();
        f.goals.tick(t1).unwrap();
        fail::remove("goals::batch-taken");
        assert_eq!(rx.recv().unwrap(), 10.0, "the batch went missing");

        // A tick writing the batch a status read has already counted.
        f.goals.record_change(change(5), stamp(TODAY), t1).unwrap();
        let (g, s) = (Arc::downgrade(&f.goals), spawned.clone());
        fail::cfg_callback("goals::status-read-batch", move || {
            if !mine() {
                return;
            }
            let g = g.upgrade().unwrap();
            s.lock()
                .unwrap()
                .push(std::thread::spawn(move || g.tick(t2).unwrap()));
            std::thread::sleep(Duration::from_millis(100));
        })
        .unwrap();
        let p = f.goals.status(today()).unwrap().goals[0].progress;
        fail::remove("goals::status-read-batch");
        assert_eq!(p, 15.0, "the batch was counted twice");
        for t in spawned.lock().unwrap().drain(..) {
            t.join().unwrap();
        }
        scenario.teardown();
        let words = log::read_from(&log::path(&f.root, "dev"), 0)
            .unwrap()
            .events
            .into_iter()
            .filter(|e| matches!(e.body, Body::Words { .. }))
            .count();
        assert_eq!(words, 2);
        assert_eq!(f.goals.status(today()).unwrap().goals[0].progress, 15.0);
    }

    #[test]
    fn a_large_paste_from_the_editor_is_flagged() {
        let f = fixture();
        let big = "word ".repeat(5001);
        let a = Activity {
            doc_id: "d",
            project_id: "p",
            old_text: "",
            new_text: &big,
            source: Source::Editor,
        };
        f.goals.record(&a);
        let notice = f
            .seen
            .lock()
            .unwrap()
            .iter()
            .find(|n| matches!(n, Notice::LargePaste { .. }))
            .cloned()
            .unwrap();
        // The undo is dated with the paste: the day it was batched on.
        let Notice::LargePaste {
            project_id,
            added,
            date,
        } = &notice
        else {
            unreachable!()
        };
        assert_eq!((project_id.as_str(), *added), ("p", 5001));
        let pending = lock(&f.goals.batch)
            .unwrap()
            .pending()
            .next()
            .unwrap()
            .stamp
            .date;
        assert_eq!(*date, pending);
        assert_eq!(
            notice.payload(),
            serde_json::json!({ "project_id": "p", "added": 5001, "date": pending.to_string() })
        );
        f.seen.lock().unwrap().clear();
        f.goals.record(&Activity {
            source: Source::External,
            ..a
        });
        assert!(
            !f.seen
                .lock()
                .unwrap()
                .iter()
                .any(|n| matches!(n, Notice::LargePaste { .. }))
        );
    }

    #[test]
    fn the_reminder_fires_once_a_day_when_behind() {
        let f = fixture();
        f.goals
            .save_goal(words_goal(7000.0), &stamp(TODAY))
            .unwrap();
        f.goals.set_reminder(ReminderRule {
            enabled: true,
            at: NaiveTime::from_hms_opt(20, 0, 0).unwrap(),
        });
        let at = |s: &str| NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap();
        f.goals.reminder.lock().unwrap().last_check = at("2026-11-27 19:59");
        f.goals.check_reminder(at("2026-11-27 20:00")).unwrap();
        let fired: Vec<Notice> = f
            .seen
            .lock()
            .unwrap()
            .iter()
            .filter(|n| matches!(n, Notice::Reminder(_)))
            .cloned()
            .collect();
        assert_eq!(fired.len(), 1);
        assert_eq!(f.goals.status(today()).unwrap().goals[0].pace, Pace::Behind);
        f.goals.reminder.lock().unwrap().last_check = at("2026-11-27 19:59");
        f.goals.check_reminder(at("2026-11-27 20:00")).unwrap();
        let count = f
            .seen
            .lock()
            .unwrap()
            .iter()
            .filter(|n| matches!(n, Notice::Reminder(_)))
            .count();
        assert_eq!(count, 1);
    }
}
