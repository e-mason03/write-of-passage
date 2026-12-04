// The open document (Phase 2 spec §2.6): loading, autosave, the unsaved
// mirror, and changes made on disk while it's open.
import type { Editor } from "@tiptap/core";
import { EditorState, TextSelection } from "@tiptap/pm/state";
import {
  UNSORTED_ID,
  isAppError,
  type AppError,
  type DocLoad,
  type HistoryReason,
  type Ipc,
  type UnsavedMirror,
} from "../lib/ipc";
import type { DocBody, Meta } from "../storage/ast";
import {
  fromProseMirror,
  toProseMirror,
  type PMNode,
} from "../storage/prosemirror";
import { Autosaver, type SaveState } from "./autosave";

export type Conflict = { kind: "changed"; disk: DocLoad } | { kind: "removed" };

export interface SessionView {
  id: string | null;
  meta: Meta;
  save: SaveState;
  conflict: Conflict | null;
}

export interface SessionDeps {
  ipc: Ipc;
  libraryId: string;
  onChange: (view: SessionView) => void;
}

const emptyMeta: Meta = {
  id: null,
  title: null,
  font: null,
  size: null,
  created: null,
  last_device: null,
  extra: [],
};

/** Replaces the editor's document without an undo step or a dirty flag. */
export function resetContent(
  editor: Editor,
  json: PMNode,
  cursor?: number,
): void {
  const doc = editor.schema.nodeFromJSON(json);
  const state = EditorState.create({ doc, plugins: editor.state.plugins });
  const pos = Math.min(cursor ?? 1, doc.content.size);
  editor.view.updateState(
    state.apply(state.tr.setSelection(TextSelection.near(doc.resolve(pos)))),
  );
}

/** Where the cursor is, as a top-level block index and an offset into it. */
function cursorSpot(editor: Editor): { index: number; offset: number } {
  const { head } = editor.state.selection;
  const $head = editor.state.doc.resolve(head);
  const index = $head.depth ? $head.index(0) : 0;
  return { index, offset: $head.depth ? head - $head.before(1) : 0 };
}

function cursorAt(
  editor: Editor,
  spot: { index: number; offset: number },
): number {
  const { doc } = editor.state;
  let pos = 0;
  for (let i = 0; i < Math.min(spot.index, doc.childCount - 1); i++)
    pos += doc.child(i).nodeSize;
  const block = doc.child(Math.min(spot.index, doc.childCount - 1));
  return pos + Math.min(spot.offset, block.nodeSize - 1);
}

export class DocSession {
  id: string | null = null;
  private meta: Meta = emptyMeta;
  private baseHash = "";
  private mirrored = false;
  private state: SaveState = { kind: "saved" };
  private conflict: Conflict | null = null;
  private autosaver: Autosaver;

  constructor(
    private editor: Editor,
    private deps: SessionDeps,
  ) {
    this.autosaver = this.makeAutosaver();
  }

  get dirty(): boolean {
    return this.autosaver.dirty;
  }

  get view(): SessionView {
    return {
      id: this.id,
      meta: this.meta,
      save: this.state,
      conflict: this.conflict,
    };
  }

  private makeAutosaver() {
    return new Autosaver({
      save: () => this.save(),
      onState: (s) => {
        this.state = s;
        if (s.kind === "conflict") this.onSaveConflict(s.error);
        this.emit();
      },
      onFailure: () => void this.mirror(),
    });
  }

  private emit() {
    this.deps.onChange(this.view);
  }

  private body(): DocBody {
    const doc = fromProseMirror(this.editor.getJSON() as PMNode, this.meta);
    return { blocks: doc.blocks, footnotes: doc.footnotes };
  }

  /** Opens a document, saving the current one first. */
  async open(id: string): Promise<DocLoad> {
    await this.close();
    const loaded = await this.deps.ipc.docLoad(id);
    this.id = id;
    this.show(loaded, 1);
    return loaded;
  }

  private show(loaded: DocLoad, cursor?: number) {
    this.meta = loaded.meta;
    this.baseHash = loaded.hash;
    this.conflict = null;
    resetContent(this.editor, toProseMirror(loaded.ast), cursor);
    this.autosaver.markClean();
    this.emit();
  }

  /** Saves and forgets the current document, with a `close` snapshot. */
  async close(): Promise<boolean> {
    if (!this.id) return true;
    const id = this.id;
    const ok = this.conflict ? false : await this.autosaver.flush();
    if (ok) await this.take("close", id);
    this.autosaver.dispose();
    this.autosaver = this.makeAutosaver();
    this.id = null;
    this.meta = emptyMeta;
    this.conflict = null;
    this.state = { kind: "saved" };
    return ok;
  }

  /** Saves before the window closes, then takes a `close` snapshot. */
  async flushForQuit(): Promise<boolean> {
    if (!this.id) return true;
    const id = this.id;
    const ok = !this.conflict && (await this.autosaver.flush());
    if (ok) await this.take("close", id);
    return ok;
  }

  /** Call on every editor change to the document. */
  changed(): void {
    if (this.id) this.autosaver.changed();
  }

  flush(): Promise<boolean> {
    return this.autosaver.flush();
  }

  /** Font and base size from the document settings popover. */
  setMeta(patch: Partial<Pick<Meta, "font" | "size">>): void {
    this.meta = { ...this.meta, ...patch };
    this.emit();
    this.changed();
  }

  /** After the tree renamed this document's file. */
  renamed(title: string, hash: string | null): void {
    this.meta = { ...this.meta, title };
    if (hash) this.baseHash = hash;
    this.emit();
  }

  private async save(): Promise<void> {
    const id = this.id;
    if (!id) return;
    const saved = await this.deps.ipc.docSave(
      id,
      this.meta,
      this.body(),
      this.baseHash,
      true,
    );
    if (id !== this.id) return;
    this.baseHash = saved.hash;
    if (this.mirrored) {
      this.mirrored = false;
      await this.deps.ipc.unsavedDiscard(id).catch(() => {});
    }
  }

  /** A copy of what couldn't be saved, offered for recovery on the next launch. */
  private async mirror() {
    if (!this.id) return;
    try {
      await this.deps.ipc.unsavedWrite(this.id, {
        id: this.id,
        library_id: this.deps.libraryId,
        title: this.meta.title ?? "Untitled",
        meta: this.meta,
        ast: this.body(),
        base_hash: this.baseHash,
        saved_at: new Date().toISOString(),
      });
      this.mirrored = true;
    } catch {
      // Already failing to write; the retry keeps trying the real file.
    }
  }

  private onSaveConflict(error: AppError) {
    const disk = error.detail as DocLoad | undefined;
    if (disk) this.conflict = { kind: "changed", disk };
  }

  /** `doc://changed-on-disk` for this document. */
  async changedOnDisk(hash: string): Promise<void> {
    if (!this.id || hash === this.baseHash) return;
    const disk = await this.deps.ipc.docLoad(this.id);
    if (disk.hash === this.baseHash) return;
    if (!this.autosaver.dirty && !this.conflict) {
      // Keep the cursor at the same block and offset.
      const spot = cursorSpot(this.editor);
      this.show(disk);
      this.editor.commands.setTextSelection(cursorAt(this.editor, spot));
      return;
    }
    this.conflict = { kind: "changed", disk };
    this.autosaver.pause();
    this.emit();
  }

  /** `doc://removed` for this document. */
  removed(): void {
    if (!this.id) return;
    this.conflict = { kind: "removed" };
    this.autosaver.pause();
    this.emit();
  }

  /** Conflict: discard my changes and show the disk version. */
  async reload(): Promise<void> {
    if (!this.id) return;
    await this.take("before-reload", this.id, null, {
      meta: this.meta,
      ast: this.body(),
    });
    const spot = cursorSpot(this.editor);
    const disk = await this.deps.ipc.docLoad(this.id);
    this.show(disk);
    this.editor.commands.setTextSelection(cursorAt(this.editor, spot));
    this.autosaver.resume();
  }

  /** Conflict: overwrite the disk version with mine. */
  async keepMine(): Promise<boolean> {
    if (this.conflict?.kind !== "changed") return false;
    if (this.id) await this.take("before-overwrite", this.id);
    this.baseHash = this.conflict.disk.hash;
    this.conflict = null;
    this.autosaver.resume();
    this.autosaver.changed();
    return this.autosaver.flush();
  }

  /**
   * A version-history snapshot (Phase 3 §2.2). Failures are logged, never
   * shown: a missed snapshot mustn't get in the way of writing.
   */
  private async take(
    reason: HistoryReason,
    id: string,
    name?: string | null,
    content?: { meta: Meta; ast: DocBody },
  ): Promise<void> {
    const args: Parameters<Ipc["historyTake"]> = [id, reason];
    if (name !== undefined || content) args.push(name ?? null);
    if (content) args.push(content);
    try {
      await this.deps.ipc.historyTake(...args);
    } catch (e) {
      void this.deps.ipc
        .logFrontend?.("warn", `history snapshot failed: ${String(e)}`)
        .catch(() => {});
    }
  }

  /** "Save a version now": saves first so the snapshot has the latest text. */
  async snapshot(reason: HistoryReason, name?: string): Promise<boolean> {
    if (!this.id || this.conflict) return false;
    const id = this.id;
    if (!(await this.autosaver.flush())) return false;
    await this.deps.ipc.historyTake(
      ...((name === undefined
        ? [id, reason]
        : [id, reason, name]) as Parameters<Ipc["historyTake"]>),
    );
    return true;
  }

  /**
   * "Restore this version": a `before-restore` snapshot, then the old content
   * replaces the editor's as an ordinary edit, so undo works (spec §2.4).
   */
  async restoreVersion(ast: DocBody): Promise<boolean> {
    if (!this.id || this.conflict) return false;
    const id = this.id;
    if (!(await this.autosaver.flush())) return false;
    await this.take("before-restore", id);
    if (id !== this.id) return false;
    this.editor.commands.setContent(toProseMirror(ast), { emitUpdate: true });
    this.changed();
    return true;
  }

  /** The editor's plain text, for the history panel's word diff. */
  currentText(): Promise<string> {
    return this.deps.ipc.docPlainText(this.meta, this.body());
  }

  /** The two canonical Markdown texts, for the side-by-side diff. */
  async compare(): Promise<{ mine: string; disk: string }> {
    if (this.conflict?.kind !== "changed") return { mine: "", disk: "" };
    const { disk } = this.conflict;
    const [mine, theirs] = await Promise.all([
      this.deps.ipc.docMarkdown(this.meta, this.body()),
      this.deps.ipc.docMarkdown(disk.meta, disk.ast),
    ]);
    return { mine, disk: theirs };
  }

  /**
   * Puts back content that couldn't be saved before the app closed. It's saved
   * against the version it was based on, so a newer file on disk is a conflict.
   * If the document is gone, it's saved as a new one in Unsorted.
   */
  async restore(mirror: UnsavedMirror): Promise<void> {
    try {
      await this.open(mirror.id);
    } catch (e) {
      if (!isAppError(e) || e.code !== "doc-not-found") throw e;
      this.id = mirror.id;
      this.meta = mirror.meta;
      resetContent(this.editor, toProseMirror(mirror.ast));
      await this.saveAsNew(UNSORTED_ID);
      await this.deps.ipc.unsavedDiscard(mirror.id).catch(() => {});
      return;
    }
    this.meta = mirror.meta;
    this.baseHash = mirror.base_hash;
    resetContent(this.editor, toProseMirror(mirror.ast));
    this.mirrored = true;
    this.emit();
    this.changed();
  }

  /** Removed on disk: write the editor's content to a new file in `parentId`. */
  async saveAsNew(parentId: string): Promise<void> {
    const body = this.body();
    const created = await this.deps.ipc.docCreate(
      parentId,
      this.meta.title ?? "Untitled",
    );
    const fresh = await this.deps.ipc.docLoad(created.id);
    const meta: Meta = {
      ...this.meta,
      id: created.id,
      created: fresh.meta.created,
    };
    const saved = await this.deps.ipc.docSave(
      created.id,
      meta,
      body,
      fresh.hash,
      true,
    );
    this.id = created.id;
    this.meta = meta;
    this.baseHash = saved.hash;
    this.conflict = null;
    this.autosaver.markClean();
    this.autosaver.resume();
    this.emit();
  }
}
