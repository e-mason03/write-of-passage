import { clampChroma, formatHex, interpolate, oklch, type Color } from "culori";
import { contrastRatio } from "./contrast";
import type { Palette } from "./palettes";

export type Variant = "dark" | "light";
export type VariantChoice = Variant | "system";

export const TOKEN_NAMES = [
  "--wop-bg",
  "--wop-surface",
  "--wop-surface-2",
  "--wop-text",
  "--wop-text-muted",
  "--wop-fill",
  "--wop-fill-text",
  "--wop-link",
  "--wop-focus",
  "--wop-highlight",
  "--wop-border",
] as const;

export type TokenName = (typeof TOKEN_NAMES)[number];
export type Tokens = Record<TokenName, string>;

type Role = TokenName extends `--wop-${infer R}` ? R : never;

/** Minimum contrast for each token pair (Phase 0 spec §7.3). */
export const CONTRAST_RULES: readonly { fg: Role; bg: Role; min: number }[] = [
  { fg: "text", bg: "bg", min: 4.5 },
  { fg: "text", bg: "surface", min: 4.5 },
  { fg: "text", bg: "surface-2", min: 4.5 },
  { fg: "text-muted", bg: "bg", min: 4.5 },
  { fg: "fill-text", bg: "fill", min: 4.5 },
  { fg: "link", bg: "bg", min: 4.5 },
  { fg: "link", bg: "surface", min: 4.5 },
  { fg: "link", bg: "surface-2", min: 4.5 },
  { fg: "focus", bg: "bg", min: 3 },
  { fg: "highlight", bg: "bg", min: 3 },
];

const STEP = 0.01;
const TEXT_MIN = 4.5;
const BORDER_TARGET = 1.6;
const MUTED_MIX = 0.35;
// Starting lightness for the neutral body text of palettes 4–6.
const NEUTRAL_TEXT_L = 0.92;

function hex(c: Color): string {
  const out = formatHex(clampChroma(c, "oklch"));
  if (!out) throw new Error(`Unformattable colour: ${JSON.stringify(c)}`);
  return out.toUpperCase();
}

function shiftLightness(color: string, delta: number): string {
  const c = oklch(color);
  if (!c) throw new Error(`Unparseable colour: ${color}`);
  return hex({ ...c, l: Math.min(1, Math.max(0, c.l + delta)) });
}

/** Steps OKLCH lightness by 0.01 until `color` reaches `min` against `against`. */
function searchLightness(
  color: string,
  against: string,
  min: number,
  direction: 1 | -1,
): string {
  const start = oklch(color);
  if (!start) throw new Error(`Unparseable colour: ${color}`);
  for (let i = 0; i <= 100; i++) {
    const l = start.l + direction * STEP * i;
    if (l < 0 || l > 1) break;
    const candidate = hex({ ...start, l });
    if (contrastRatio(candidate, against) >= min) return candidate;
  }
  throw new Error(`No lightness of ${color} reaches ${min}:1 on ${against}`);
}

function mix(from: string, to: string, t: number): string {
  return hex(interpolate([from, to], "oklab")(t));
}

/** Moves `text` toward `bg` by up to `amount`, keeping at least `min` contrast. */
function mutedText(text: string, bg: string, amount: number, min: number) {
  for (let t = amount; t > 0; t -= STEP) {
    const candidate = mix(text, bg, t);
    if (contrastRatio(candidate, bg) >= min) return candidate;
  }
  return text;
}

function decorativeBorder(text: string, bg: string): string {
  for (let t = 0; t <= 1; t += STEP) {
    const candidate = mix(text, bg, t);
    if (contrastRatio(candidate, bg) <= BORDER_TARGET) return candidate;
  }
  return bg;
}

const hasAccentText = (p: Palette) => p.hasLight;

/** Derives every theme token from a palette (Phase 0 spec §7.2). */
export function deriveTokens(palette: Palette, variant: Variant): Tokens {
  if (variant === "light" && !palette.hasLight) {
    throw new Error(`Palette ${palette.id} has no light variant`);
  }
  const { primary, secondary, accent } = palette;
  const dark = variant === "dark";

  const bg = dark ? primary : accent;
  const surface = shiftLightness(bg, dark ? 0.05 : -0.03);
  const surface2 = shiftLightness(bg, dark ? 0.09 : -0.06);

  const text = !dark
    ? primary
    : hasAccentText(palette)
      ? accent
      : searchLightness(
          hex({ mode: "oklch", l: NEUTRAL_TEXT_L, c: 0, h: 0 }),
          surface2,
          TEXT_MIN,
          1,
        );

  const fillText =
    !dark || contrastRatio(accent, secondary) >= TEXT_MIN ? accent : "#FFFFFF";
  const link = searchLightness(secondary, surface2, TEXT_MIN, dark ? 1 : -1);
  const highlight = !dark ? secondary : hasAccentText(palette) ? link : accent;

  return {
    "--wop-bg": bg,
    "--wop-surface": surface,
    "--wop-surface-2": surface2,
    "--wop-text": text,
    "--wop-text-muted": mutedText(text, bg, MUTED_MIX, TEXT_MIN),
    "--wop-fill": secondary,
    "--wop-fill-text": fillText,
    "--wop-link": link,
    "--wop-focus": link,
    "--wop-highlight": highlight,
    "--wop-border": decorativeBorder(text, bg),
  };
}

export interface ContrastFailure {
  pair: string;
  ratio: number;
  min: number;
}

export function contrastFailures(tokens: Tokens): ContrastFailure[] {
  return CONTRAST_RULES.flatMap(({ fg, bg, min }) => {
    const ratio = contrastRatio(tokens[`--wop-${fg}`], tokens[`--wop-${bg}`]);
    return ratio < min ? [{ pair: `${fg} / ${bg}`, ratio, min }] : [];
  });
}

/** Picks the variant to show. Palettes 4–6 are always dark. */
export function resolveVariant(
  palette: Palette,
  choice: VariantChoice,
  windowTheme: Variant,
): Variant {
  if (!palette.hasLight) return "dark";
  return choice === "system" ? windowTheme : choice;
}

export function applyTokens(
  tokens: Tokens,
  style: Pick<CSSStyleDeclaration, "setProperty">,
): void {
  for (const name of TOKEN_NAMES) style.setProperty(name, tokens[name]);
}
