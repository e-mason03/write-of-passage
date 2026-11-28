import {
  useEffect,
  useState,
  type PointerEvent as ReactPointerEvent,
} from "react";
import type { LibraryInfo } from "../lib/ipc";
import { useSettings } from "../settings/context";
import { clampPanel, panelShortcut } from "./layout";

type Side = "left" | "right";

/** The main window: Projects, editor area, Goals and the status bar (Phase 0 §6). */
export function Shell({
  library,
  onOpenSettings,
}: {
  library: LibraryInfo;
  onOpenSettings: () => void;
}) {
  const layout = useSettings((s) => s.settings.layout);
  const update = useSettings((s) => s.update);
  const [drag, setDrag] = useState<{
    side: Side;
    width: number;
    startX: number;
    startWidth: number;
  } | null>(null);

  const toggle = (side: Side) =>
    update({
      layout:
        side === "left"
          ? { left_collapsed: !layout.left_collapsed }
          : { right_collapsed: !layout.right_collapsed },
    });

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const side = panelShortcut(e);
      if (!side) return;
      e.preventDefault();
      update({
        layout:
          side === "left"
            ? { left_collapsed: !layout.left_collapsed }
            : { right_collapsed: !layout.right_collapsed },
      });
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [layout, update]);

  const width = (side: Side) =>
    drag?.side === side
      ? drag.width
      : side === "left"
        ? layout.left_width
        : layout.right_width;

  const save = (side: Side, w: number) =>
    update({
      layout: side === "left" ? { left_width: w } : { right_width: w },
    });

  const resizer = (side: Side) => ({
    role: "separator",
    "aria-orientation": "vertical" as const,
    "aria-label":
      side === "left" ? "Resize Projects panel" : "Resize Goals panel",
    "aria-valuenow": width(side),
    tabIndex: 0,
    className: "resizer",
    onPointerDown: (e: ReactPointerEvent) => {
      e.currentTarget.setPointerCapture(e.pointerId);
      const w = width(side);
      setDrag({ side, width: w, startX: e.clientX, startWidth: w });
    },
    onPointerMove: (e: ReactPointerEvent) => {
      if (drag?.side !== side) return;
      const dx = e.clientX - drag.startX;
      setDrag({
        ...drag,
        width: clampPanel(drag.startWidth + (side === "left" ? dx : -dx)),
      });
    },
    onPointerUp: () => {
      if (drag?.side === side) save(side, drag.width);
      setDrag(null);
    },
    onKeyDown: (e: React.KeyboardEvent) => {
      const step =
        e.key === "ArrowLeft" ? -16 : e.key === "ArrowRight" ? 16 : 0;
      if (step)
        save(side, clampPanel(width(side) + (side === "left" ? step : -step)));
    },
  });

  return (
    <div className="shell">
      <div className="columns">
        {layout.left_collapsed ? (
          <button
            className="collapsed-tab"
            onClick={() => toggle("left")}
            aria-label="Show Projects panel"
          >
            Projects
          </button>
        ) : (
          <>
            <aside
              className="panel"
              style={{ width: width("left") }}
              aria-label="Projects"
            >
              <header>
                Projects
                <button
                  onClick={() => toggle("left")}
                  aria-label="Hide Projects panel"
                  title="Hide (Ctrl+\)"
                >
                  ‹
                </button>
              </header>
              <p className="placeholder muted">
                Your projects will appear here.
              </p>
            </aside>
            <div {...resizer("left")} />
          </>
        )}

        <main className="editor-area">
          <p className="muted">No document open.</p>
        </main>

        {layout.right_collapsed ? (
          <button
            className="collapsed-tab"
            onClick={() => toggle("right")}
            aria-label="Show Goals panel"
          >
            Goals
          </button>
        ) : (
          <>
            <div {...resizer("right")} />
            <aside
              className="panel"
              style={{ width: width("right") }}
              aria-label="Goals"
            >
              <header>
                Goals
                <button
                  onClick={() => toggle("right")}
                  aria-label="Hide Goals panel"
                  title="Hide (Ctrl+Shift+\)"
                >
                  ›
                </button>
              </header>
              <p className="placeholder muted">
                Your writing goals will appear here.
              </p>
            </aside>
          </>
        )}
      </div>

      <footer className="statusbar">
        <span title={library.path}>{library.name}</span>
        <span className="spacer" />
        <span className="muted">Backups not set up</span>
        <button onClick={onOpenSettings}>Settings</button>
      </footer>
    </div>
  );
}
