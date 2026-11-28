import { describe, expect, it } from "vitest";
import { forwardErrors } from "./log";

function fakeTarget() {
  const listeners: Record<string, ((e: Event) => void)[]> = {};
  return {
    addEventListener(type: string, fn: (e: Event) => void) {
      (listeners[type] ??= []).push(fn);
    },
    emit: (type: string, e: object) =>
      listeners[type]?.forEach((f) => f(e as Event)),
  };
}

describe("forwardErrors", () => {
  it("sends console.error, uncaught errors and rejections to the backend", () => {
    const sent: [string, string][] = [];
    const original: unknown[][] = [];
    const fakeConsole = { error: (...a: unknown[]) => original.push(a) };
    const target = fakeTarget();
    forwardErrors((level, message) => sent.push([level, message]), {
      console: fakeConsole,
      target,
    });

    fakeConsole.error("Failed:", new Error("bad thing"));
    target.emit("error", { message: "Uncaught TypeError: x is undefined" });
    target.emit("unhandledrejection", { reason: new Error("lost promise") });

    expect(original).toHaveLength(1);
    expect(sent).toEqual([
      ["error", "Failed: Error: bad thing"],
      ["error", "Uncaught TypeError: x is undefined"],
      ["error", "Unhandled rejection: Error: lost promise"],
    ]);
  });

  it("never throws if sending fails", () => {
    const target = fakeTarget();
    const fakeConsole = { error: (..._args: unknown[]) => {} };
    forwardErrors(
      () => {
        throw new Error("ipc down");
      },
      { console: fakeConsole, target },
    );
    expect(() => fakeConsole.error("x")).not.toThrow();
  });
});
