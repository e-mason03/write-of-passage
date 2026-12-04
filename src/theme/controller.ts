import { paletteById } from "./palettes";
import {
  applyTokens,
  deriveTokens,
  resolveVariant,
  type Variant,
  type VariantChoice,
} from "./tokens";

/** Where the desktop's light/dark preference comes from (Tauri's window theme). */
export interface WindowThemeSource {
  current: () => Promise<Variant | null>;
  onChange: (fn: (theme: Variant) => void) => Promise<() => void>;
}

export interface ThemeChoice {
  palette: number;
  variant: VariantChoice;
}

/** Applies the theme tokens, following the window theme for the system choice. */
export async function startThemeController(
  source: WindowThemeSource,
  style: Pick<CSSStyleDeclaration, "setProperty">,
  onRender?: (windowTheme: Variant, resolved: Variant) => void,
) {
  // Read once at startup; the portal read can block, so later changes come from events.
  let windowTheme: Variant =
    (await source.current().catch(() => null)) ?? "dark";
  let choice: ThemeChoice | null = null;
  let resolved: Variant = "dark";

  const render = () => {
    if (!choice) return;
    const palette = paletteById(choice.palette);
    resolved = resolveVariant(palette, choice.variant, windowTheme);
    applyTokens(deriveTokens(palette, resolved), style);
    // Native controls (select menus, scrollbars) follow this, not the tokens.
    style.setProperty("color-scheme", resolved);
    onRender?.(windowTheme, resolved);
  };

  const unlisten = await source.onChange((theme) => {
    windowTheme = theme;
    render();
  });

  return {
    set(next: ThemeChoice) {
      choice = next;
      render();
    },
    resolved: () => resolved,
    stop: unlisten,
  };
}
