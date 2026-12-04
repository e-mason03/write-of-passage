// The writing surface (Phase 2 spec §2): the editor, its bars, autosave,
// conflicts, focus mode and zoom.
import { Overlay } from "../app/Dialogs";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { EditorContent, useEditor, type Editor } from "@tiptap/react";
import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
} from "react";
import { useSettings, useSettingsApi } from "../settings/context";
import { useWorkspace, useWorkspaceApi } from "../app/workspace";
import { onEvent } from "../lib/events";
import {
  UNSORTED_ID,
  ipc,
  toAppError,
  type FontId,
  type HeaderPresets,
} from "../lib/ipc";
import { pathTo } from "../library/tree";
import { ConflictBanner, DiffView, FootnoteBanner } from "./Banners";
import { HoverInfo } from "./HoverInfo";
import { LinkPopover } from "./LinkPopover";
import { SelectionBubble, Toolbar } from "./Toolbar";
import { findFirstMatch, searchKey } from "./extensions/decorations";
import { convertRawBlock } from "./extensions/rawBlock";
import { BASE_SIZES, FONT_IDS, FONT_STACKS, presetVars } from "./presets";
import { createExtensions } from "./schema";
import { DocSession, type SessionView } from "./session";
import { countEditor } from "./status";

const COUNT_DELAY_MS = 300;
const QUIT_WAIT_MS = 5000;
const ZOOM_STEPS = [0.5, 0.67, 0.8, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2, 2.5, 3];

function nextZoom(current: number, dir: 1 | -1): number {
  const i = ZOOM_STEPS.findIndex((z) => z >= current - 0.001);
  const at = i < 0 ? ZOOM_STEPS.length - 1 : i;
  return ZOOM_STEPS[Math.min(ZOOM_STEPS.length - 1, Math.max(0, at + dir))];
}

export function EditorPane({ libraryId }: { libraryId: string }) {
  const ws = useWorkspaceApi();
  const settingsApi = useSettingsApi();
  const openId = useWorkspace((s) => s.openId);
  const openSeq = useWorkspace((s) => s.openSeq);
  const focusMode = useWorkspace((s) => s.focusMode);
  const tree = useWorkspace((s) => s.tree);
  const restore = useWorkspace((s) => s.restore);
  const rightPanel = useWorkspace((s) => s.rightPanel);
  const rightCollapsed = useSettings((s) => s.settings.layout.right_collapsed);
  const historyShown = rightPanel === "history" && !rightCollapsed;
  const editorSettings = useSettings((s) => s.settings.editor);
  const update = useSettings((s) => s.update);

  const [view, setView] = useState<SessionView | null>(null);
  const [linkAnchor, setLinkAnchor] = useState<{
    left: number;
    top: number;
  } | null>(null);
  const [diff, setDiff] = useState<{ mine: string; disk: string } | null>(null);
  const [presetsFor, setPresetsFor] = useState<{
    id: string;
    presets: HeaderPresets | null;
  } | null>(null);
  const [quitBlocked, setQuitBlocked] = useState(false);
  const [listMenu, setListMenu] = useState<{
    x: number;
    y: number;
    pos: number;
    start: number;
  } | null>(null);
  const [scroller, setScroller] = useState<HTMLDivElement | null>(null);
  const countTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const parentRef = useRef<string>(UNSORTED_ID);

  const notify = useCallback(
    (text: string) => ws.getState().notify(text),
    [ws],
  );
  const live = useCallback(
    () => settingsApi.getState().settings.editor,
    [settingsApi],
  );

  const editor = useEditor(
    {
      extensions: createExtensions({
        smartQuotes: () => live().smart_quotes,
        autolink: () => live().autolink,
        openLink: (href) =>
          void ipc.linkOpen(href).catch((e) => notify(toAppError(e).message)),
        onDepthLimit: () => notify("Lists can be nested 4 levels deep"),
        onConvertRaw: (pos, text, ed) =>
          void ipc
            .rawToParagraphs(text)
            .then((paragraphs) => convertRawBlock(ed, pos, paragraphs))
            .catch((e) => notify(toAppError(e).message)),
      }),
      editorProps: {
        attributes: {
          class: "doc",
          "aria-label": "Document",
          spellcheck: "true",
        },
      },
      shouldRerenderOnTransaction: false,
    },
    [],
  );

  const session = useMemo(
    () =>
      editor
        ? new DocSession(editor, { ipc, libraryId, onChange: setView })
        : null,
    [editor, libraryId],
  );

  const recount = useCallback(() => {
    if (countTimer.current) clearTimeout(countTimer.current);
    countTimer.current = setTimeout(() => {
      if (!editor || !session?.id) return;
      ws.getState().set({
        status: { ...countEditor(editor), save: session.view.save },
      });
    }, COUNT_DELAY_MS);
  }, [ws, editor, session]);

  // Edits go to autosave; counts and typewriter scrolling follow the cursor.
  useEffect(() => {
    if (!editor || !session) return;
    const onUpdate = () => {
      session.changed();
      recount();
    };
    const onSelection = () => {
      recount();
      if (!live().typewriter || !scroller) return;
      const coords = editor.view.coordsAtPos(editor.state.selection.head);
      const rect = scroller.getBoundingClientRect();
      scroller.scrollBy({ top: coords.top - (rect.top + rect.height / 2) });
    };
    // Using the editor puts the open document's counts back in the status bar.
    const onFocus = () => {
      if (ws.getState().statusFolder) ws.getState().set({ statusFolder: null });
    };
    editor.on("update", onUpdate);
    editor.on("selectionUpdate", onSelection);
    editor.on("focus", onFocus);
    return () => {
      editor.off("update", onUpdate);
      editor.off("selectionUpdate", onSelection);
      editor.off("focus", onFocus);
    };
  }, [editor, session, recount, live, scroller, ws]);

  // The session saves when the pane goes away; tree operations reach it through hooks.
  useEffect(() => {
    if (!session || !editor) return;
    ws.getState().set({
      editorHooks: {
        flush: () => session.flush(),
        renamed: (id, title, hash) => {
          if (session.id === id) session.renamed(title, hash);
        },
        snapshot: (name) => session.snapshot("manual", name),
        restoreVersion: (ast) => session.restoreVersion(ast),
        currentText: () => session.currentText(),
      },
    });
    // Tests drive the editor through this.
    (window as unknown as { __wopEditor?: Editor }).__wopEditor = editor;
    return () => {
      void session.close();
      ws.getState().set({ editorHooks: null });
    };
  }, [session, editor, ws]);

  // Keep the status bar's save state current.
  useEffect(() => {
    const status = ws.getState().status;
    if (view && status && status.save !== view.save)
      ws.getState().set({ status: { ...status, save: view.save } });
  }, [view, ws]);

  // Open whatever the tree, search or quick open asked for.
  useEffect(() => {
    if (!session || !editor) return;
    let cancelled = false;
    if (!openId) {
      void session.close().then(() => !cancelled && setView(null));
      ws.getState().set({ status: null });
      return;
    }
    const { openQuery: query, openFocus: focus } = ws.getState();
    // Highlight a search match and move the keyboard in, whether or not it was already open.
    const arrive = () => {
      if (query) {
        const match = findFirstMatch(editor.state.doc, query);
        if (match)
          editor
            .chain()
            .setTextSelection(match)
            .command(({ tr }) => {
              tr.setMeta(searchKey, match);
              return true;
            })
            .scrollIntoView()
            .run();
      }
      if (focus) editor.commands.focus();
    };
    if (session.id === openId) {
      arrive();
      return;
    }
    session
      .open(openId)
      .then(() => {
        if (cancelled) return;
        parentRef.current =
          pathTo(ws.getState().tree, openId).slice(-2, -1)[0]?.id ??
          UNSORTED_ID;
        const recent = settingsApi.getState().settings.recent_documents;
        void update({
          recent_documents: [
            openId,
            ...recent.filter((r) => r !== openId),
          ].slice(0, 10),
        });
        ws.getState().set({
          status: { ...countEditor(editor), save: session.view.save },
        });
        arrive();
      })
      .catch((err) => {
        if (cancelled) return;
        notify(toAppError(err).message);
        ws.getState().open(null);
      });
    return () => {
      cancelled = true;
    };
  }, [openId, openSeq, ws, notify, update, session, editor, settingsApi]);

  // Recovered unsaved changes from the last session.
  useEffect(() => {
    if (!restore || !session) return;
    ws.getState().set({ restore: null });
    session
      .restore(restore)
      .then(() => {
        if (session.id) ws.getState().open(session.id);
      })
      .catch((e) => notify(toAppError(e).message));
  }, [restore, ws, notify, session]);

  // Header presets: the project's own, if it has them.
  const projectId = openId ? (pathTo(tree, openId)[0]?.id ?? null) : null;
  useEffect(() => {
    if (!projectId || projectId === UNSORTED_ID) return;
    let cancelled = false;
    const load = () =>
      ipc
        .projectPresetsGet(projectId)
        .then(
          (presets) => !cancelled && setPresetsFor({ id: projectId, presets }),
        )
        .catch(() => {});
    void load();
    const stop = onEvent(
      "library://changed",
      (e) => e.node_ids.includes(projectId) && void load(),
    );
    return () => {
      cancelled = true;
      stop();
    };
  }, [projectId]);
  const projectPresets =
    presetsFor && presetsFor.id === projectId ? presetsFor.presets : null;

  // Changes made outside the app.
  useEffect(() => {
    if (!session) return;
    const a = onEvent("doc://changed-on-disk", ({ id, hash }) => {
      if (session.id === id)
        void session
          .changedOnDisk(hash)
          .catch((e) => notify(toAppError(e).message));
    });
    const b = onEvent("doc://removed", ({ id }) => {
      if (session.id === id) session.removed();
    });
    return () => {
      a();
      b();
    };
  }, [notify, session]);

  // Save on blur, and before the window closes (waiting up to 5 seconds).
  useEffect(() => {
    const onBlur = () => void session?.flush();
    window.addEventListener("blur", onBlur);
    let unlisten: (() => void) | null = null;
    let cancelled = false;
    const win = getCurrentWindow();
    win
      .onCloseRequested(async (event) => {
        event.preventDefault();
        const saved = await Promise.race([
          session ? session.flushForQuit() : Promise.resolve(true),
          new Promise<boolean>((r) => setTimeout(() => r(false), QUIT_WAIT_MS)),
        ]);
        if (saved && !session?.view.conflict) await win.destroy();
        else setQuitBlocked(true);
      })
      .then((un) => (cancelled ? un() : (unlisten = un)))
      .catch(() => {});
    return () => {
      cancelled = true;
      window.removeEventListener("blur", onBlur);
      unlisten?.();
    };
  }, [session]);

  const openLinkPopover = useCallback(() => {
    if (!editor || !scroller || !session?.id) return;
    const c = editor.view.coordsAtPos(editor.state.selection.from);
    const r = scroller.getBoundingClientRect();
    setLinkAnchor({
      left: c.left - r.left,
      top: c.bottom - r.top + scroller.scrollTop + 6,
    });
  }, [editor, scroller, session]);

  // Shortcuts for the pane: link, focus mode and zoom.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!editor) return;
      const mod = e.ctrlKey && !e.metaKey;
      if (
        mod &&
        !e.shiftKey &&
        !e.altKey &&
        e.key.toLowerCase() === "k" &&
        editor.isFocused
      ) {
        e.preventDefault();
        openLinkPopover();
      } else if (mod && e.shiftKey && e.key === "Enter") {
        e.preventDefault();
        ws.getState().set({ focusMode: !ws.getState().focusMode });
      } else if (e.key === "Escape" && ws.getState().focusMode && !linkAnchor) {
        ws.getState().set({ focusMode: false });
      } else if (
        mod &&
        !e.altKey &&
        (e.key === "=" || e.key === "+" || e.key === "-" || e.key === "0")
      ) {
        e.preventDefault();
        const z = live().zoom;
        const zoom = e.key === "0" ? 1 : nextZoom(z, e.key === "-" ? -1 : 1);
        void update({ editor: { zoom } });
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [ws, update, openLinkPopover, linkAnchor, editor, live]);

  if (!editor) return null;
  const s = session;
  const meta = view?.meta;
  const font = (FONT_IDS as string[]).includes(meta?.font ?? "")
    ? (meta?.font as FontId)
    : editorSettings.default_font;
  const size = (BASE_SIZES as readonly number[]).includes(meta?.size ?? 0)
    ? (meta?.size as number)
    : editorSettings.default_size;
  const fallback = [
    meta?.font && meta.font !== font ? `font “${meta.font}”` : null,
    meta?.size && meta.size !== size ? `size ${meta.size}` : null,
  ].filter(Boolean);
  const notice = fallback.length
    ? `This document's ${fallback.join(" and ")} isn't available, so the default is shown.`
    : null;
  const style = {
    "--doc-font": FONT_STACKS[font],
    "--doc-size": `${size * editorSettings.zoom}px`,
    ...presetVars(projectPresets ?? editorSettings.header_presets),
  } as CSSProperties;
  const open = Boolean(view?.id);

  return (
    <div
      className={`editor-pane${focusMode ? " focus-mode" : ""}${focusMode && editorSettings.focus_dim ? " dim" : ""}`}
    >
      {open && !focusMode && (
        <Toolbar
          editor={editor}
          font={font}
          size={size}
          notice={notice}
          onFont={(f) => s?.setMeta({ font: f })}
          onSize={(n) => s?.setMeta({ size: n })}
          onFocusMode={() => ws.getState().set({ focusMode: true })}
          historyShown={historyShown}
          onHistory={() => {
            // A collapsed panel opens on History, whatever it showed last.
            if (rightCollapsed) {
              ws.getState().set({ rightPanel: "history", focusMode: false });
              void update({ layout: { right_collapsed: false } });
            } else ws.getState().toggleHistory();
          }}
        />
      )}
      {view?.conflict && (
        <ConflictBanner
          conflict={view.conflict}
          onReload={() => void s?.reload().then(() => setDiff(null))}
          onKeepMine={() => void s?.keepMine().then(() => setDiff(null))}
          onCompare={() => void s?.compare().then(setDiff)}
          onSaveAsNew={() =>
            void s
              ?.saveAsNew(parentRef.current)
              .then(() => s.id && ws.getState().open(s.id))
              .catch((e) => notify(toAppError(e).message))
          }
          onClose={() => ws.getState().open(null)}
        />
      )}
      {open && <FootnoteBanner editor={editor} />}
      {focusMode && (
        <button
          className="focus-exit"
          onClick={() => ws.getState().set({ focusMode: false })}
          title="Leave focus mode"
        >
          <kbd>Esc</kbd> to leave focus mode
        </button>
      )}
      {quitBlocked && (
        // Over any open dialog, so "Quit anyway" can always be reached.
        <Overlay>
          <div className="banner quit-banner" role="alert">
            <span>Your latest changes haven't been saved.</span>
            <button onClick={() => setQuitBlocked(false)}>
              Keep the app open
            </button>
            <button onClick={() => void getCurrentWindow().destroy()}>
              Quit anyway
            </button>
          </div>
        </Overlay>
      )}
      <div
        ref={setScroller}
        className="doc-scroll"
        style={style}
        hidden={!open}
        onContextMenu={(e) => {
          const ol = (e.target as HTMLElement).closest(".doc ol");
          if (!ol || !editor.view.dom.contains(ol)) return;
          const pos = editor.view.posAtDOM(ol, 0) - 1;
          const node = editor.state.doc.nodeAt(pos);
          if (node?.type.name !== "orderedList") return;
          e.preventDefault();
          const r = scroller?.getBoundingClientRect();
          setListMenu({
            x: e.clientX - (r?.left ?? 0),
            y: e.clientY - (r?.top ?? 0) + (scroller?.scrollTop ?? 0),
            pos,
            start: Number(node.attrs.start),
          });
        }}
      >
        <EditorContent editor={editor} className="doc-column" />
        <HoverInfo editor={editor} container={scroller} />
        {linkAnchor && (
          <LinkPopover
            editor={editor}
            anchor={linkAnchor}
            onOpen={(href) =>
              void ipc
                .linkOpen(href)
                .catch((e) => notify(toAppError(e).message))
            }
            onClose={() => setLinkAnchor(null)}
          />
        )}
        {listMenu && (
          <StartAtMenu
            {...listMenu}
            onDone={(start) => {
              if (start !== null)
                editor.view.dispatch(
                  editor.state.tr.setNodeAttribute(
                    listMenu.pos,
                    "start",
                    start,
                  ),
                );
              setListMenu(null);
              editor.commands.focus();
            }}
          />
        )}
      </div>
      {open && <SelectionBubble editor={editor} onLink={openLinkPopover} />}
      {!open && (
        <p className="muted empty-editor">
          No document open. Choose one in Projects, or press Ctrl+N.
        </p>
      )}
      {diff && (
        <DiffView
          mine={diff.mine}
          disk={diff.disk}
          onReload={() => void s?.reload().then(() => setDiff(null))}
          onKeepMine={() => void s?.keepMine().then(() => setDiff(null))}
          onClose={() => setDiff(null)}
        />
      )}
    </div>
  );
}

/** "Start at…" for a numbered list (spec §2.4). */
function StartAtMenu({
  x,
  y,
  start,
  onDone,
}: {
  x: number;
  y: number;
  start: number;
  onDone: (start: number | null) => void;
}) {
  const [value, setValue] = useState(String(start));
  const n = Number(value);
  const valid = Number.isInteger(n) && n >= 0 && n <= 999_999_999;
  return (
    <form
      className="popover"
      style={{ left: x, top: y }}
      aria-label="Start numbering at"
      onSubmit={(e) => {
        e.preventDefault();
        if (valid) onDone(n);
      }}
      onKeyDown={(e) => e.key === "Escape" && onDone(null)}
    >
      <label>
        Start at
        <input
          autoFocus
          type="number"
          min={0}
          max={999999999}
          value={value}
          onChange={(e) => setValue(e.target.value)}
        />
      </label>
      <div className="row">
        <button className="primary" type="submit" disabled={!valid}>
          Set
        </button>
        <button type="button" onClick={() => onDone(null)}>
          Cancel
        </button>
      </div>
    </form>
  );
}
