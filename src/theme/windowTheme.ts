import { getCurrentWindow } from "@tauri-apps/api/window";
import type { WindowThemeSource } from "./controller";

/** Tauri's window theme, which follows the XDG portal's colour scheme (tao 0.37.3+). */
export const tauriWindowTheme: WindowThemeSource = {
  current: () => getCurrentWindow().theme(),
  onChange: (fn) =>
    getCurrentWindow().onThemeChanged(({ payload }) => fn(payload)),
};
