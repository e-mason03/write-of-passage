import { createStore } from "zustand/vanilla";
import {
  toAppError,
  type AppError,
  type Ipc,
  type Settings,
  type SettingsPatch,
} from "../lib/ipc";

export interface SettingsState {
  settings: Settings;
  error: AppError | null;
  update: (patch: SettingsPatch) => Promise<void>;
  /** Settings a command returned after saving them itself. */
  replace: (settings: Settings) => void;
}

export function createSettingsStore(ipc: Ipc, initial: Settings) {
  return createStore<SettingsState>((set) => ({
    settings: initial,
    error: null,
    update: async (patch) => {
      try {
        set({ settings: await ipc.settingsUpdate(patch), error: null });
      } catch (e) {
        set({ error: toAppError(e) });
      }
    },
    replace: (settings) => set({ settings, error: null }),
  }));
}

export type SettingsStoreApi = ReturnType<typeof createSettingsStore>;
