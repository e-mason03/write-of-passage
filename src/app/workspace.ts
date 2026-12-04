// What the window is showing: the open document, the tree, panels and notices.
import { createContext, useContext } from "react";
import { useStore } from "zustand";
import { createStore } from "zustand/vanilla";
import {
  toAppError,
  type Ipc,
  type TrashItem,
  type TreeNode,
  type UnsavedMirror,
} from "../lib/ipc";
import type { SaveState } from "../editor/autosave";
import type { DocBody } from "../storage/ast";
import { UndoStack } from "../library/undo";

export interface EditorStatus {
  words: number;
  chars: number;
  /** Words in the selection, when there is one. */
  selectedWords: number | null;
  save: SaveState;
}

export interface EditorHooks {
  flush: () => Promise<boolean>;
  renamed: (id: string, title: string, hash: string | null) => void;
  /** "Save a version now" (Phase 3 §2.2). */
  snapshot: (name?: string) => Promise<boolean>;
  /** "Restore this version" over the open document. */
  restoreVersion: (ast: DocBody) => Promise<boolean>;
  /** The open document's plain text, for the history diff. */
  currentText: () => Promise<string>;
}

export interface NoticeAction {
  label: string;
  run: () => void;
}

export interface Notice {
  text: string;
  detail?: string;
  action?: NoticeAction;
}

/** What the right-hand panel shows. */
export type RightPanel = "goals" | "history";

export interface WorkspaceState {
  tree: TreeNode[];
  trash: TrashItem[];
  openId: string | null;
  /** A search to highlight in the document being opened. */
  openQuery: string | null;
  /** Whether opening moves the keyboard focus into the editor. */
  openFocus: boolean;
  /** Counts opens, so opening the open document again still highlights and focuses. */
  openSeq: number;
  selectedId: string | null;
  /** A project or folder focused in the tree; the status bar shows its count until the editor is used. */
  statusFolder: string | null;
  /** The keyboard shortcuts list (Ctrl+/). */
  shortcutsOpen: boolean;
  focusMode: boolean;
  rightPanel: RightPanel;
  searchOpen: boolean;
  quickOpen: boolean;
  settings: {
    tab: "appearance" | "editor" | "headings" | "backups" | "goals";
    projectId: string | null;
  } | null;
  notice: Notice | null;
  status: EditorStatus | null;
  /** Unsaved changes from the last session, to put back in the editor. */
  restore: UnsavedMirror | null;
  /** Set by the editor so tree operations can save it or tell it about a rename. */
  editorHooks: EditorHooks | null;
  undo: UndoStack;
  refresh: () => Promise<void>;
  open: (id: string | null, query?: string | null, focus?: boolean) => void;
  /** A status-bar notice; one with an action stays up longer. */
  notify: (text: string, detail?: string, action?: NoticeAction) => void;
  /** Version history in the right panel, or back to Goals (Ctrl+Shift+H). */
  toggleHistory: () => void;
  set: (patch: Partial<WorkspaceState>) => void;
}

const NOTICE_MS = 5000;
const ACTION_NOTICE_MS = 15_000;

export function createWorkspace(ipc: Ipc) {
  let noticeTimer: ReturnType<typeof setTimeout> | null = null;
  return createStore<WorkspaceState>((set, get) => ({
    tree: [],
    trash: [],
    openId: null,
    openQuery: null,
    openFocus: true,
    openSeq: 0,
    selectedId: null,
    statusFolder: null,
    shortcutsOpen: false,
    focusMode: false,
    rightPanel: "goals",
    searchOpen: false,
    quickOpen: false,
    settings: null,
    notice: null,
    status: null,
    restore: null,
    editorHooks: null,
    undo: new UndoStack(),
    refresh: async () => {
      // Separately, so one failing doesn't leave the other stale.
      const [tree, trash] = await Promise.allSettled([
        ipc.libraryTree(),
        ipc.trashList(),
      ]);
      if (tree.status === "fulfilled") set({ tree: tree.value });
      set({ trash: trash.status === "fulfilled" ? trash.value : [] });
      const failed = [tree, trash].find((r) => r.status === "rejected");
      if (failed) get().notify(toAppError(failed.reason).message);
    },
    open: (id, query = null, focus = true) =>
      set({
        openId: id,
        openQuery: query,
        openFocus: focus,
        openSeq: get().openSeq + 1,
        selectedId: id ?? get().selectedId,
      }),
    notify: (text, detail, action) => {
      if (noticeTimer) clearTimeout(noticeTimer);
      const used = action && {
        label: action.label,
        run: () => {
          if (noticeTimer) clearTimeout(noticeTimer);
          set({ notice: null });
          action.run();
        },
      };
      set({ notice: { text, detail, action: used } });
      noticeTimer = setTimeout(
        () => set({ notice: null }),
        action ? ACTION_NOTICE_MS : NOTICE_MS,
      );
    },
    toggleHistory: () =>
      set({
        rightPanel: get().rightPanel === "history" ? "goals" : "history",
        focusMode: false,
      }),
    set: (patch) => set(patch),
  }));
}

export type WorkspaceApi = ReturnType<typeof createWorkspace>;

export const WorkspaceContext = createContext<WorkspaceApi | null>(null);

export function useWorkspaceApi(): WorkspaceApi {
  const ws = useContext(WorkspaceContext);
  if (!ws) throw new Error("useWorkspace needs a WorkspaceContext provider");
  return ws;
}

export function useWorkspace<T>(select: (s: WorkspaceState) => T): T {
  return useStore(useWorkspaceApi(), select);
}
