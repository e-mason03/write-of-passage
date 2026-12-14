// Settings → Goals (Phase 4 §3, §5, §6), with the manual entries list.
import { useCallback, useEffect, useState } from "react";
import { ConfirmDialog } from "../app/Dialogs";
import { onEvent } from "../lib/events";
import { ipc, toAppError, type GoalEntry, type Weekday } from "../lib/ipc";
import { useSettings } from "../settings/context";
import { formatCount, fromClock, toClock } from "./model";
import { useProjects } from "./useGoals";
import "./goals.css";

const DAYS: Weekday[] = [
  "monday",
  "tuesday",
  "wednesday",
  "thursday",
  "friday",
  "saturday",
  "sunday",
];

const HOURS = Array.from({ length: 12 }, (_, i) => i + 1);
const MINUTES = Array.from({ length: 60 }, (_, i) => i);

/** Hour, minute and AM/PM; the setting stays 24-hour "HH:MM". */
function TimePicker({
  value,
  disabled,
  onChange,
}: {
  value: string;
  disabled: boolean;
  onChange: (time: string) => void;
}) {
  const t = toClock(value);
  return (
    <fieldset className="time-picker" disabled={disabled}>
      <legend>Reminder time</legend>
      <select
        aria-label="Hour"
        value={t.hour}
        onChange={(e) =>
          onChange(fromClock({ ...t, hour: Number(e.target.value) }))
        }
      >
        {HOURS.map((h) => (
          <option key={h} value={h}>
            {h}
          </option>
        ))}
      </select>
      <span aria-hidden="true">:</span>
      <select
        aria-label="Minute"
        value={t.minute}
        onChange={(e) =>
          onChange(fromClock({ ...t, minute: Number(e.target.value) }))
        }
      >
        {MINUTES.map((m) => (
          <option key={m} value={m}>
            {String(m).padStart(2, "0")}
          </option>
        ))}
      </select>
      <select
        aria-label="AM or PM"
        value={t.pm ? "pm" : "am"}
        onChange={(e) =>
          onChange(fromClock({ ...t, pm: e.target.value === "pm" }))
        }
      >
        <option value="am">AM</option>
        <option value="pm">PM</option>
      </select>
    </fieldset>
  );
}

/** Saves each valid number as it's typed, but can be emptied to retype. */
function ThresholdInput({
  value,
  disabled,
  onChange,
}: {
  value: number;
  disabled: boolean;
  onChange: (v: number) => void;
}) {
  const [text, setText] = useState(String(value));
  // Follow the saved value when it changes from elsewhere.
  const [saved, setSaved] = useState(value);
  if (saved !== value) {
    setSaved(value);
    setText(String(value));
  }
  return (
    <input
      type="number"
      min={1}
      max={100000}
      disabled={disabled}
      value={text}
      onChange={(e) => {
        setText(e.target.value);
        const v = Number(e.target.value);
        if (
          e.target.value !== "" &&
          Number.isInteger(v) &&
          v >= 1 &&
          v <= 100000
        )
          onChange(v);
      }}
      onBlur={() => setText(String(value))}
    />
  );
}

export function GoalsSettings() {
  const goals = useSettings((s) => s.settings.goals);
  const update = useSettings((s) => s.update);
  const error = useSettings((s) => s.error);
  const { names } = useProjects();
  const [entries, setEntries] = useState<GoalEntry[]>([]);
  const [revoking, setRevoking] = useState<GoalEntry | null>(null);
  const [entryError, setEntryError] = useState<string | null>(null);

  const reload = useCallback(() => {
    ipc
      .goalsEntries()
      .then(setEntries)
      .catch((e) => setEntryError(toAppError(e).message));
  }, []);
  useEffect(() => {
    reload();
    return onEvent("goals://changed", reload);
  }, [reload]);

  const check = (
    key: "count_external_edits" | "count_drafts" | "show_streaks" | "celebrate",
    label: string,
  ) => (
    <label className="check">
      <input
        type="checkbox"
        checked={goals[key]}
        onChange={(e) => void update({ goals: { [key]: e.target.checked } })}
      />{" "}
      {label}
    </label>
  );

  return (
    <section aria-labelledby="goals-heading">
      <h3 id="goals-heading">Weeks</h3>
      <fieldset className="goal-days">
        <legend>Weeks start on</legend>
        {DAYS.map((d) => (
          <label key={d} className="check">
            <input
              type="radio"
              name="week-start"
              checked={goals.week_start === d}
              onChange={() => void update({ goals: { week_start: d } })}
            />{" "}
            {d[0].toUpperCase() + d.slice(1)}
          </label>
        ))}
      </fieldset>

      <h3>Counting</h3>
      <label className="check">
        <input
          type="checkbox"
          checked={goals.default_count_mode === "gross"}
          onChange={(e) =>
            void update({
              goals: { default_count_mode: e.target.checked ? "gross" : "net" },
            })
          }
        />{" "}
        New goals count only new words (gross), not deletions
      </label>
      {check(
        "count_external_edits",
        "Count edits made in other apps while the library is open",
      )}
      {check("count_drafts", "Count publishing as a draft as a publication")}

      <h3>Streaks</h3>
      {check(
        "show_streaks",
        "Show streaks: days in a row of writing, and periods in a row each goal was met",
      )}
      <label>
        Words for a day to count toward the writing streak{" "}
        <ThresholdInput
          value={goals.daily_streak_threshold}
          disabled={!goals.show_streaks}
          onChange={(v) =>
            void update({ goals: { daily_streak_threshold: v } })
          }
        />
      </label>

      <h3>Goal reached</h3>
      {check("celebrate", "Show a message when I reach a goal")}

      <h3>Reminder</h3>
      <label className="check">
        <input
          type="checkbox"
          checked={goals.reminder.enabled}
          onChange={(e) =>
            void update({ goals: { reminder: { enabled: e.target.checked } } })
          }
        />{" "}
        Remind me at the end of the day if I haven't written or I'm behind on a
        weekly goal
      </label>
      <TimePicker
        value={goals.reminder.time}
        disabled={!goals.reminder.enabled}
        onChange={(time) => void update({ goals: { reminder: { time } } })}
      />
      <p className="muted">
        Reminders only appear while Write of Passage is open.
      </p>

      <h3>Entries</h3>
      <p className="muted">
        Word adjustments and publications you recorded by hand.
      </p>
      {entries.length === 0 ? (
        <p className="muted">No entries yet.</p>
      ) : (
        <ul className="goal-entries" aria-label="Manual entries">
          {entries.map((e) => (
            <li key={e.id}>
              <span>
                {e.date} · {names[e.project_id] ?? "A deleted project"} ·{" "}
                {e.kind === "publication"
                  ? `Published “${e.title ?? ""}”`
                  : `${(e.delta ?? 0) > 0 ? "+" : ""}${formatCount(e.delta ?? 0)} words`}
                {e.note && <span className="muted"> · {e.note}</span>}
              </span>
              <button onClick={() => setRevoking(e)}>Delete</button>
            </li>
          ))}
        </ul>
      )}
      {(error || entryError) && (
        <p className="field-error" role="alert">
          {error?.message ?? entryError}
        </p>
      )}
      {revoking && (
        <ConfirmDialog
          title="Delete entry"
          message="Delete this entry? Your goals will no longer count it."
          confirm="Delete"
          onConfirm={() => {
            const id = revoking.id;
            setRevoking(null);
            ipc
              .goalsRevoke(id)
              .then(reload)
              .catch((err) => setEntryError(toAppError(err).message));
          }}
          onCancel={() => setRevoking(null)}
        />
      )}
    </section>
  );
}
