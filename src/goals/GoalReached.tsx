// A small message in the middle of the window when a goal is reached. It
// leaves focus where it is, so typing carries on into the document.
import { useEffect, useRef, useState } from "react";
import type { GoalStatus } from "../lib/ipc";
import { useSettings } from "../settings/context";
import { newlyMet, reachedText } from "./model";
import { useGoals, useProjects } from "./useGoals";
import "./goals.css";

/** How long the message stays when it isn't hovered or focused. */
const SHOW_MS = 10_000;

function Watcher({ onReached }: { onReached: (r: GoalStatus[]) => void }) {
  const { status } = useGoals();
  const prev = useRef<GoalStatus[] | null>(null);
  const seen = useRef(new Set<string>());
  useEffect(() => {
    if (!status) return;
    const reached = newlyMet(prev.current, status.goals, seen.current);
    prev.current = status.goals;
    if (reached.length > 0) onReached(reached);
  }, [status, onReached]);
  return null;
}

export function GoalReached() {
  const celebrate = useSettings((s) => s.settings.goals.celebrate);
  const update = useSettings((s) => s.update);
  const { names } = useProjects();
  const [reached, setReached] = useState<GoalStatus[] | null>(null);
  const [held, setHeld] = useState(false);
  const close = () => {
    setReached(null);
    setHeld(false);
  };

  useEffect(() => {
    if (!reached || held) return;
    const t = setTimeout(() => setReached(null), SHOW_MS);
    return () => clearTimeout(t);
  }, [reached, held]);

  return (
    <>
      {celebrate && <Watcher onReached={setReached} />}
      <p className="visually-hidden" aria-live="polite">
        {reached
          ? `Goal reached: ${reached.map((s) => reachedText(s, names)).join("; ")}`
          : ""}
      </p>
      {reached && (
        <div
          className="goal-reached"
          role="dialog"
          aria-modal="false"
          aria-labelledby="goal-reached-title"
          onMouseEnter={() => setHeld(true)}
          onMouseLeave={() => setHeld(false)}
          onFocus={() => setHeld(true)}
          onBlur={() => setHeld(false)}
          onKeyDown={(e) => {
            if (e.key !== "Escape") return;
            e.stopPropagation();
            close();
          }}
        >
          <p id="goal-reached-title" className="goal-reached-title">
            <span aria-hidden="true">🎉</span> Goal reached
          </p>
          <ul>
            {reached.map((s) => (
              <li key={s.goal.id}>{reachedText(s, names)}</li>
            ))}
          </ul>
          <div className="row">
            <label className="check">
              <input
                type="checkbox"
                checked={celebrate}
                onChange={(e) =>
                  void update({ goals: { celebrate: e.target.checked } })
                }
              />{" "}
              Show this when I reach a goal
            </label>
            <button onClick={close}>Close</button>
          </div>
        </div>
      )}
    </>
  );
}
