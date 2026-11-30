// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { onEscape } from "./escape";

const press = (key = "Escape") =>
  document.body.dispatchEvent(
    new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }),
  );

describe("onEscape", () => {
  const offs: (() => void)[] = [];
  afterEach(() => offs.splice(0).forEach((off) => off()));

  it("closes the dialog wherever focus is", () => {
    const close = vi.fn();
    offs.push(onEscape(close));
    press();
    expect(close).toHaveBeenCalledOnce();
  });

  it("closes only the topmost dialog", () => {
    const below = vi.fn();
    const top = vi.fn();
    offs.push(onEscape(below), onEscape(top));
    press();
    expect(top).toHaveBeenCalledOnce();
    expect(below).not.toHaveBeenCalled();
  });

  it("goes back to the one below once the top one is gone", () => {
    const below = vi.fn();
    offs.push(onEscape(below));
    onEscape(vi.fn())();
    press();
    expect(below).toHaveBeenCalledOnce();
  });

  it("ignores other keys and stops listening when removed", () => {
    const close = vi.fn();
    onEscape(close)();
    press();
    offs.push(onEscape(close));
    press("a");
    expect(close).not.toHaveBeenCalled();
  });

  it("keeps Esc from reaching the rest of the app", () => {
    offs.push(onEscape(vi.fn()));
    const app = vi.fn();
    window.addEventListener("keydown", app);
    press();
    window.removeEventListener("keydown", app);
    expect(app).not.toHaveBeenCalled();
  });
});
