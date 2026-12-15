import type { FolderCount } from "../lib/ipc";
import type { Variant } from "../theme/tokens";
import { useSettings } from "../settings/context";
import { BackupsPanel } from "../backup/BackupsPanel";
import { GoalsSettings } from "../goals/GoalsSettings";
import { Appearance } from "./Appearance";
import { Modal } from "./Dialogs";
import { HeadingsSettings } from "./HeadingsSettings";

export type SettingsTab =
  "appearance" | "editor" | "headings" | "backups" | "goals";

const TABS: { id: SettingsTab; label: string }[] = [
  { id: "appearance", label: "Appearance" },
  { id: "editor", label: "Editor" },
  { id: "headings", label: "Headings" },
  { id: "backups", label: "Backups" },
  { id: "goals", label: "Goals" },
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
        {tab === "backups" && <BackupsPanel />}
        {tab === "goals" && <GoalsSettings />}
      </div>
    </Modal>
  );
}

const FOLDER_RULES: { value: FolderCount; label: string }[] = [
  { value: "sum", label: "The sum of all its documents" },
  { value: "largest", label: "Its largest document" },
  { value: "smallest", label: "Its smallest document" },
  {
    value: "chosen",
    label:
      "A document you choose (a document's context menu → Count this for …)",
  },
];

function EditorSettingsPanel() {
  const editor = useSettings((s) => s.settings.editor);
  const update = useSettings((s) => s.update);
  const error = useSettings((s) => s.error);
  const folderCount = useSettings((s) => s.settings.view.folder_count);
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
      <h3>Folder word count</h3>
      <p className="muted">
        What the status bar shows when a project or folder is selected in the
        tree.
      </p>
      <div role="radiogroup" aria-label="Folder word count">
        {FOLDER_RULES.map((r) => (
          <label key={r.value} className="check">
            <input
              type="radio"
              name="folder-count"
              checked={folderCount === r.value}
              onChange={() => void update({ view: { folder_count: r.value } })}
            />{" "}
            {r.label}
          </label>
        ))}
      </div>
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
