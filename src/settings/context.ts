import { createContext, useContext } from "react";
import { useStore } from "zustand";
import type { SettingsState, SettingsStoreApi } from "./store";

export const SettingsContext = createContext<SettingsStoreApi | null>(null);

export function useSettings<T>(select: (s: SettingsState) => T): T {
  const store = useContext(SettingsContext);
  if (!store) throw new Error("useSettings needs a SettingsContext provider");
  return useStore(store, select);
}
