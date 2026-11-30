import { describe, expect, it } from "vitest";
import { DEFAULT_PRESETS, FONT_STACKS, presetVars } from "./presets";

describe("presetVars", () => {
  it("turns the defaults into CSS variables", () => {
    const v = presetVars(DEFAULT_PRESETS);
    expect(v["--h1-font"]).toBe("var(--doc-font)");
    expect(v["--h1-size"]).toBe("2em");
    expect(v["--h1-weight"]).toBe("700");
    expect(v["--h2-size"]).toBe("1.5em");
    expect(v["--h2-weight"]).toBe("600");
    expect(v["--h3-style"]).toBe("italic");
    expect(v["--h1-style"]).toBe("normal");
    expect(v["--h1-transform"]).toBe("none");
    expect(v["--h1-variant"]).toBe("normal");
    expect(v["--h1-space-before"]).toBe("1.2em");
    expect(v["--h1-number"]).toBe("none");
  });

  it("maps fonts, case and spacing", () => {
    const v = presetVars({
      ...DEFAULT_PRESETS,
      h2: {
        ...DEFAULT_PRESETS.h2,
        font: "inter",
        case: "uppercase",
        space_after_em: 0.25,
      },
      h3: { ...DEFAULT_PRESETS.h3, case: "small-caps" },
    });
    expect(v["--h2-font"]).toBe(FONT_STACKS.inter);
    expect(v["--h2-transform"]).toBe("uppercase");
    expect(v["--h2-space-after"]).toBe("0.25em");
    expect(v["--h3-variant"]).toBe("small-caps");
    expect(v["--h3-transform"]).toBe("none");
  });

  it("numbers 1., 1.1 and 1.1.1, counting only numbered levels", () => {
    const all = {
      h1: { ...DEFAULT_PRESETS.h1, numbered: true },
      h2: { ...DEFAULT_PRESETS.h2, numbered: true },
      h3: { ...DEFAULT_PRESETS.h3, numbered: true },
    };
    const v = presetVars(all);
    expect(v["--h1-number"]).toBe('counter(h1) ". "');
    expect(v["--h2-number"]).toBe('counter(h1) "." counter(h2) " "');
    expect(v["--h3-number"]).toBe(
      'counter(h1) "." counter(h2) "." counter(h3) " "',
    );
    const lower = presetVars({
      ...all,
      h1: { ...all.h1, numbered: false },
    });
    expect(lower["--h1-number"]).toBe("none");
    expect(lower["--h2-number"]).toBe('counter(h2) ". "');
  });
});
