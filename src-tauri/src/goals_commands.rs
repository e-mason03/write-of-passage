//! Goal commands (Phase 4 spec §4.4, §5) and the goals of the open library.

use crate::commands::{AppState, lock};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::goals::batch::Stamp;
use crate::goals::eval::{Rules, Status};
use crate::goals::event::Goal;
use crate::goals::service::{GoalInput, Goals, Notice, Notify, ReminderRule};
use crate::goals::stats::Entry;
use crate::settings::Settings;
use crate::storage::index::Kind;
use crate::storage::service::Library;
use chrono::NaiveDate;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;

pub fn rules(s: &Settings) -> Rules {
    Rules {
        week_start: s.goals.week_start(),
        count_external_edits: s.goals.count_external_edits,
        count_drafts: s.goals.count_drafts,
        words_per_page: s.editor.words_per_page,
        daily_streak_threshold: s.goals.daily_streak_threshold,
    }
}

pub fn reminder(s: &Settings) -> ReminderRule {
    ReminderRule {
        enabled: s.goals.reminder.enabled,
        at: s
            .goals
            .reminder
            .at()
            .unwrap_or_else(|| chrono::NaiveTime::from_hms_opt(20, 0, 0).expect("valid time")),
    }
}

fn notifier(app: AppHandle) -> Notify {
    Arc::new(move |n: Notice| {
        if let Notice::Reminder(text) = &n {
            show_reminder(&app, text);
        }
        if let Err(e) = app.emit(n.name(), n.payload()) {
            tracing::warn!(error = %e, "couldn't send a goals event");
        }
    })
}

fn show_reminder(app: &AppHandle, text: &str) {
    if crate::commands::log_open(&format!("notify {text}")) {
        return;
    }
    let shown = app
        .notification()
        .builder()
        .title("Write of Passage")
        .body(text)
        .show();
    if let Err(e) = shown {
        tracing::warn!(error = %e, "couldn't show the goal reminder");
    }
}

/// Opens goals for a library that was just opened, and records its writing.
pub fn start(
    app: &AppHandle,
    state: &AppState,
    root: &Path,
    lib: &Arc<Library>,
) -> AppResult<Arc<Goals>> {
    let (device, settings) = {
        let s = lock(&state.settings)?;
        (s.get().device_id.to_string(), s.get().clone())
    };
    let goals = Goals::open(root, &device, rules(&settings), notifier(app.clone()))?;
    goals.set_reminder(reminder(&settings));
    let weak = Arc::downgrade(lib);
    goals.set_names(Arc::new(move || project_names(weak.upgrade().as_deref())));
    let sink = Arc::downgrade(&goals);
    lib.set_activity_sink(Some(Arc::new(move |a| {
        if let Some(g) = sink.upgrade() {
            g.record(a);
        }
    })));
    goals.start_ticker();
    *lock(&state.goals)? = Some(goals.clone());
    Ok(goals)
}

/// Writes what's waiting and lets go of the library's goals.
pub fn stop(state: &AppState) -> AppResult<()> {
    if let Some(g) = lock(&state.goals)?.take()
        && let Err(e) = g.flush()
    {
        tracing::warn!(error = %e, "couldn't write the last goal events");
    }
    Ok(())
}

/// Writes what's waiting, keeping goals open.
pub fn flush(state: &AppState) {
    let goals = lock(&state.goals).ok().and_then(|g| g.clone());
    if let Some(g) = goals
        && let Err(e) = g.flush()
    {
        tracing::warn!(error = %e, "couldn't write the last goal events");
    }
}

/// Called after settings change: goals use the week start, page size and more.
pub fn settings_changed(state: &AppState, s: &Settings) {
    if let Ok(g) = lock(&state.goals)
        && let Some(g) = g.as_ref()
    {
        g.set_rules(rules(s));
        g.set_reminder(reminder(s));
    }
}

fn project_names(lib: Option<&Library>) -> HashMap<String, String> {
    lib.and_then(|l| l.tree().ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|n| n.kind == Kind::Project)
        .map(|n| (n.id, n.name))
        .collect()
}

fn goals_of(app: &AppHandle) -> AppResult<Arc<Goals>> {
    lock(&app.state::<AppState>().goals)?
        .clone()
        .ok_or_else(|| AppError::new(ErrorCode::LibraryNotOpen, "No library is open."))
}

/// Runs `f` on a blocking thread: a call can wait for the startup replay.
async fn with_goals<T: Send + 'static>(
    app: AppHandle,
    f: impl FnOnce(&Goals) -> AppResult<T> + Send + 'static,
) -> AppResult<T> {
    tauri::async_runtime::spawn_blocking(move || f(&*goals_of(&app)?))
        .await
        .map_err(|_| AppError::new(ErrorCode::Internal, "The goals request stopped."))?
}

fn date(s: &str) -> AppResult<NaiveDate> {
    s.parse()
        .map_err(|_| AppError::new(ErrorCode::GoalInvalid, "That isn't a valid date."))
}

#[tauri::command]
pub async fn goals_status(app: AppHandle, today: String) -> AppResult<Status> {
    let today = date(&today)?;
    with_goals(app, move |g| g.status(today)).await
}

#[tauri::command]
pub async fn goal_save(app: AppHandle, goal: GoalInput) -> AppResult<Goal> {
    with_goals(app, move |g| g.save_goal(goal, &Stamp::now())).await
}

#[tauri::command]
pub async fn goal_preview(app: AppHandle, goal: GoalInput, today: String) -> AppResult<f64> {
    let today = date(&today)?;
    with_goals(app, move |g| g.preview(&goal, today)).await
}

#[tauri::command]
pub async fn goal_archive(app: AppHandle, id: String, archived: bool) -> AppResult<Goal> {
    with_goals(app, move |g| g.archive_goal(&id, archived, &Stamp::now())).await
}

#[tauri::command]
pub async fn goal_delete(app: AppHandle, id: String) -> AppResult<()> {
    with_goals(app, move |g| g.delete_goal(&id, &Stamp::now())).await
}

#[tauri::command]
pub async fn goals_adjust_words(
    app: AppHandle,
    delta: i64,
    project_id: String,
    note: String,
) -> AppResult<()> {
    with_goals(app, move |g| {
        g.adjust_words(delta, &project_id, &note, &Stamp::now())
            .map(drop)
    })
    .await
}

/// "Don't count this paste" (Phase 4 §7), for the day it was pasted.
#[tauri::command]
pub async fn goals_uncount_paste(
    app: AppHandle,
    added: u32,
    project_id: String,
    date: String,
) -> AppResult<()> {
    let day = self::date(&date)?;
    with_goals(app, move |g| {
        g.uncount_paste(added, &project_id, day, &Stamp::now())
            .map(drop)
    })
    .await
}

#[tauri::command]
pub async fn goals_record_publication(
    app: AppHandle,
    title: String,
    url: Option<String>,
    project_id: String,
    date: String,
    note: String,
) -> AppResult<()> {
    let day = self::date(&date)?;
    with_goals(app, move |g| {
        g.record_publication(
            &title,
            url.as_deref(),
            &project_id,
            day,
            &note,
            &Stamp::now(),
        )
        .map(drop)
    })
    .await
}

#[tauri::command]
pub async fn goals_entries(app: AppHandle) -> AppResult<Vec<Entry>> {
    with_goals(app, |g| g.entries()).await
}

#[tauri::command]
pub async fn goals_revoke(app: AppHandle, id: String) -> AppResult<()> {
    with_goals(app, move |g| g.revoke(&id, &Stamp::now())).await
}
