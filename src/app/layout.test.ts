import { describe, expect, it } from "vitest";
import { MAX_PANEL, MIN_PANEL, clampPanel, panelShortcut } from "./layout";

const key = (k: string, mods: Partial<KeyboardEvent> = {}) =>
  ({
    key: k,
    ctrlKey: false,
    shiftKey: false,
    altKey: false,
    metaKey: false,
    ...mods,
  }) as KeyboardEvent;

describe("clampPanel", () => {
  it("keeps panel widths within the allowed range", () => {
    expect(clampPanel(10)).toBe(MIN_PANEL);
    expect(clampPanel(5000)).toBe(MAX_PANEL);
    expect(clampPanel(300.6)).toBe(301);
  });
});

describe("panelShortcut", () => {
  it("maps Ctrl+\\ to the left panel and Ctrl+Shift+\\ to the right", () => {
    expect(panelShortcut(key("\\", { ctrlKey: true }))).toBe("left");
    expect(panelShortcut(key("|", { ctrlKey: true, shiftKey: true }))).toBe(
      "right",
    );
    expect(panelShortcut(key("\\", { ctrlKey: true, shiftKey: true }))).toBe(
      "right",
    );
  });

  it("ignores other keys and modifiers", () => {
    expect(panelShortcut(key("\\"))).toBeNull();
    expect(panelShortcut(key("b", { ctrlKey: true }))).toBeNull();
    expect(
      panelShortcut(key("\\", { ctrlKey: true, altKey: true })),
    ).toBeNull();
  });
});
