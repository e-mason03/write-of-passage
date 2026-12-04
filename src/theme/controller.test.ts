import { describe, expect, it } from "vitest";
import { startThemeController, type WindowThemeSource } from "./controller";
import { PALETTES } from "./palettes";
import { deriveTokens } from "./tokens";

function fakeSource(initial: "dark" | "light") {
  let listener: ((t: "dark" | "light") => void) | null = null;
  const source: WindowThemeSource = {
    current: async () => initial,
    onChange: async (fn) => {
      listener = fn;
      return () => (listener = null);
    },
  };
  return { source, change: (t: "dark" | "light") => listener?.(t) };
}

function fakeStyle() {
  const props = new Map<string, string>();
  return { props, setProperty: (k: string, v: string) => props.set(k, v) };
}

describe("startThemeController", () => {
  it("follows the window theme for the system choice, including live changes", async () => {
    const { source, change } = fakeSource("dark");
    const style = fakeStyle();
    const ctl = await startThemeController(source, style);
    ctl.set({ palette: 1, variant: "system" });
    expect(style.props.get("--wop-bg")).toBe(PALETTES[0].primary);
    change("light");
    expect(style.props.get("--wop-bg")).toBe(PALETTES[0].accent);
    expect(ctl.resolved()).toBe("light");
  });

  it("ignores the window theme for an explicit choice", async () => {
    const { source, change } = fakeSource("dark");
    const style = fakeStyle();
    const ctl = await startThemeController(source, style);
    ctl.set({ palette: 3, variant: "light" });
    change("dark");
    expect(Object.fromEntries(style.props)).toEqual({
      ...deriveTokens(PALETTES[2], "light"),
      "color-scheme": "light",
    });
  });

  it("sets color-scheme so native controls match the variant", async () => {
    const { source, change } = fakeSource("light");
    const style = fakeStyle();
    const ctl = await startThemeController(source, style);
    ctl.set({ palette: 1, variant: "system" });
    expect(style.props.get("color-scheme")).toBe("light");
    change("dark");
    expect(style.props.get("color-scheme")).toBe("dark");
  });

  it("keeps palettes 4–6 dark", async () => {
    const { source } = fakeSource("light");
    const style = fakeStyle();
    const ctl = await startThemeController(source, style);
    ctl.set({ palette: 5, variant: "light" });
    expect(style.props.get("--wop-bg")).toBe(PALETTES[4].primary);
  });

  it("falls back to dark when the window theme can't be read", async () => {
    const style = fakeStyle();
    const ctl = await startThemeController(
      { current: async () => null, onChange: async () => () => {} },
      style,
    );
    ctl.set({ palette: 1, variant: "system" });
    expect(ctl.resolved()).toBe("dark");
  });

  it("reports the window theme and resolved variant on every change", async () => {
    const { source, change } = fakeSource("dark");
    const seen: string[] = [];
    const ctl = await startThemeController(source, fakeStyle(), (w, r) =>
      seen.push(`${w}/${r}`),
    );
    ctl.set({ palette: 4, variant: "system" });
    change("light");
    expect(seen).toEqual(["dark/dark", "light/dark"]);
  });

  it("stops listening when stopped", async () => {
    const { source, change } = fakeSource("dark");
    const style = fakeStyle();
    const ctl = await startThemeController(source, style);
    ctl.set({ palette: 1, variant: "system" });
    ctl.stop();
    change("light");
    expect(style.props.get("--wop-bg")).toBe(PALETTES[0].primary);
  });
});
