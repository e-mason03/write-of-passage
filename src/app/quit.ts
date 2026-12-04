// Ctrl+Q quits. Ctrl+Shift+Q is Quote, so it doesn't.
export function isQuitKey(e: KeyboardEvent): boolean {
  return (
    e.ctrlKey &&
    !e.shiftKey &&
    !e.altKey &&
    !e.metaKey &&
    e.key.toLowerCase() === "q"
  );
}
