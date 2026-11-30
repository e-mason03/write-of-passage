// Esc closes the topmost dialog, wherever focus is, before the app sees the key.
const stack: (() => void)[] = [];

function onKey(e: KeyboardEvent) {
  const top = stack[stack.length - 1];
  if (e.key !== "Escape" || !top) return;
  e.preventDefault();
  e.stopPropagation();
  top();
}

/** Registers a dialog's close; returns the function that removes it. */
export function onEscape(close: () => void): () => void {
  if (stack.length === 0) window.addEventListener("keydown", onKey, true);
  stack.push(close);
  return () => {
    const i = stack.lastIndexOf(close);
    if (i >= 0) stack.splice(i, 1);
    if (stack.length === 0) window.removeEventListener("keydown", onKey, true);
  };
}
