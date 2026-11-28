export const MIN_PANEL = 160;
export const MAX_PANEL = 640;

export function clampPanel(width: number): number {
  return Math.min(MAX_PANEL, Math.max(MIN_PANEL, Math.round(width)));
}

/** Ctrl+\ toggles the left panel and Ctrl+Shift+\ the right one (Phase 0 §6). */
export function panelShortcut(e: KeyboardEvent): "left" | "right" | null {
  if (!e.ctrlKey || e.altKey || e.metaKey) return null;
  if (e.key !== "\\" && e.key !== "|") return null;
  return e.shiftKey ? "right" : "left";
}
