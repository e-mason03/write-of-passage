import { invoke } from "@tauri-apps/api/core";
import type { DocBody, Meta } from "../storage/ast";
import type { VariantChoice } from "../theme/tokens";

// Mirrors the Rust types in src-tauri/src (settings.rs, library.rs, error.rs,
// storage/service.rs). The AST types are generated in src/storage/ast.ts.

export type ErrorCode =
  | "library-not-found"
  | "library-format-too-new"
  | "library-invalid"
  | "library-exists"
  | "settings-invalid"
  | "library-not-open"
  | "doc-not-found"
  | "doc-conflict"
  | "name-invalid"
  | "io"
  | "internal";

export interface AppError {
  code: ErrorCode;
  message: string;
  detail?: unknown;
}

export type FontId = "literata" | "source-serif-4" | "inter" | "jetbrains-mono";

export interface Settings {
  schema_version: number;
  device_id: string;
  library_path: string | null;
  theme: { palette: number; variant: VariantChoice };
  editor: { default_font: FontId; default_size: number; zoom: number };
  recent_documents: string[];
  layout: {
    left_width: number;
    right_width: number;
    left_collapsed: boolean;
    right_collapsed: boolean;
  };
}

export type DeepPartial<T> = {
  [K in keyof T]?: T[K] extends object ? DeepPartial<T[K]> : T[K];
};
export type SettingsPatch = DeepPartial<
  Omit<Settings, "device_id" | "schema_version">
>;

export interface LibraryInfo {
  library_id: string;
  path: string;
  name: string;
}

export type FolderState = "missing" | "empty" | "has-files" | "library";

export type SettingsWarning =
  | { kind: "corrupt"; backup: string }
  | { kind: "invalid-values"; keys: string[] }
  | { kind: "newer-schema"; version: number };

export interface Startup {
  settings: Settings;
  warnings: SettingsWarning[];
  library: LibraryInfo | null;
  library_error: AppError | null;
  default_library_path: string | null;
}

export type NodeKind = "project" | "folder" | "document";

export interface TreeNode {
  id: string;
  kind: NodeKind;
  name: string;
  /** For a project or folder, the sum over its subtree. */
  word_count: number;
  children: TreeNode[];
}

export interface DocLoad {
  meta: Meta;
  ast: DocBody;
  /** Content hash at load time; pass it back to `docSave` as `baseHash`. */
  hash: string;
  word_count: number;
}

export interface DocSaved {
  hash: string;
  word_count: number;
  written: boolean;
}

export interface SearchHit {
  id: string;
  title: string;
  /** Matches are wrapped in [ and ]. */
  snippet: string;
}

export interface Rebuilt {
  documents: number;
  ms: number;
}

/** A `doc-conflict` error carries the version on disk as its detail. */
export type DocConflictDetail = DocLoad;

/** Events from the backend (Phase 1 spec §9) and their payloads. */
export interface LibraryEvents {
  "library://changed": { node_ids: string[] };
  "doc://changed-on-disk": { id: string; hash: string };
  "doc://removed": { id: string };
  /** The inotify watch limit was hit; changes are now polled every 5 s. */
  "library://watch-polling": Record<string, never>;
}

export const UNSORTED_ID = "00000000-0000-0000-0000-000000000000";

export function isAppError(value: unknown): value is AppError {
  return (
    typeof value === "object" &&
    value !== null &&
    typeof (value as AppError).code === "string" &&
    typeof (value as AppError).message === "string"
  );
}

/** Normalizes any rejection into an AppError. Raw text never reaches the UI. */
export function toAppError(value: unknown): AppError {
  if (isAppError(value)) return value;
  return {
    code: "internal",
    message: "Something went wrong. See the log for details.",
  };
}

type Invoke = (cmd: string, args?: Record<string, unknown>) => Promise<unknown>;

export function createIpc(call: Invoke) {
  const send = async <T>(
    cmd: string,
    args?: Record<string, unknown>,
  ): Promise<T> => {
    try {
      return (await call(cmd, args)) as T;
    } catch (e) {
      throw toAppError(e);
    }
  };
  return {
    startup: () => send<Startup>("app_startup"),
    settingsGet: () => send<Settings>("settings_get"),
    settingsUpdate: (patch: SettingsPatch) =>
      send<Settings>("settings_update", { patch }),
    libraryInspect: (path: string) =>
      send<FolderState>("library_inspect", { path }),
    libraryOpen: (path: string) => send<LibraryInfo>("library_open", { path }),
    libraryCreate: (path: string) =>
      send<LibraryInfo>("library_create", { path }),
    libraryTree: () => send<TreeNode[]>("library_tree"),
    docLoad: (id: string) => send<DocLoad>("doc_load", { id }),
    docSave: (
      id: string,
      meta: Meta,
      ast: DocBody,
      baseHash: string,
      dirty: boolean,
    ) => send<DocSaved>("doc_save", { id, meta, ast, baseHash, dirty }),
    docCreate: (parentId: string, title: string) =>
      send<TreeNode>("doc_create", { parentId, title }),
    search: (query: string, limit = 50) =>
      send<SearchHit[]>("search", { query, limit }),
    indexRebuild: () => send<Rebuilt>("index_rebuild"),
    logFrontend: (level: "error" | "warn" | "info", message: string) =>
      send<void>("log_frontend", { level, message }),
  };
}

export type Ipc = ReturnType<typeof createIpc>;

export const ipc: Ipc = createIpc(invoke);
