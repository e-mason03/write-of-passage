import { listen } from "@tauri-apps/api/event";
import type { LibraryEvents } from "./ipc";

/** Subscribes to a backend event. Returns a function that unsubscribes. */
export function onEvent<K extends keyof LibraryEvents>(
  name: K,
  handler: (payload: LibraryEvents[K]) => void,
): () => void {
  let stop: (() => void) | null = null;
  let cancelled = false;
  listen<LibraryEvents[K]>(name, (e) => handler(e.payload))
    .then((un) => {
      if (cancelled) un();
      else stop = un;
    })
    .catch(() => {});
  return () => {
    cancelled = true;
    stop?.();
  };
}
