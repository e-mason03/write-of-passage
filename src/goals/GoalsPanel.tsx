// The Goals panel (Phase 4 §5): the writing streak, a card per goal, the
// goal editor and manual entries.
import { useState } from "react";
import { ConfirmDialog, ContextMenu, type MenuItem } from "../app/Dialogs";
import { useWorkspaceApi } from "../app/workspace";
import { ipc, toAppError, type Goal, type GoalStatus } from "../lib/ipc";
import { useSettings } from "../settings/context";
import { AdjustWordsDialog, PublicationDialog } from "./EntryDialogs";
import { GoalEditor } from "./GoalEditor";
import { HistoryChart } from "./HistoryChart";
import {
  PACE_LABEL,
  PRESETS,
  amountText,
  cardTitle,
  fillFraction,
  formatCount,
  perDayText,
  streakText,
} from "./model";
import { useGoals, useProjects, type ProjectOption } from "./useGoals";
import "./goals.css";

type Dialog =
  | { kind: "editor"; goal: Goal | null }
  | { kind: "words" }
  | { kind: "publication" }
  | { kind: "delete"; goal: Goal };

export function GoalsPanel() {
  const ws = useWorkspaceApi();
  const { status, error, refresh } = useGoals();
  const { projects, names } = useProjects();
  const countMode = useSettings((s) => s.settings.goals.default_count_mode);
  const showStreaks = useSettings((s) => s.settings.goals.show_streaks);
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const [menu, setMenu] = useState<{
    x: number;
    y: number;
    items: MenuItem[];
  } | null>(null);
  const [expanded, setExpanded] = useState<string | null>(null);
  const [showArchived, setShowArchived] = useState(false);

  const fail = (e: unknown) => ws.getState().notify(toAppError(e).message);
  const act = (p: Promise<unknown>) => void p.then(refresh).catch(fail);

  if (!status)
    return (
      <p className="placeholder muted" role={error ? "alert" : undefined}>
        {error ? error.message : "Loading goals…"}
      </p>
    );

  const active = status.goals.filter((g) => !g.goal.archived);
  const archived = status.goals.filter((g) => g.goal.archived);
  const shown = showArchived ? [...active, ...archived] : active;

  const openMenu = (e: React.MouseEvent | React.KeyboardEvent, g: Goal) => {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    setMenu({
      x: r.left,
      y: r.bottom,
      items: [
        {
          label: "Edit…",
          onSelect: () => setDialog({ kind: "editor", goal: g }),
        },
        {
          label: g.archived ? "Unarchive" : "Archive",
          onSelect: () => act(ipc.goalArchive(g.id, !g.archived)),
        },
        {
          label: "Delete…",
          onSelect: () => setDialog({ kind: "delete", goal: g }),
        },
      ],
    });
  };

  const entryMenu = (e: React.MouseEvent) => {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    setMenu({
      x: r.left,
      y: r.top - 70,
      items: [
        {
          label: "Adjust words…",
          onSelect: () => setDialog({ kind: "words" }),
        },
        {
          label: "Record a publication…",
          onSelect: () => setDialog({ kind: "publication" }),
        },
      ],
    });
  };

  return (
    <div className="goals">
      {showStreaks && (
        <p className="writing-streak" aria-label="Writing streak">
          {status.writing_streak > 0 ? (
            <>
              <span aria-hidden="true">🔥</span> {status.writing_streak}-day
              writing streak
            </>
          ) : (
            <span className="muted">Write today to start a streak.</span>
          )}
        </p>
      )}

      {active.length === 0 && (
        <div className="goals-empty">
          <p>
            {showStreaks
              ? "Set a weekly word goal to start a streak."
              : "Set a weekly word goal to get started."}
          </p>
          <div className="row">
            {PRESETS.map((n) => (
              <button
                key={n}
                onClick={() =>
                  act(
                    ipc.goalSave({
                      id: null,
                      metric: "words",
                      period: "week",
                      target: n,
                      scope: { kind: "all" },
                      count_mode: countMode,
                    }),
                  )
                }
              >
                {formatCount(n)} a week
              </button>
            ))}
          </div>
        </div>
      )}

      <ul className="goal-cards">
        {shown.map((g) => (
          <GoalCard
            key={g.goal.id}
            status={g}
            names={names}
            showStreak={showStreaks}
            expanded={expanded === g.goal.id}
            onToggle={() =>
              setExpanded(expanded === g.goal.id ? null : g.goal.id)
            }
            onMenu={(e) => openMenu(e, g.goal)}
          />
        ))}
      </ul>

      {archived.length > 0 && (
        <button
          className="link-button"
          onClick={() => setShowArchived(!showArchived)}
        >
          {showArchived
            ? "Hide archived goals"
            : `Show archived goals (${archived.length})`}
        </button>
      )}

      <div className="goals-actions">
        <button onClick={() => setDialog({ kind: "editor", goal: null })}>
          + New goal
        </button>
        <button aria-haspopup="menu" onClick={entryMenu}>
          Add entry ▾
        </button>
      </div>

      {menu && <ContextMenu {...menu} onClose={() => setMenu(null)} />}
      {dialog && (
        <Dialogs
          dialog={dialog}
          projects={projects}
          onClose={() => setDialog(null)}
          onDone={refresh}
          onDelete={(g) => act(ipc.goalDelete(g.id))}
        />
      )}
    </div>
  );
}

function Dialogs({
  dialog,
  projects,
  onClose,
  onDone,
  onDelete,
}: {
  dialog: Dialog;
  projects: ProjectOption[];
  onClose: () => void;
  onDone: () => void;
  onDelete: (g: Goal) => void;
}) {
  switch (dialog.kind) {
    case "editor":
      return (
        <GoalEditor
          goal={dialog.goal}
          projects={projects}
          onClose={onClose}
          onSaved={onDone}
        />
      );
    case "words":
      return <AdjustWordsDialog projects={projects} onClose={onClose} />;
    case "publication":
      return <PublicationDialog projects={projects} onClose={onClose} />;
    case "delete":
      return (
        <ConfirmDialog
          title="Delete goal"
          message="Delete this goal and its streak? Your writing still counts toward other goals."
          confirm="Delete"
          onConfirm={() => {
            onDelete(dialog.goal);
            onClose();
          }}
          onCancel={onClose}
        />
      );
  }
}

function GoalCard({
  status: s,
  names,
  showStreak,
  expanded,
  onToggle,
  onMenu,
}: {
  status: GoalStatus;
  names: Record<string, string>;
  showStreak: boolean;
  expanded: boolean;
  onToggle: () => void;
  onMenu: (e: React.MouseEvent | React.KeyboardEvent) => void;
}) {
  const title = cardTitle(s.goal, names);
  const perDay = perDayText(s);
  const streak = showStreak ? streakText(s.streak, s.goal.period) : null;
  const meta = [s.met ? "Done" : PACE_LABEL[s.pace], perDay, streak].filter(
    Boolean,
  );
  return (
    <li
      className={`goal-card${s.met ? " met" : ""}${s.goal.archived ? " archived" : ""}`}
      aria-label={title}
    >
      <div className="goal-head">
        <button
          className="goal-title"
          aria-expanded={expanded}
          onClick={onToggle}
        >
          {title}
          {s.goal.archived && <span className="muted"> (archived)</span>}
        </button>
        <button
          className="goal-menu"
          aria-label={`Actions for ${title}`}
          aria-haspopup="menu"
          onClick={onMenu}
        >
          ⋯
        </button>
      </div>
      <div
        className="goal-bar"
        role="progressbar"
        aria-label={`${title} progress`}
        aria-valuemin={0}
        aria-valuemax={s.target}
        aria-valuenow={Math.max(0, s.progress)}
        aria-valuetext={amountText(s)}
      >
        <span style={{ width: `${fillFraction(s) * 100}%` }} />
      </div>
      <p className="goal-numbers">
        <span className="amount">{amountText(s)}</span>
        <span className={`pace pace-${s.met ? "met" : s.pace}`}>
          {meta.join(" · ")}
        </span>
      </p>
      {expanded && (
        <HistoryChart
          history={s.history}
          metric={s.goal.metric}
          period={s.goal.period}
        />
      )}
    </li>
  );
}
