// Creating or editing a goal (Phase 4 §5).
import { useEffect, useState } from "react";
import { Modal } from "../app/Dialogs";
import {
  ipc,
  toAppError,
  type CountMode,
  type Goal,
  type GoalInput,
  type GoalMetric,
  type GoalPeriod,
} from "../lib/ipc";
import { useSettings } from "../settings/context";
import {
  METRIC_LABEL,
  PERIOD_LABEL,
  countingFrom,
  localDate,
  periodStart,
  valueText,
} from "./model";
import type { ProjectOption } from "./useGoals";

const METRICS: GoalMetric[] = ["words", "pages", "publications"];
const PERIODS: GoalPeriod[] = ["week", "month", "year"];
const UNIT: Record<GoalMetric, [string, string]> = {
  words: ["word", "words"],
  pages: ["page", "pages"],
  publications: ["publication", "publications"],
};

export function GoalEditor({
  goal,
  projects,
  onClose,
  onSaved,
}: {
  /** The goal being edited; none for a new one. */
  goal: Goal | null;
  projects: ProjectOption[];
  onClose: () => void;
  onSaved: () => void;
}) {
  const goalSettings = useSettings((s) => s.settings.goals);
  const [metric, setMetric] = useState<GoalMetric>(goal?.metric ?? "words");
  const [period, setPeriod] = useState<GoalPeriod>(goal?.period ?? "week");
  const [target, setTarget] = useState(
    String(goal ? currentTarget(goal) : 2000),
  );
  const [projectId, setProjectId] = useState<string | null>(
    goal?.scope.kind === "project" ? goal.scope.project_id : null,
  );
  const [mode, setMode] = useState<CountMode>(
    goal?.count_mode ?? goalSettings.default_count_mode,
  );
  const [soFar, setSoFar] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const value = Number(target);
  const valid = Number.isFinite(value) && value > 0 && value <= 1e9;
  const input: GoalInput = {
    id: goal?.id ?? null,
    metric,
    period,
    target: value,
    scope: projectId
      ? { kind: "project", project_id: projectId }
      : { kind: "all" },
    count_mode: metric === "publications" ? null : mode,
  };
  const key = JSON.stringify({ ...input, target: 1 });

  useEffect(() => {
    let cancelled = false;
    ipc
      .goalPreview(JSON.parse(key) as GoalInput, localDate())
      .then((n) => !cancelled && setSoFar(n))
      .catch(() => !cancelled && setSoFar(null));
    return () => {
      cancelled = true;
    };
  }, [key]);

  const save = async () => {
    if (!valid) return setError("The target must be a number above 0.");
    setBusy(true);
    try {
      await ipc.goalSave(input);
      onSaved();
      onClose();
    } catch (e) {
      setError(toAppError(e).message);
      setBusy(false);
    }
  };

  const start = periodStart(localDate(), period, goalSettings.week_start);
  const [one, many] = UNIT[metric];
  return (
    <Modal
      title={goal ? "Edit goal" : "New goal"}
      onClose={onClose}
      className="goal-editor"
      closeButton={false}
    >
      <form
        onSubmit={(e) => {
          e.preventDefault();
          void save();
        }}
      >
        <fieldset>
          <legend>Count</legend>
          {METRICS.map((m) => (
            <label key={m} className="check">
              <input
                type="radio"
                name="goal-metric"
                checked={metric === m}
                onChange={() => setMetric(m)}
              />{" "}
              {METRIC_LABEL[m]}
            </label>
          ))}
        </fieldset>
        <fieldset>
          <legend>Every</legend>
          {PERIODS.map((p) => (
            <label key={p} className="check">
              <input
                type="radio"
                name="goal-period"
                checked={period === p}
                onChange={() => setPeriod(p)}
              />{" "}
              {p}
            </label>
          ))}
        </fieldset>
        <label>
          Target ({many})
          <input
            type="number"
            min={metric === "pages" ? 0.1 : 1}
            step={metric === "pages" ? 0.1 : 1}
            value={target}
            onChange={(e) => setTarget(e.target.value)}
            aria-label="Target"
          />
        </label>
        <fieldset className="goal-scope">
          <legend>In</legend>
          <label className="check">
            <input
              type="radio"
              name="goal-scope"
              checked={projectId === null}
              onChange={() => setProjectId(null)}
            />{" "}
            All projects
          </label>
          {projects.map((p) => (
            <label key={p.id} className="check">
              <input
                type="radio"
                name="goal-scope"
                checked={projectId === p.id}
                onChange={() => setProjectId(p.id)}
              />{" "}
              {p.name}
            </label>
          ))}
        </fieldset>
        {projectId && metric !== "publications" && (
          <p className="muted">
            Words count toward the project they were written in. Moving a
            document later doesn't move its past words.
          </p>
        )}
        {metric !== "publications" && (
          <fieldset>
            <legend>
              Deletions{" "}
              <span
                className="help"
                title="Net: deleting words lowers your count. Gross: only new words count."
              >
                ?
              </span>
            </legend>
            <label className="check">
              <input
                type="radio"
                name="goal-mode"
                checked={mode === "net"}
                onChange={() => setMode("net")}
              />{" "}
              Net: deleting words lowers your count
            </label>
            <label className="check">
              <input
                type="radio"
                name="goal-mode"
                checked={mode === "gross"}
                onChange={() => setMode("gross")}
              />{" "}
              Gross: only new words count
            </label>
          </fieldset>
        )}
        <p className="goal-preview" role="status">
          {soFar !== null &&
            `So far ${PERIOD_LABEL[period]}: ${valueText(metric, soFar)} ${
              metric !== "pages" && soFar === 1 ? one : many
            }`}
          <br />
          <span className="muted">
            {goal
              ? `A new target applies from ${PERIOD_LABEL[period]} on; earlier ${period}s keep theirs.`
              : countingFrom(start)}
          </span>
        </p>
        {error && (
          <p className="field-error" role="alert">
            {error}
          </p>
        )}
        <div className="row">
          <button type="submit" className="primary" disabled={busy}>
            {goal ? "Save" : "Create goal"}
          </button>
          <button type="button" onClick={onClose}>
            Cancel
          </button>
        </div>
      </form>
    </Modal>
  );
}

/** The target a goal has now: its latest change, or the first. */
function currentTarget(g: Goal): number {
  const today = localDate();
  const changes = g.target_changes
    .filter((c) => c.from_date <= today)
    .sort((a, b) => a.from_date.localeCompare(b.from_date));
  return changes.at(-1)?.target ?? g.target;
}
