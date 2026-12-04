import { describe, expect, it } from "vitest";
import { isQuitKey } from "./quit";

const key = (k: string, mods: Partial<KeyboardEvent> = {}) =>
  ({
    key: k,
    ctrlKey: false,
    shiftKey: false,
    altKey: false,
    metaKey: false,
    ...mods,
  }) as KeyboardEvent;

describe("isQuitKey", () => {
  it("is Ctrl+Q, whatever the case", () => {
    expect(isQuitKey(key("q", { ctrlKey: true }))).toBe(true);
    expect(isQuitKey(key("Q", { ctrlKey: true }))).toBe(true);
  });

  it("leaves Ctrl+Shift+Q (Quote) and other combinations alone", () => {
    expect(isQuitKey(key("Q", { ctrlKey: true, shiftKey: true }))).toBe(false);
    expect(isQuitKey(key("q", { ctrlKey: true, altKey: true }))).toBe(false);
    expect(isQuitKey(key("q", { ctrlKey: true, metaKey: true }))).toBe(false);
    expect(isQuitKey(key("q"))).toBe(false);
  });
});
