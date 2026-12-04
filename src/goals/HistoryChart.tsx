// The last 8 periods of a goal (Phase 4 §5): columns from one baseline, each
// period's target as a dashed mark, the current period labelled.
import { useState } from "react";
import type { GoalMetric, GoalPeriod, GoalPoint } from "../lib/ipc";
import { barPath, chartGeometry, periodRange, valueText } from "./model";

const WIDTH = 260;
const HEIGHT = 84;

export function HistoryChart({
  history,
  metric,
  period,
}: {
  history: GoalPoint[];
  metric: GoalMetric;
  period: GoalPeriod;
}) {
  const [active, setActive] = useState<number | null>(null);
  const g = chartGeometry(history, { width: WIDTH, height: HEIGHT });
  const last = g.bars.length - 1;
  const describe = (p: GoalPoint) =>
    `${periodRange(p, period)}: ${valueText(metric, p.progress)} of ${valueText(metric, p.target)}`;
  const shown = active === null ? null : g.bars[active];
  return (
    <div className="goal-chart">
      <svg
        viewBox={`0 0 ${WIDTH} ${HEIGHT}`}
        role="img"
        aria-label={`The last ${history.length} periods`}
        onPointerLeave={() => setActive(null)}
      >
        <line
          className="baseline"
          x1={0}
          x2={WIDTH}
          y1={g.baseline + 0.5}
          y2={g.baseline + 0.5}
        />
        {g.bars.map((b, i) => (
          <g
            key={b.start}
            className={`bar${i === last ? " current" : ""}${b.progress >= b.target && b.target > 0 ? " met" : ""}${i === active ? " active" : ""}`}
            tabIndex={0}
            aria-label={describe(b)}
            onPointerEnter={() => setActive(i)}
            onFocus={() => setActive(i)}
            onBlur={() => setActive(null)}
          >
            {/* The whole slot is the hit area, not just the painted column. */}
            <rect
              className="hit"
              x={b.slotX}
              y={0}
              width={b.slotWidth}
              height={HEIGHT}
            />
            <path d={barPath(b)} />
            <line
              className="target"
              x1={b.slotX + 2}
              x2={b.slotX + b.slotWidth - 2}
              y1={b.targetY}
              y2={b.targetY}
            />
            {i === last && (
              <text x={b.x + b.width / 2} y={Math.max(10, b.y - 4)}>
                {valueText(metric, b.progress)}
              </text>
            )}
          </g>
        ))}
      </svg>
      <p className="goal-chart-readout muted" aria-hidden="true">
        {shown ? describe(shown) : "Dashed lines mark each period's target."}
      </p>
      <table className="visually-hidden">
        <caption>Progress by period</caption>
        <thead>
          <tr>
            <th scope="col">Period</th>
            <th scope="col">Progress</th>
            <th scope="col">Target</th>
          </tr>
        </thead>
        <tbody>
          {history.map((p) => (
            <tr key={p.start}>
              <td>{periodRange(p, period)}</td>
              <td>{valueText(metric, p.progress)}</td>
              <td>{valueText(metric, p.target)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
