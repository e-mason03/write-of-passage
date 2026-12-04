import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useState } from "react";
import {
  ipc,
  toAppError,
  type AppError,
  type LibraryInfo,
  type SettingsWarning,
  type Startup,
} from "../lib/ipc";
import { forwardErrors } from "../lib/log";
import { SettingsContext } from "../settings/context";
import { createSettingsStore, type SettingsStoreApi } from "../settings/store";
import { startThemeController } from "../theme/controller";
import type { Variant } from "../theme/tokens";
import { tauriWindowTheme } from "../theme/windowTheme";
import { LibraryPicker } from "./LibraryPicker";
import { isQuitKey } from "./quit";
import { Shell } from "./Shell";

let forwarding = false;

function warningText(w: SettingsWarning): string {
  switch (w.kind) {
    case "corrupt":
      return `Your settings file couldn't be read, so the defaults are in use. The old file was kept as ${w.backup}.`;
    case "invalid-values":
      return `Some settings had invalid values and were reset: ${w.keys.join(", ")}.`;
    case "newer-schema":
      return "Your settings were saved by a newer version of Write of Passage. Settings it added are kept but not used.";
  }
}

export function App() {
  const [boot, setBoot] = useState<{
    startup: Startup;
    store: SettingsStoreApi;
  } | null>(null);
  const [fatal, setFatal] = useState<AppError | null>(null);
  const [library, setLibrary] = useState<LibraryInfo | null>(null);
  const [windowTheme, setWindowTheme] = useState<Variant>("dark");

  // Open maximized every time. This runs after the window-state plugin restores
  // the last size, which the restore button still returns to.
  useEffect(() => {
    getCurrentWindow()
      .maximize()
      .catch(() => {});
  }, []);

  // Ctrl+Q closes the window the same way its close button does, so the
  // editor still saves first.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!isQuitKey(e)) return;
      e.preventDefault();
      void getCurrentWindow().close();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  useEffect(() => {
    if (!forwarding) {
      forwarding = true;
      forwardErrors(ipc.logFrontend, { console, target: window });
    }
    ipc
      .startup()
      .then((startup) => {
        setBoot({ startup, store: createSettingsStore(ipc, startup.settings) });
        setLibrary(startup.library);
      })
      .catch((e) => setFatal(toAppError(e)));
  }, []);

  useEffect(() => {
    if (!boot) return;
    let stop = () => {};
    let unsubscribe = () => {};
    let cancelled = false;
    startThemeController(
      tauriWindowTheme,
      document.documentElement.style,
      (w) => setWindowTheme(w),
    ).then((ctl) => {
      if (cancelled) return ctl.stop();
      stop = ctl.stop;
      ctl.set(boot.store.getState().settings.theme);
      unsubscribe = boot.store.subscribe((s, prev) => {
        if (s.settings.theme !== prev.settings.theme) ctl.set(s.settings.theme);
      });
    });
    return () => {
      cancelled = true;
      stop();
      unsubscribe();
    };
  }, [boot]);

  if (fatal)
    return (
      <p className="error" role="alert">
        {fatal.message}
      </p>
    );
  if (!boot) return null;

  return (
    <SettingsContext.Provider value={boot.store}>
      {boot.startup.warnings.map((w) => (
        <p key={w.kind} className="error" role="alert">
          {warningText(w)}
        </p>
      ))}
      {library ? (
        <Shell library={library} windowTheme={windowTheme} />
      ) : (
        <LibraryPicker
          defaultPath={boot.startup.default_library_path}
          initialError={boot.startup.library_error}
          onOpened={setLibrary}
        />
      )}
    </SettingsContext.Provider>
  );
}
