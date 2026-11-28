import type { Variant } from "../theme/tokens";
import { useSettings } from "../settings/context";
import { Appearance } from "./Appearance";
import { Modal } from "./Dialogs";
import { HeadingsSettings } from "./HeadingsSettings";

export type SettingsTab = "appearance" | "editor" | "headings";

const TABS: { id: SettingsTab; label: string }[] = [
  { id: "appearance", label: "Appearance" },
  { id: "editor", label: "Editor" },
  { id: "headings", label: "Headings" },
];

export function SettingsDialog({
  windowTheme,
  tab,
  projectId,
  projectName,
  onTab,
  onClose,
}: {
  windowTheme: Variant;
  tab: SettingsTab;
  projectId: string | null;
  projectName: string | null;
  onTab: (t: SettingsTab) => void;
  onClose: () => void;
}) {
  return (
    <Modal title="Settings" onClose={onClose}>
      <div className="tabs" role="tablist" aria-label="Settings sections">
        {TABS.map((t) => (
          <button
            key={t.id}
            role="tab"
            aria-selected={tab === t.id}
            onClick={() => onTab(t.id)}
          >
            {t.label}
          </button>
        ))}
      </div>
      <div role="tabpanel" aria-label={TABS.find((t) => t.id === tab)?.label}>
        {tab === "appearance" && <Appearance windowTheme={windowTheme} />}
        {tab === "editor" && <EditorSettingsPanel />}
        {tab === "headings" && (
          <HeadingsSettings projectId={projectId} projectName={projectName} />
        )}
      </div>
    </Modal>
  );
}

function EditorSettingsPanel() {
  const editor = useSettings((s) => s.settings.editor);
  const update = useSettings((s) => s.update);
  const error = useSettings((s) => s.error);
  const toggle = (
    key: "autolink" | "smart_quotes" | "focus_dim" | "typewriter",
    label: string,
  ) => (
    <label className="check">
      <input
        type="checkbox"
        checked={editor[key]}
        onChange={(e) => void update({ editor: { [key]: e.target.checked } })}
      />{" "}
      {label}
    </label>
  );
  return (
    <section aria-labelledby="editor-heading">
      <h3 id="editor-heading">Writing</h3>
      {toggle("smart_quotes", "Smart quotes (“ ” ‘ ’)")}
      {toggle("autolink", "Turn typed web addresses into links")}
      <h3>Focus mode</h3>
      {toggle("focus_dim", "Dim everything but the current paragraph")}
      {toggle(
        "typewriter",
        "Typewriter scrolling (keep the current line centred)",
      )}
      <h3>Pages</h3>
      <label>
        Words per page{" "}
        <input
          type="number"
          min={50}
          max={2000}
          step={10}
          value={editor.words_per_page}
          onChange={(e) => {
            const v = Number(e.target.value);
            if (Number.isInteger(v) && v >= 50 && v <= 2000)
              void update({ editor: { words_per_page: v } });
          }}
        />
      </label>
      <p className="muted">
        Pages in the status bar and page goals are words divided by this. 250 is
        standard manuscript format.
      </p>
      {error && (
        <p className="field-error" role="alert">
          {error.message}
        </p>
      )}
    </section>
  );
}
