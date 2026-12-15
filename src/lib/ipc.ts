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
  | "not-allowed"
  | "link-invalid"
  | "backup-location-invalid"
  | "backup-failed"
  | "backup-needs-key"
  | "secrets-locked"
  | "secrets-unavailable"
  | "library-in-use"
  | "goal-invalid"
  | "io"
  | "internal";

export interface AppError {
  code: ErrorCode;
  message: string;
  detail?: unknown;
}

export type FontId = "literata" | "source-serif-4" | "inter" | "jetbrains-mono";

/** One heading level's style (Phase 2 spec §3). */
export interface HeaderPreset {
  font: FontId | "inherit";
  size_em: number;
  weight: 400 | 600 | 700;
  italic: boolean;
  case: "normal" | "uppercase" | "small-caps";
  space_before_em: number;
  space_after_em: number;
  numbered: boolean;
}

export interface HeaderPresets {
  h1: HeaderPreset;
  h2: HeaderPreset;
  h3: HeaderPreset;
}

export type TreeSort = "manual" | "name" | "modified";

/** What the status bar counts for a selected project or folder. */
export type FolderCount = "sum" | "largest" | "smallest" | "chosen";

export interface TreeState {
  expanded: string[];
  sort: TreeSort;
}

export interface EditorSettings {
  default_font: FontId;
  default_size: number;
  zoom: number;
  words_per_page: number;
  autolink: boolean;
  smart_quotes: boolean;
  focus_dim: boolean;
  typewriter: boolean;
  header_presets: HeaderPresets;
}

/** Scheduled library backups (Phase 3 §3.1). */
export interface BackupSettings {
  enabled: boolean;
  location: string | null;
  hourly: boolean;
  /** Local time, HH:MM. */
  daily_at: string;
  encrypt: boolean;
  recipient: string | null;
  systemd_timer: boolean;
  nagged: boolean;
}

export type Weekday =
  | "monday"
  | "tuesday"
  | "wednesday"
  | "thursday"
  | "friday"
  | "saturday"
  | "sunday";

export type CountMode = "net" | "gross";

/** Goals (Phase 4 §3). */
export interface GoalSettings {
  week_start: Weekday;
  default_count_mode: CountMode;
  count_external_edits: boolean;
  count_drafts: boolean;
  /** `time` is local, HH:MM. */
  reminder: { enabled: boolean; time: string };
  daily_streak_threshold: number;
  show_streaks: boolean;
  /** Pop up a message when a goal is reached. */
  celebrate: boolean;
}

export interface Settings {
  schema_version: number;
  device_id: string;
  library_path: string | null;
  theme: { palette: number; variant: VariantChoice };
  editor: EditorSettings;
  recent_documents: string[];
  layout: {
    left_width: number;
    right_width: number;
    left_collapsed: boolean;
    right_collapsed: boolean;
  };
  /** By library id. */
  tree_state: Record<string, TreeState>;
  view: { show_word_counts: boolean; folder_count: FolderCount };
  backup: BackupSettings;
  goals: GoalSettings;
}

export type DeepPartial<T> = {
  [K in keyof T]?: T[K] extends unknown[]
    ? T[K]
    : T[K] extends object
      ? DeepPartial<T[K]>
      : T[K];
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
  /** ms since the epoch; for a project or folder, the latest in its subtree. */
  modified: number;
  /** For a project or folder: the document chosen to stand for its word count. */
  count_doc?: string | null;
  children: TreeNode[];
}

export interface Renamed {
  node: TreeNode;
  /** A renamed document's new content hash. */
  hash: string | null;
}

export interface TrashItem {
  id: string;
  kind: NodeKind;
  name: string;
  trashed_at: string;
}

/** A copy of editor content that couldn't be saved (Phase 2 §2.6). */
export interface UnsavedMirror {
  id: string;
  library_id: string;
  title: string;
  meta: Meta;
  ast: DocBody;
  base_hash: string;
  saved_at: string;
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
  project_id: string;
  /** Matches are wrapped in MATCH_START and MATCH_END. */
  snippet: string;
}

export const MATCH_START = "\u{E000}";
export const MATCH_END = "\u{E001}";

export interface Rebuilt {
  documents: number;
  ms: number;
}

/** Why a version-history snapshot was taken (Phase 3 §2.1). */
export type HistoryReason =
  | "interval"
  | "close"
  | "before-restore"
  | "before-reload"
  | "before-overwrite"
  | "manual";

export interface HistorySnapshot {
  doc_id: string;
  /** RFC 3339 in UTC, with milliseconds; identifies the snapshot. */
  taken_at: string;
  reason: HistoryReason;
  name: string | null;
  word_count: number;
  size_bytes: number;
}

/** A history list entry, with the words added and removed since the one before. */
export interface HistoryEntry extends HistorySnapshot {
  added: number | null;
  removed: number | null;
}

export interface HistoryVersion extends DocLoad {
  entry: HistorySnapshot;
  markdown: string;
  /** Plain text, for the word diff. */
  text: string;
}

export type BackupKind = "hourly" | "daily" | "pre-restore" | "export";

export interface BackupProblem {
  at: string;
  message: string;
  details: string[];
}

export interface BackupCheck {
  at: string;
  snapshot: string;
  ok: boolean;
  problems: string[];
}

export type TimerUnavailable =
  { reason: "dev-profile" } | { reason: "no-systemd" } | { reason: "no-home" };

export interface BackupStatus {
  enabled: boolean;
  location: string | null;
  running: boolean;
  last_success: string | null;
  /** When a run last found the newest backup matching the library. */
  current_at: string | null;
  overdue: "none" | "amber" | "red";
  unavailable_since: string | null;
  fallback_last: string | null;
  hardlinks: boolean | null;
  problems: BackupProblem[];
  last_verify: BackupCheck | null;
  last_test_restore: BackupCheck | null;
  encrypt: boolean;
  timer: { enabled: boolean; unavailable: TimerUnavailable | null };
  disk_use: number | null;
  snapshots: number;
}

export type LocationCheck =
  | { result: "ok"; same_disk: boolean; hardlinks: boolean }
  | { result: "inside-library" }
  | { result: "not-folder" }
  | { result: "not-writable" };

export type BackupOutcome =
  | { outcome: "disabled" }
  | { outcome: "not-configured" }
  | { outcome: "nothing-to-do" }
  | { outcome: "busy" }
  | { outcome: "unavailable"; fallback: string | null }
  | { outcome: "done"; kind: BackupKind; snapshot: string; retried: boolean }
  | { outcome: "failed"; message: string };

export interface BackupSummary {
  kind: BackupKind;
  created: string;
  documents: number;
  words: number;
  size: number;
}

/** One row of the restore screen's snapshot list. */
export interface SnapshotListed {
  path: string;
  origin: "location" | "fallback" | "file";
  kind: BackupKind;
  at: string;
  encrypted: boolean;
  documents: number | null;
  words: number | null;
  size: number | null;
  check: "verified" | "failed" | "checksum-only" | "unchecked";
}

export interface SnapNode {
  kind: NodeKind;
  id: string | null;
  name: string;
  /** Relative to the snapshot's library folder. */
  rel: string;
  children: SnapNode[];
}

export interface OpenedBackup {
  summary: BackupSummary;
  /** Problems found checking an opened file; shown as a warning. */
  problems: string[];
  tree: SnapNode[];
}

export type RestoreMode = "copy" | "replace";

export interface SecretsStatus {
  ready: boolean;
  kind: "keyring" | "file" | null;
  locked: boolean;
}

/** A `doc-conflict` error carries the version on disk as its detail. */
export type DocConflictDetail = DocLoad;

export type GoalMetric = "words" | "pages" | "publications";
export type GoalPeriod = "week" | "month" | "year";
export type GoalScope =
  { kind: "all" } | { kind: "project"; project_id: string };

/** A goal's definition (Phase 4 §3). Mirrors goals/event.rs. */
export interface Goal {
  id: string;
  metric: GoalMetric;
  period: GoalPeriod;
  /** The first target; later ones are in `target_changes`. */
  target: number;
  scope: GoalScope;
  count_mode: CountMode;
  target_changes: { from_date: string; target: number }[];
  created: string;
  archived: string | null;
}

export type Pace = "ahead" | "on_track" | "behind";

/** Dates are local, YYYY-MM-DD; both ends are included. */
export interface DateRange {
  start: string;
  end: string;
}

export interface GoalPoint extends DateRange {
  progress: number;
  target: number;
}

/** One goal's evaluation (Phase 4 §4.3). Mirrors goals/eval.rs. */
export interface GoalStatus {
  goal: Goal;
  period: DateRange;
  progress: number;
  /** For page goals, the words behind `progress`. */
  words: number | null;
  /** The target in force this period. */
  target: number;
  remaining: number;
  expected_now: number;
  pace: Pace;
  per_day_needed: number | null;
  streak: number;
  met: boolean;
  /** The last 8 periods, oldest first; the current one last. */
  history: GoalPoint[];
}

export interface GoalsStatus {
  today: string;
  writing_streak: number;
  written_today: number;
  goals: GoalStatus[];
}

/** A goal from the editor; no id for a new one. */
export interface GoalInput {
  id: string | null;
  metric: GoalMetric;
  period: GoalPeriod;
  target: number;
  scope: GoalScope;
  count_mode: CountMode | null;
}

/** A manual entry (Phase 4 §5). */
export interface GoalEntry {
  id: string;
  /** `paste`: a paste taken back with "Don't count this paste". */
  kind: "words" | "paste" | "publication";
  ts: string;
  date: string;
  project_id: string;
  delta: number | null;
  title: string | null;
  url: string | null;
  note: string;
}

/** Events from the backend (Phase 1 spec §9) and their payloads. */
export interface LibraryEvents {
  "library://changed": { node_ids: string[] };
  "doc://changed-on-disk": { id: string; hash: string };
  "doc://removed": { id: string };
  /** The inotify watch limit was hit; changes are now polled every 5 s. */
  "library://watch-polling": Record<string, never>;
  /** A backup run finished (Phase 3). */
  "backup://status": { outcome: BackupOutcome };
  /** Goal events were applied, or writing was recorded (Phase 4 §4.4). */
  "goals://changed": Record<string, never>;
  /** One save added more than 5,000 words (Phase 4 §7). */
  /** `date` is the day the paste counted on. */
  "goals://large-paste": { project_id: string; added: number; date: string };
  /** The end-of-day reminder fired (Phase 4 §6). */
  "goals://reminder": { text: string };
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
    docMarkdown: (meta: Meta, ast: DocBody) =>
      send<string>("doc_markdown", { meta, ast }),
    rawToParagraphs: (text: string) =>
      send<string[]>("raw_to_paragraphs", { text }),
    nodeCreate: (parentId: string | null, kind: NodeKind, name: string) =>
      send<TreeNode>("node_create", { parentId, kind, name }),
    nodeRename: (id: string, name: string) =>
      send<Renamed>("node_rename", { id, name }),
    nodeMove: (id: string, newParentId: string, index: number) =>
      send<void>("node_move", { id, newParentId, index }),
    nodeDuplicate: (id: string) => send<TreeNode>("node_duplicate", { id }),
    nodeTrash: (id: string) => send<void>("node_trash", { id }),
    nodeReveal: (id: string) => send<void>("node_reveal", { id }),
    nodeSetCountDoc: (containerId: string, docId: string | null) =>
      send<void>("node_set_count_doc", { containerId, docId }),
    trashList: () => send<TrashItem[]>("trash_list"),
    trashRestore: (id: string) => send<TreeNode>("trash_restore", { id }),
    trashDelete: (id: string) => send<void>("trash_delete", { id }),
    trashEmpty: () => send<number>("trash_empty"),
    projectPresetsGet: (projectId: string) =>
      send<HeaderPresets | null>("project_presets_get", { projectId }),
    projectPresetsSet: (projectId: string, presets: HeaderPresets | null) =>
      send<void>("project_presets_set", { projectId, presets }),
    linkOpen: (url: string) => send<void>("link_open", { url }),
    unsavedWrite: (id: string, content: unknown) =>
      send<void>("unsaved_write", { id, content }),
    unsavedList: () => send<UnsavedMirror[]>("unsaved_list"),
    unsavedDiscard: (id: string) => send<void>("unsaved_discard", { id }),
    historyList: (docId: string) =>
      send<HistoryEntry[]>("history_list", { docId }),
    historyVersion: (docId: string, takenAt: string) =>
      send<HistoryVersion>("history_version", { docId, takenAt }),
    /** Snapshots the file, or `content` when the editor's version is about to be lost. */
    historyTake: (
      docId: string,
      reason: HistoryReason,
      name?: string | null,
      content?: { meta: Meta; ast: DocBody } | null,
    ) =>
      send<HistorySnapshot | null>("history_take", {
        docId,
        reason,
        name: name ?? null,
        meta: content?.meta ?? null,
        ast: content?.ast ?? null,
      }),
    historyRestoreAsNew: (docId: string, takenAt: string) =>
      send<TreeNode>("history_restore_as_new", { docId, takenAt }),
    docPlainText: (meta: Meta, ast: DocBody) =>
      send<string>("doc_plain_text", { meta, ast }),
    /** `today` is the local date, YYYY-MM-DD. */
    goalsStatus: (today: string) =>
      send<GoalsStatus>("goals_status", { today }),
    goalSave: (goal: GoalInput) => send<Goal>("goal_save", { goal }),
    goalPreview: (goal: GoalInput, today: string) =>
      send<number>("goal_preview", { goal, today }),
    goalArchive: (id: string, archived: boolean) =>
      send<Goal>("goal_archive", { id, archived }),
    goalDelete: (id: string) => send<void>("goal_delete", { id }),
    goalsAdjustWords: (delta: number, projectId: string, note: string) =>
      send<void>("goals_adjust_words", { delta, projectId, note }),
    /** "Don't count this paste": off gross goals and the streak too. */
    goalsUncountPaste: (added: number, projectId: string, date: string) =>
      send<void>("goals_uncount_paste", { added, projectId, date }),
    goalsRecordPublication: (p: {
      title: string;
      url: string | null;
      projectId: string;
      date: string;
      note: string;
    }) => send<void>("goals_record_publication", p),
    goalsEntries: () => send<GoalEntry[]>("goals_entries"),
    goalsRevoke: (id: string) => send<void>("goals_revoke", { id }),
    backupStatus: () => send<BackupStatus | null>("backup_status"),
    backupCheckLocation: (path: string) =>
      send<LocationCheck>("backup_check_location", { path }),
    backupSetLocation: (path: string | null) =>
      send<Settings>("backup_set_location", { path }),
    backupNow: (kind: BackupKind | null = null) =>
      send<BackupOutcome>("backup_now", { kind }),
    backupExportZip: (path: string) =>
      send<BackupSummary>("backup_export_zip", { path }),
    backupList: (opened: string[]) =>
      send<SnapshotListed[]>("backup_list", { opened }),
    backupOpen: (path: string, recoveryKey: string | null = null) =>
      send<OpenedBackup>("backup_open", { path, recoveryKey }),
    backupClose: () => send<void>("backup_close"),
    backupRestoreDocument: (rel: string, mode: RestoreMode) =>
      send<TreeNode>("backup_restore_document", { rel, mode }),
    backupRestoreProject: (rel: string, mode: RestoreMode) =>
      send<TreeNode>("backup_restore_project", { rel, mode }),
    backupRestoreFolder: (rel: string, mode: RestoreMode) =>
      send<TreeNode>("backup_restore_folder", { rel, mode }),
    backupRestoreLibrary: () => send<LibraryInfo>("backup_restore_library"),
    backupRestoreInto: () => send<LibraryInfo>("backup_restore_into"),
    backupTimerSet: (enabled: boolean) =>
      send<Settings>("backup_timer_set", { enabled }),
    backupEncryptionEnable: () =>
      send<{ recovery_key: string; settings: Settings }>(
        "backup_encryption_enable",
      ),
    backupEncryptionDisable: () => send<Settings>("backup_encryption_disable"),
    secretsStatus: () => send<SecretsStatus>("secrets_status"),
    secretsUnlock: (passphrase: string) =>
      send<void>("secrets_unlock", { passphrase }),
    logFrontend: (level: "error" | "warn" | "info", message: string) =>
      send<void>("log_frontend", { level, message }),
  };
}

export type Ipc = ReturnType<typeof createIpc>;

export const ipc: Ipc = createIpc(invoke);
