import {
  useEffect,
  useMemo,
  useState,
  type PointerEvent as ReactPointerEvent,
} from "react";
import { EditorPane } from "../editor/EditorPane";
import { statusText } from "../editor/status";
import { onEvent } from "../lib/events";
import {
  ipc,
  toAppError,
  type LibraryInfo,
  type UnsavedMirror,
} from "../lib/ipc";
import { createActions } from "../library/actions";
import { defaultFolder, findNode, folderCount } from "../library/tree";
import type { FolderCount } from "../lib/ipc";
import { BackupBadge } from "../backup/BackupBadge";
import { GoalReached } from "../goals/GoalReached";
import { GoalsPanel } from "../goals/GoalsPanel";
import { formatCount } from "../goals/model";
import { HistoryPanel } from "../panels/history/HistoryPanel";
import { ProjectsPanel } from "../panels/projects/ProjectsPanel";
import { useSettings } from "../settings/context";
import type { Variant } from "../theme/tokens";
import { clampPanel, panelShortcut } from "./layout";
import { QuickOpen } from "./QuickOpen";
import { ShortcutsDialog } from "./Shortcuts";
import { SettingsDialog } from "./SettingsDialog";
import {
  WorkspaceContext,
  createWorkspace,
  useWorkspace,
  useWorkspaceApi,
} from "./workspace";

type Side = "left" | "right";

const FOLDER_RULE_TEXT: Record<FolderCount, string> = {
  sum: "sum",
  largest: "largest document",
  smallest: "smallest document",
  chosen: "chosen document",
};

/** The main window: Projects, editor area, Goals and the status bar (Phase 0 §6, Phase 2). */
export function Shell({
  library,
  windowTheme,
}: {
  library: LibraryInfo;
  windowTheme: Variant;
}) {
  const ws = useMemo(() => createWorkspace(ipc), []);
  return (
    <WorkspaceContext.Provider value={ws}>
      <ShellInner library={library} windowTheme={windowTheme} />
    </WorkspaceContext.Provider>
  );
}

function ShellInner({
  library,
  windowTheme,
}: {
  library: LibraryInfo;
  windowTheme: Variant;
}) {
  const ws = useWorkspaceApi();
  const actions = useMemo(() => createActions(ws, ipc), [ws]);
  const layout = useSettings((s) => s.settings.layout);
  const wordsPerPage = useSettings((s) => s.settings.editor.words_per_page);
  const update = useSettings((s) => s.update);
  const focusMode = useWorkspace((s) => s.focusMode);
  const rightPanel = useWorkspace((s) => s.rightPanel);
  const rightTitle = rightPanel === "history" ? "Version history" : "Goals";
  const quickOpen = useWorkspace((s) => s.quickOpen);
  const settings = useWorkspace((s) => s.settings);
  const notice = useWorkspace((s) => s.notice);
  const status = useWorkspace((s) => s.status);
  const tree = useWorkspace((s) => s.tree);
  const statusFolder = useWorkspace((s) => s.statusFolder);
  const shortcutsOpen = useWorkspace((s) => s.shortcutsOpen);
  const folderRule = useSettings((s) => s.settings.view.folder_count);
  const [recovered, setRecovered] = useState<UnsavedMirror[]>([]);
  const [showError, setShowError] = useState(false);
  const [drag, setDrag] = useState<{
    side: Side;
    width: number;
    startX: number;
    startWidth: number;
  } | null>(null);

  // The webview's own context menu (Reload, Inspect…) has no place in the app.
  // Text keeps it, for spelling suggestions.
  useEffect(() => {
    const onMenu = (e: MouseEvent) => {
      const t = e.target as HTMLElement | null;
      if (!t?.closest?.(".doc, input, textarea")) e.preventDefault();
    };
    window.addEventListener("contextmenu", onMenu);
    return () => window.removeEventListener("contextmenu", onMenu);
  }, []);

  // The tree, kept in step with the backend.
  useEffect(() => {
    void ws.getState().refresh();
    let timer: ReturnType<typeof setTimeout> | null = null;
    const stopChanged = onEvent("library://changed", () => {
      if (timer) clearTimeout(timer);
      timer = setTimeout(() => void ws.getState().refresh(), 50);
    });
    // The Trash lives in `.wop/`, which isn't watched: catch changes made
    // in a terminal when the window comes back.
    const onFocus = () => void ws.getState().refresh();
    window.addEventListener("focus", onFocus);
    const stopPolling = onEvent("library://watch-polling", () =>
      ws
        .getState()
        .notify(
          "Too many folders to watch, so changes are checked every 5 seconds.",
          "Raise fs.inotify.max_user_watches to watch them all.",
        ),
    );
    // A huge paste counts, but can be taken back (Phase 4 §7).
    const stopPaste = onEvent(
      "goals://large-paste",
      ({ project_id, added, date }) =>
        ws
          .getState()
          .notify(
            `That save added ${formatCount(added)} words to your goals.`,
            undefined,
            {
              label: "Don't count this paste",
              run: () =>
                void ipc
                  .goalsUncountPaste(added, project_id, date)
                  .catch((e) => ws.getState().notify(toAppError(e).message)),
            },
          ),
    );
    return () => {
      if (timer) clearTimeout(timer);
      window.removeEventListener("focus", onFocus);
      stopChanged();
      stopPolling();
      stopPaste();
    };
  }, [ws]);

  // Changes that couldn't be saved last time.
  useEffect(() => {
    ipc
      .unsavedList()
      .then((all) =>
        setRecovered(all.filter((m) => m.library_id === library.library_id)),
      )
      .catch(() => {});
  }, [library.library_id]);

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
      if (side) {
        e.preventDefault();
        update({
          layout:
            side === "left"
              ? { left_collapsed: !layout.left_collapsed }
              : { right_collapsed: !layout.right_collapsed },
        });
        return;
      }
      if (!e.ctrlKey || e.altKey || e.metaKey) return;
      const key = e.key.toLowerCase();
      if (e.shiftKey && key === "h") {
        e.preventDefault();
        ws.getState().toggleHistory();
        if (layout.right_collapsed)
          void update({ layout: { right_collapsed: false } });
      } else if (e.shiftKey && key === "f") {
        e.preventDefault();
        ws.getState().set({ searchOpen: true, focusMode: false });
        if (layout.left_collapsed)
          void update({ layout: { left_collapsed: false } });
      } else if (!e.shiftKey && key === "p") {
        e.preventDefault();
        ws.getState().set({ quickOpen: true });
      } else if (!e.shiftKey && key === "/") {
        e.preventDefault();
        ws.getState().set({ shortcutsOpen: !ws.getState().shortcutsOpen });
      } else if (
        !e.shiftKey &&
        key === "n" &&
        (layout.left_collapsed || ws.getState().focusMode)
      ) {
        // With the Projects panel hidden there's no rename box, so the new
        // document is named "Untitled" and opens straight away.
        e.preventDefault();
        const st = ws.getState();
        void actions
          .create("document", defaultFolder(st.tree, st.selectedId, st.openId))
          .then((node) => node && ws.getState().open(node.id));
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [layout, update, ws, actions]);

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

  const text = status ? statusText(status, wordsPerPage) : null;
  const folder = statusFolder ? findNode(tree, statusFolder) : null;
  const folderStat = folder ? folderCount(folder, folderRule) : null;
  const saveError = status?.save.kind === "error" ? status.save.error : null;
  const first = recovered[0];

  return (
    <div className={`shell${focusMode ? " focus-mode" : ""}`}>
      {first && !focusMode && (
        <div className="banner" role="alert">
          <span>
            Changes to “{first.title}” from{" "}
            {new Date(first.saved_at).toLocaleString()} couldn't be saved last
            time.
          </span>
          <button
            className="primary"
            onClick={() => {
              ws.getState().set({ restore: first });
              setRecovered(recovered.slice(1));
            }}
          >
            Restore
          </button>
          <button
            onClick={() => {
              void ipc.unsavedDiscard(first.id);
              setRecovered(recovered.slice(1));
            }}
          >
            Discard
          </button>
        </div>
      )}
      <div className="columns">
        {focusMode ? null : layout.left_collapsed ? (
          <button
            className="collapsed-tab"
            onClick={() => toggle("left")}
            aria-label="Show Projects panel"
            title="Show (Ctrl+\)"
          >
            Projects
            <span className="arrow" aria-hidden="true">
              ›
            </span>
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
              <ProjectsPanel libraryId={library.library_id} actions={actions} />
            </aside>
            <div {...resizer("left")} />
          </>
        )}

        <main className="editor-area">
          <EditorPane libraryId={library.library_id} />
        </main>

        {focusMode ? null : layout.right_collapsed ? (
          <button
            className="collapsed-tab"
            onClick={() => toggle("right")}
            aria-label={`Show ${rightTitle} panel`}
            title="Show (Ctrl+Shift+\)"
          >
            <span className="arrow" aria-hidden="true">
              ‹
            </span>
            {rightTitle}
          </button>
        ) : (
          <>
            <div {...resizer("right")} />
            <aside
              className="panel"
              style={{ width: width("right") }}
              aria-label={rightTitle}
            >
              <header>
                {rightTitle}
                <span>
                  {rightPanel === "history" && (
                    <button
                      onClick={() => ws.getState().toggleHistory()}
                      aria-label="Close version history"
                      title="Back to Goals (Ctrl+Shift+H)"
                    >
                      ×
                    </button>
                  )}
                  <button
                    onClick={() => toggle("right")}
                    aria-label={`Hide ${rightTitle} panel`}
                    title="Hide (Ctrl+Shift+\)"
                  >
                    ›
                  </button>
                </span>
              </header>
              {rightPanel === "history" ? <HistoryPanel /> : <GoalsPanel />}
            </aside>
          </>
        )}
      </div>

      {!focusMode && (
        <footer className="statusbar">
          <span title={library.path}>{library.name}</span>
          {folder && folderStat ? (
            <span className="counts" aria-label="Folder statistics">
              <span>{folder.name}</span> ·{" "}
              <span>
                {folderStat.words.toLocaleString("en")} word
                {folderStat.words === 1 ? "" : "s"}
              </span>{" "}
              ·{" "}
              <span>
                {(folderStat.words / Math.max(1, wordsPerPage)).toFixed(1)}{" "}
                pages
              </span>{" "}
              ·{" "}
              <span>
                {folderStat.chosen
                  ? `${FOLDER_RULE_TEXT[folderRule]}: “${folderStat.chosen}”`
                  : `${folderRule === "chosen" ? "no document chosen, so " : ""}sum of ${folderStat.documents} document${folderStat.documents === 1 ? "" : "s"}`}
              </span>
            </span>
          ) : (
            text && (
              <span className="counts" aria-label="Document statistics">
                <span>{text.words}</span> · <span>{text.chars}</span> ·{" "}
                <span>{text.pages}</span> ·{" "}
                {saveError ? (
                  <button
                    className="link-button"
                    onClick={() => setShowError(!showError)}
                    aria-expanded={showError}
                  >
                    {text.save}
                  </button>
                ) : (
                  <span className="save-state">{text.save}</span>
                )}
              </span>
            )
          )}
          {showError && saveError && (
            <span className="field-error" role="alert">
              {saveError.message}
            </span>
          )}
          <span className="spacer" />
          {notice && (
            <span className="notice" role="status" title={notice.detail}>
              {notice.text}
              {notice.action && (
                <>
                  {" "}
                  <button className="link-button" onClick={notice.action.run}>
                    {notice.action.label}
                  </button>
                </>
              )}
            </span>
          )}
          <BackupBadge />
          <button
            onClick={() => ws.getState().set({ shortcutsOpen: true })}
            title="Keyboard shortcuts (Ctrl+/)"
          >
            Shortcuts
          </button>
          <button
            onClick={() =>
              ws
                .getState()
                .set({ settings: { tab: "appearance", projectId: null } })
            }
          >
            Settings
          </button>
        </footer>
      )}
      {focusMode && notice && (
        <div className="focus-notice" role="status">
          {notice.text}
        </div>
      )}
      <GoalReached />
      {quickOpen && <QuickOpen />}
      {shortcutsOpen && (
        <ShortcutsDialog
          onClose={() => ws.getState().set({ shortcutsOpen: false })}
        />
      )}
      {settings && (
        <SettingsDialog
          windowTheme={windowTheme}
          tab={settings.tab}
          projectId={settings.projectId}
          projectName={
            settings.projectId
              ? (findNode(tree, settings.projectId)?.name ?? null)
              : null
          }
          onTab={(t) =>
            ws
              .getState()
              .set({ settings: { tab: t, projectId: settings.projectId } })
          }
          onClose={() => ws.getState().set({ settings: null })}
        />
      )}
    </div>
  );
}
