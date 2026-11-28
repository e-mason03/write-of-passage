import { PALETTES } from "../theme/palettes";
import {
  deriveTokens,
  resolveVariant,
  type Variant,
  type VariantChoice,
} from "../theme/tokens";
import { useSettings } from "../settings/context";

const GROUPS = [
  "Monochromatic & neutral",
  "Dark mode friendly",
  "High contrast",
] as const;
const VARIANTS: { value: VariantChoice; label: string }[] = [
  { value: "system", label: "Match system" },
  { value: "dark", label: "Dark" },
  { value: "light", label: "Light" },
];

/** Settings → Appearance (Phase 0 §6). */
export function Appearance({ windowTheme }: { windowTheme: Variant }) {
  const theme = useSettings((s) => s.settings.theme);
  const update = useSettings((s) => s.update);
  const darkOnly = !PALETTES.find((p) => p.id === theme.palette)?.hasLight;

  return (
    <section aria-labelledby="appearance-heading">
      <h3 id="appearance-heading">Palette</h3>
      {GROUPS.map((group) => (
        <div key={group}>
          <p className="muted">{group}</p>
          <div className="palettes">
            {PALETTES.filter((p) => p.group === group).map((p) => {
              const t = deriveTokens(
                p,
                resolveVariant(p, theme.variant, windowTheme),
              );
              return (
                <button
                  key={p.id}
                  className="swatch"
                  aria-pressed={theme.palette === p.id}
                  aria-label={`Palette ${p.id}${p.id === 1 ? " (default)" : ""}`}
                  onClick={() => update({ theme: { palette: p.id } })}
                  style={{ background: t["--wop-bg"], color: t["--wop-text"] }}
                >
                  <span>Palette {p.id}</span>
                  <span
                    className="line"
                    style={{ background: t["--wop-text-muted"], width: "80%" }}
                  />
                  <span>
                    <span
                      className="chip"
                      style={{
                        background: t["--wop-fill"],
                        color: t["--wop-fill-text"],
                      }}
                    >
                      Button
                    </span>{" "}
                    <span
                      style={{
                        color: t["--wop-link"],
                        textDecoration: "underline",
                      }}
                    >
                      link
                    </span>
                  </span>
                </button>
              );
            })}
          </div>
        </div>
      ))}

      <h3>Light or dark</h3>
      <div className="variants" role="radiogroup" aria-label="Light or dark">
        {VARIANTS.map((v) => (
          <label key={v.value}>
            <input
              type="radio"
              name="variant"
              value={v.value}
              checked={theme.variant === v.value}
              disabled={darkOnly}
              onChange={() => update({ theme: { variant: v.value } })}
            />{" "}
            {v.label}
          </label>
        ))}
      </div>
      {darkOnly && (
        <p className="muted">
          Palettes 4–6 are dark only. Their gold, orange and yellow accents are
          tiring as body text, so they have no light version.
        </p>
      )}
    </section>
  );
}
