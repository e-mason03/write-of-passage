import { describe, expect, it } from "vitest";
import { contrastRatio, relativeLuminance } from "./contrast";
import { PALETTES, type Palette } from "./palettes";
import {
  CONTRAST_RULES,
  applyTokens,
  contrastFailures,
  deriveTokens,
  resolveVariant,
  type Variant,
} from "./tokens";

const variantsOf = (p: Palette): Variant[] =>
  p.hasLight ? ["dark", "light"] : ["dark"];

describe("contrast", () => {
  it("computes WCAG relative luminance", () => {
    expect(relativeLuminance("#000000")).toBe(0);
    expect(relativeLuminance("#FFFFFF")).toBeCloseTo(1, 10);
  });

  it("computes the contrast ratio in either order", () => {
    expect(contrastRatio("#000000", "#FFFFFF")).toBeCloseTo(21, 5);
    expect(contrastRatio("#FFFFFF", "#000000")).toBeCloseTo(21, 5);
    expect(contrastRatio("#777777", "#777777")).toBeCloseTo(1, 10);
  });

  it("rejects malformed colours", () => {
    expect(() => relativeLuminance("purple")).toThrow();
    expect(() => relativeLuminance("#12345")).toThrow();
  });
});

describe("palettes (plan §3.5)", () => {
  it("has the nine palettes, with palettes 4–6 dark only", () => {
    expect(PALETTES.map((p) => p.id)).toEqual([1, 2, 3, 4, 5, 6, 7, 8, 9]);
    for (const p of PALETTES) {
      expect(p.hasLight).toBe(![4, 5, 6].includes(p.id));
    }
  });

  // The plan's design rules depend on these measurements.
  it("keeps purple too faint for text on the dark backgrounds", () => {
    for (const p of PALETTES) {
      expect(contrastRatio(p.secondary, p.primary)).toBeLessThan(4.5);
    }
  });

  it("keeps palette 5's orange on purple at about 2.9:1", () => {
    const p5 = PALETTES[4];
    expect(contrastRatio(p5.accent, p5.secondary)).toBeCloseTo(2.9, 1);
  });
});

describe("deriveTokens", () => {
  for (const p of PALETTES) {
    for (const v of variantsOf(p)) {
      it(`meets every contrast minimum for palette ${p.id} (${v})`, () => {
        expect(contrastFailures(deriveTokens(p, v))).toEqual([]);
      });
    }
  }

  it("uses the palette colours directly where the spec says so", () => {
    const p1 = PALETTES[0];
    const dark = deriveTokens(p1, "dark");
    expect(dark["--wop-bg"]).toBe(p1.primary);
    expect(dark["--wop-text"]).toBe(p1.accent);
    expect(dark["--wop-fill"]).toBe(p1.secondary);
    expect(dark["--wop-fill-text"]).toBe(p1.accent);
    expect(dark["--wop-focus"]).toBe(dark["--wop-link"]);
    expect(dark["--wop-highlight"]).toBe(dark["--wop-link"]);

    const light = deriveTokens(p1, "light");
    expect(light["--wop-bg"]).toBe(p1.accent);
    expect(light["--wop-text"]).toBe(p1.primary);
    expect(light["--wop-highlight"]).toBe(p1.secondary);
  });

  it("puts white text on palette 5's purple fills", () => {
    expect(deriveTokens(PALETTES[4], "dark")["--wop-fill-text"]).toBe(
      "#FFFFFF",
    );
  });

  it("keeps the accent for highlights and a neutral body text in palettes 4–6", () => {
    for (const p of PALETTES.slice(3, 6)) {
      const t = deriveTokens(p, "dark");
      expect(t["--wop-highlight"]).toBe(p.accent);
      expect(t["--wop-text"]).not.toBe(p.accent);
      const [r, g, b] = [1, 3, 5].map((i) =>
        parseInt(t["--wop-text"].slice(i, i + 2), 16),
      );
      expect(Math.max(r, g, b) - Math.min(r, g, b)).toBeLessThanOrEqual(1);
    }
  });

  it("derives a darker link colour for palette 3's light variant", () => {
    const p3 = PALETTES[2];
    const t = deriveTokens(p3, "light");
    expect(t["--wop-link"]).not.toBe(p3.secondary);
    expect(
      contrastRatio(t["--wop-link"], t["--wop-surface-2"]),
    ).toBeGreaterThanOrEqual(4.5);
  });

  it("raises surfaces slightly above the background", () => {
    const t = deriveTokens(PALETTES[0], "dark");
    const bg = relativeLuminance(t["--wop-bg"]);
    const s1 = relativeLuminance(t["--wop-surface"]);
    const s2 = relativeLuminance(t["--wop-surface-2"]);
    expect(bg).toBeLessThan(s1);
    expect(s1).toBeLessThan(s2);
  });

  it("keeps the border decorative, at about 1.6:1", () => {
    for (const p of PALETTES) {
      for (const v of variantsOf(p)) {
        const t = deriveTokens(p, v);
        const ratio = contrastRatio(t["--wop-border"], t["--wop-bg"]);
        expect(ratio).toBeGreaterThanOrEqual(1.5);
        expect(ratio).toBeLessThanOrEqual(1.7);
      }
    }
  });

  it("is repeatable", () => {
    expect(deriveTokens(PALETTES[2], "light")).toEqual(
      deriveTokens(PALETTES[2], "light"),
    );
  });

  it("rejects a light variant for a dark-only palette", () => {
    expect(() => deriveTokens(PALETTES[3], "light")).toThrow();
  });
});

describe("contrastFailures", () => {
  it("flags a deliberately broken palette", () => {
    const broken: Palette = {
      id: 99,
      group: "Monochromatic & neutral",
      primary: "#1A1A1A",
      secondary: "#7B1FA2",
      accent: "#3A3A3A",
      hasLight: true,
    };
    const failures = contrastFailures(deriveTokens(broken, "dark"));
    expect(failures.map((f) => f.pair)).toContain("text / bg");
  });

  it("covers every pair in the spec table", () => {
    expect(CONTRAST_RULES.map((r) => `${r.fg} / ${r.bg}`)).toEqual([
      "text / bg",
      "text / surface",
      "text / surface-2",
      "text-muted / bg",
      "fill-text / fill",
      "link / bg",
      "link / surface",
      "link / surface-2",
      "focus / bg",
      "highlight / bg",
    ]);
  });
});

describe("resolveVariant", () => {
  it("follows the window theme for the system choice", () => {
    expect(resolveVariant(PALETTES[0], "system", "dark")).toBe("dark");
    expect(resolveVariant(PALETTES[0], "system", "light")).toBe("light");
  });

  it("honours an explicit choice", () => {
    expect(resolveVariant(PALETTES[0], "light", "dark")).toBe("light");
    expect(resolveVariant(PALETTES[0], "dark", "light")).toBe("dark");
  });

  it("always uses dark for palettes 4–6", () => {
    for (const p of PALETTES.slice(3, 6)) {
      expect(resolveVariant(p, "light", "light")).toBe("dark");
      expect(resolveVariant(p, "system", "light")).toBe("dark");
    }
  });
});

describe("applyTokens", () => {
  it("sets every token as a CSS custom property", () => {
    const set = new Map<string, string>();
    const style = { setProperty: (k: string, v: string) => set.set(k, v) };
    const tokens = deriveTokens(PALETTES[0], "dark");
    applyTokens(tokens, style);
    expect(Object.fromEntries(set)).toEqual(tokens);
  });
});
