// Settings → Headings (Phase 2 spec §3): the three presets with a live sample.
import { useEffect, useState, type CSSProperties } from "react";
import {
  DEFAULT_PRESETS,
  FONT_IDS,
  FONT_LABELS,
  presetVars,
} from "../editor/presets";
import {
  ipc,
  toAppError,
  type HeaderPreset,
  type HeaderPresets,
} from "../lib/ipc";
import { useSettings } from "../settings/context";

const LEVELS = ["h1", "h2", "h3"] as const;

export function HeadingsSettings({
  projectId,
  projectName,
}: {
  projectId: string | null;
  projectName: string | null;
}) {
  const appPresets = useSettings((s) => s.settings.editor.header_presets);
  const update = useSettings((s) => s.update);
  const [projectOnly, setProjectOnly] = useState(false);
  const [projectPresets, setProjectPresets] = useState<HeaderPresets | null>(
    null,
  );
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!projectId) return;
    ipc
      .projectPresetsGet(projectId)
      .then((p) => {
        setProjectPresets(p);
        setProjectOnly(p !== null);
      })
      .catch((e) => setError(toAppError(e).message));
  }, [projectId]);

  const presets = projectOnly ? (projectPresets ?? appPresets) : appPresets;

  const save = (next: HeaderPresets) => {
    setError(null);
    if (projectOnly && projectId) {
      setProjectPresets(next);
      ipc
        .projectPresetsSet(projectId, next)
        .catch((e) => setError(toAppError(e).message));
    } else void update({ editor: { header_presets: next } });
  };

  const change = (
    level: (typeof LEVELS)[number],
    patch: Partial<HeaderPreset>,
  ) => save({ ...presets, [level]: { ...presets[level], ...patch } });

  return (
    <section aria-labelledby="headings-heading">
      <h3 id="headings-heading">Heading styles</h3>
      {projectId && (
        <label className="check">
          <input
            type="checkbox"
            checked={projectOnly}
            onChange={(e) => {
              const on = e.target.checked;
              setProjectOnly(on);
              const next = on ? (projectPresets ?? appPresets) : null;
              setProjectPresets(next);
              ipc
                .projectPresetsSet(projectId, next)
                .catch((err) => setError(toAppError(err).message));
            }}
          />{" "}
          Use for this project only{projectName ? ` (${projectName})` : ""}
        </label>
      )}
      <div className="presets">
        {LEVELS.map((level, i) => {
          const h = presets[level];
          return (
            <fieldset key={level}>
              <legend>Heading {i + 1}</legend>
              <label>
                Font
                <select
                  value={h.font}
                  onChange={(e) =>
                    change(level, {
                      font: e.target.value as HeaderPreset["font"],
                    })
                  }
                >
                  <option value="inherit">Same as the document</option>
                  {FONT_IDS.map((f) => (
                    <option key={f} value={f}>
                      {FONT_LABELS[f]}
                    </option>
                  ))}
                </select>
              </label>
              <label>
                Size (em)
                <input
                  type="number"
                  min={0.75}
                  max={4}
                  step={0.05}
                  value={h.size_em}
                  onChange={(e) => {
                    const v = Number(e.target.value);
                    if (v >= 0.75 && v <= 4) change(level, { size_em: v });
                  }}
                />
              </label>
              <label>
                Weight
                <select
                  value={h.weight}
                  onChange={(e) =>
                    change(level, {
                      weight: Number(e.target.value) as HeaderPreset["weight"],
                    })
                  }
                >
                  <option value={400}>Regular</option>
                  <option value={600}>Semibold</option>
                  <option value={700}>Bold</option>
                </select>
              </label>
              <label>
                Case
                <select
                  value={h.case}
                  onChange={(e) =>
                    change(level, {
                      case: e.target.value as HeaderPreset["case"],
                    })
                  }
                >
                  <option value="normal">As typed</option>
                  <option value="uppercase">Uppercase</option>
                  <option value="small-caps">Small caps</option>
                </select>
              </label>
              <label>
                Space before (em)
                <input
                  type="number"
                  min={0}
                  max={4}
                  step={0.1}
                  value={h.space_before_em}
                  onChange={(e) => {
                    const v = Number(e.target.value);
                    if (v >= 0 && v <= 4) change(level, { space_before_em: v });
                  }}
                />
              </label>
              <label>
                Space after (em)
                <input
                  type="number"
                  min={0}
                  max={4}
                  step={0.1}
                  value={h.space_after_em}
                  onChange={(e) => {
                    const v = Number(e.target.value);
                    if (v >= 0 && v <= 4) change(level, { space_after_em: v });
                  }}
                />
              </label>
              <label className="check">
                <input
                  type="checkbox"
                  checked={h.italic}
                  onChange={(e) => change(level, { italic: e.target.checked })}
                />{" "}
                Italic
              </label>
              <label className="check">
                <input
                  type="checkbox"
                  checked={h.numbered}
                  onChange={(e) =>
                    change(level, { numbered: e.target.checked })
                  }
                />{" "}
                Numbered
              </label>
            </fieldset>
          );
        })}
      </div>
      <button onClick={() => save(DEFAULT_PRESETS)}>Reset to defaults</button>
      {error && (
        <p className="field-error" role="alert">
          {error}
        </p>
      )}
      <h3>Sample</h3>
      <div
        className="heading-sample doc"
        style={
          {
            "--doc-font": '"Literata", serif',
            "--doc-size": "16px",
            ...presetVars(presets),
          } as CSSProperties
        }
      >
        <h1>A first-level heading</h1>
        <p>Body text follows each heading at the document's size.</p>
        <h2>A second-level heading</h2>
        <h3>A third-level heading</h3>
        <p>More body text.</p>
      </div>
    </section>
  );
}
