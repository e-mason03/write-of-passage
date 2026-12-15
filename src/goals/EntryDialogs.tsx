// Manual entries (Phase 4 §5): adjusting words and recording a publication.
import { useState, type ReactNode } from "react";
import { Modal } from "../app/Dialogs";
import { ipc, toAppError, UNSORTED_ID } from "../lib/ipc";
import { localDate, wordDelta } from "./model";
import type { ProjectOption } from "./useGoals";

function ProjectPicker({
  projects,
  value,
  onChange,
}: {
  projects: ProjectOption[];
  value: string;
  onChange: (id: string) => void;
}) {
  return (
    <fieldset className="goal-scope">
      <legend>Project</legend>
      {projects.map((p) => (
        <label key={p.id} className="check">
          <input
            type="radio"
            name="entry-project"
            checked={value === p.id}
            onChange={() => onChange(p.id)}
          />{" "}
          {p.name}
        </label>
      ))}
    </fieldset>
  );
}

function EntryForm({
  title,
  submit,
  onClose,
  onSave,
  children,
}: {
  title: string;
  submit: string;
  onClose: () => void;
  onSave: () => Promise<void>;
  children: ReactNode;
}) {
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  return (
    <Modal title={title} onClose={onClose} closeButton={false}>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          setBusy(true);
          onSave()
            .then(onClose)
            .catch((err) => {
              setError(toAppError(err).message);
              setBusy(false);
            });
        }}
      >
        {children}
        {error && (
          <p className="field-error" role="alert">
            {error}
          </p>
        )}
        <div className="row">
          <button type="submit" className="primary" disabled={busy}>
            {submit}
          </button>
          <button type="button" onClick={onClose}>
            Cancel
          </button>
        </div>
      </form>
    </Modal>
  );
}

export function AdjustWordsDialog({
  projects,
  onClose,
}: {
  projects: ProjectOption[];
  onClose: () => void;
}) {
  const [words, setWords] = useState("");
  const [remove, setRemove] = useState(false);
  const [projectId, setProjectId] = useState(projects[0]?.id ?? UNSORTED_ID);
  const [note, setNote] = useState("");
  return (
    <EntryForm
      title="Adjust words"
      submit="Add entry"
      onClose={onClose}
      onSave={async () => {
        const n = wordDelta(words, remove);
        if (n === null)
          throw {
            code: "goal-invalid",
            message: "Enter a whole number of words, like 300.",
          };
        await ipc.goalsAdjustWords(n, projectId, note);
      }}
    >
      <p className="muted">
        Add words written elsewhere, or take some away, for example after
        pasting in notes.
      </p>
      <label>
        Words
        <input
          type="number"
          min={1}
          step={1}
          inputMode="numeric"
          value={words}
          onChange={(e) => setWords(e.target.value)}
        />
      </label>
      <label className="check">
        <input
          type="checkbox"
          checked={remove}
          onChange={(e) => setRemove(e.target.checked)}
        />{" "}
        Take these words away
      </label>
      <ProjectPicker
        projects={projects}
        value={projectId}
        onChange={setProjectId}
      />
      <label>
        Note
        <input value={note} onChange={(e) => setNote(e.target.value)} />
      </label>
    </EntryForm>
  );
}

export function PublicationDialog({
  projects,
  onClose,
}: {
  projects: ProjectOption[];
  onClose: () => void;
}) {
  const today = localDate();
  const [title, setTitle] = useState("");
  const [url, setUrl] = useState("");
  const [projectId, setProjectId] = useState(projects[0]?.id ?? UNSORTED_ID);
  const [date, setDate] = useState(today);
  return (
    <EntryForm
      title="Record a publication"
      submit="Record"
      onClose={onClose}
      onSave={() =>
        ipc.goalsRecordPublication({
          title,
          url: url.trim() || null,
          projectId,
          date,
          note: "",
        })
      }
    >
      <label>
        Title
        <input
          value={title}
          onChange={(e) => setTitle(e.target.value)}
          aria-label="Publication title"
        />
      </label>
      <label>
        Web address (optional)
        <input
          type="url"
          value={url}
          onChange={(e) => setUrl(e.target.value)}
        />
      </label>
      <label>
        Published on
        <input
          type="date"
          max={today}
          value={date}
          onChange={(e) => setDate(e.target.value)}
        />
      </label>
      <ProjectPicker
        projects={projects}
        value={projectId}
        onChange={setProjectId}
      />
    </EntryForm>
  );
}
