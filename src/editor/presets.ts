// Header presets (Phase 2 spec §3) as CSS variables for the editor's headings.
import type { FontId, HeaderPreset, HeaderPresets } from "../lib/ipc";

export const FONT_STACKS: Record<FontId, string> = {
  literata: '"Literata", serif',
  "source-serif-4": '"Source Serif 4", serif',
  inter: '"Inter", sans-serif',
  "jetbrains-mono": '"JetBrains Mono", monospace',
};

export const FONT_LABELS: Record<FontId, string> = {
  literata: "Literata",
  "source-serif-4": "Source Serif 4",
  inter: "Inter",
  "jetbrains-mono": "JetBrains Mono",
};

export const FONT_IDS = Object.keys(FONT_STACKS) as FontId[];
export const BASE_SIZES = [14, 16, 18, 20, 24] as const;

const base: HeaderPreset = {
  font: "inherit",
  size_em: 1,
  weight: 600,
  italic: false,
  case: "normal",
  space_before_em: 1,
  space_after_em: 0.4,
  numbered: false,
};

/** Mirrors `HeaderPresets::default()` in src-tauri/src/settings.rs. */
export const DEFAULT_PRESETS: HeaderPresets = {
  h1: { ...base, size_em: 2, weight: 700, space_before_em: 1.2 },
  h2: { ...base, size_em: 1.5 },
  h3: {
    ...base,
    size_em: 1.2,
    italic: true,
    space_before_em: 0.9,
    space_after_em: 0.3,
  },
};

const LEVELS = ["h1", "h2", "h3"] as const;

export function presetVars(p: HeaderPresets): Record<string, string> {
  const out: Record<string, string> = {};
  LEVELS.forEach((level, i) => {
    const h = p[level];
    out[`--${level}-font`] =
      h.font === "inherit" ? "var(--doc-font)" : FONT_STACKS[h.font];
    out[`--${level}-size`] = `${h.size_em}em`;
    out[`--${level}-weight`] = String(h.weight);
    out[`--${level}-style`] = h.italic ? "italic" : "normal";
    out[`--${level}-transform`] = h.case === "uppercase" ? "uppercase" : "none";
    out[`--${level}-variant`] =
      h.case === "small-caps" ? "small-caps" : "normal";
    out[`--${level}-space-before`] = `${h.space_before_em}em`;
    out[`--${level}-space-after`] = `${h.space_after_em}em`;
    // Presentation only: the numbers are never written to the file.
    const counters = LEVELS.slice(0, i + 1)
      .filter((l) => p[l].numbered)
      .map((l) => `counter(${l})`);
    out[`--${level}-number`] = !h.numbered
      ? "none"
      : counters.length === 1
        ? `${counters[0]} ". "`
        : `${counters.join(' "." ')} " "`;
  });
  return out;
}
