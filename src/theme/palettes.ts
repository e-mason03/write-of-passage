export type PaletteGroup =
  "Monochromatic & neutral" | "Dark mode friendly" | "High contrast";

export interface Palette {
  id: number;
  group: PaletteGroup;
  primary: string;
  secondary: string;
  accent: string;
  hasLight: boolean;
}

/** The nine built-in palettes, exactly as in plan §3.5. */
// prettier-ignore
export const PALETTES: readonly Palette[] = [
  { id: 1, group: "Monochromatic & neutral", primary: "#1A1A1A", secondary: "#7B1FA2", accent: "#F5F5F5", hasLight: true },
  { id: 2, group: "Monochromatic & neutral", primary: "#0D0D0D", secondary: "#6A0DAD", accent: "#E8E8E8", hasLight: true },
  { id: 3, group: "Monochromatic & neutral", primary: "#212121", secondary: "#8E24AA", accent: "#D0D0D0", hasLight: true },
  { id: 4, group: "Dark mode friendly", primary: "#0A0A0A", secondary: "#4A148C", accent: "#FFD700", hasLight: false },
  { id: 5, group: "Dark mode friendly", primary: "#121212", secondary: "#5E35B1", accent: "#FF6F00", hasLight: false },
  { id: 6, group: "Dark mode friendly", primary: "#0F0F0F", secondary: "#673AB7", accent: "#FFF59D", hasLight: false },
  { id: 7, group: "High contrast", primary: "#000000", secondary: "#9C27B0", accent: "#FFFFFF", hasLight: true },
  { id: 8, group: "High contrast", primary: "#050505", secondary: "#8E24AA", accent: "#E0E0E0", hasLight: true },
  { id: 9, group: "High contrast", primary: "#111111", secondary: "#7B1FA2", accent: "#FAFAFA", hasLight: true },
];

export const DEFAULT_PALETTE_ID = 1;

export function paletteById(id: number): Palette {
  return PALETTES.find((p) => p.id === id) ?? PALETTES[0];
}
