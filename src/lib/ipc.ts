import { invoke } from "@tauri-apps/api/core";
import type { VariantChoice } from "../theme/tokens";

// Mirrors the Rust types in src-tauri/src (settings.rs, library.rs, error.rs).

export type ErrorCode =
  | "library-not-found"
  | "library-format-too-new"
  | "library-invalid"
  | "library-exists"
  | "settings-invalid"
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
    logFrontend: (level: "error" | "warn" | "info", message: string) =>
      send<void>("log_frontend", { level, message }),
  };
}

export type Ipc = ReturnType<typeof createIpc>;

export const ipc: Ipc = createIpc(invoke);
