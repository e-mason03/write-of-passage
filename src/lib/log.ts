type Send = (level: "error", message: string) => unknown;

interface Targets {
  console: { error: (...args: unknown[]) => void };
  target: { addEventListener(type: string, fn: (e: Event) => void): void };
}

const describe = (v: unknown): string =>
  v instanceof Error ? `${v.name}: ${v.message}` : String(v);

/** Forwards console.error, uncaught errors and rejections to the backend log. */
export function forwardErrors(
  send: Send,
  { console: c, target }: Targets,
): void {
  const safeSend = (message: string) => {
    try {
      const result = send("error", message);
      if (result instanceof Promise) result.catch(() => {});
    } catch {
      // Logging must never break the app.
    }
  };
  const original = c.error.bind(c);
  c.error = (...args: unknown[]) => {
    original(...args);
    safeSend(args.map(describe).join(" "));
  };
  target.addEventListener("error", (e) =>
    safeSend((e as Partial<ErrorEvent>).message ?? "Unknown error"),
  );
  target.addEventListener("unhandledrejection", (e) =>
    safeSend(
      `Unhandled rejection: ${describe((e as Partial<PromiseRejectionEvent>).reason)}`,
    ),
  );
}
