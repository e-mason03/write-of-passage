import { useEditorState, type Editor } from "@tiptap/react";
import { BubbleMenu } from "@tiptap/react/menus";
import { NodeSelection } from "@tiptap/pm/state";
import { useEffect, useRef, useState } from "react";
import type { FontId } from "../lib/ipc";
import {
  BLOCK_STYLES,
  applyBlockStyle,
  blockStyleAt,
  disabledStyles,
  type BlockStyle,
} from "./blockStyle";
import { insertFootnote } from "./extensions/footnotes";
import { currentSize, setSize, type SizeStep } from "./extensions/size";
import { BASE_SIZES, FONT_IDS, FONT_LABELS, FONT_STACKS } from "./presets";

const FOOTNOTE = "insert-footnote";

/** The slim bar above the document: block style, document settings, focus mode. */
export function Toolbar({
  editor,
  font,
  size,
  notice,
  onFont,
  onSize,
  onFocusMode,
  historyShown,
  onHistory,
}: {
  editor: Editor;
  font: FontId;
  size: number;
  notice: string | null;
  onFont: (f: FontId) => void;
  onSize: (s: number) => void;
  onFocusMode: () => void;
  /** History is in the right panel, so the button switches back to Goals. */
  historyShown: boolean;
  onHistory: () => void;
}) {
  const state = useEditorState({
    editor,
    selector: ({ editor: e }) => ({
      style: blockStyleAt(e),
      disabled: disabledStyles(e),
      // Footnotes go in body text, not inside another footnote.
      canFootnote:
        e.state.selection.$to.parent.inlineContent &&
        e.state.selection.$to.parent.type.name !== "footnote",
    }),
  });
  const [settingsOpen, setSettingsOpen] = useState(false);
  const popover = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!settingsOpen) return;
    const close = (e: MouseEvent | KeyboardEvent) => {
      if (
        e instanceof KeyboardEvent
          ? e.key === "Escape"
          : !popover.current?.contains(e.target as Node)
      )
        setSettingsOpen(false);
    };
    window.addEventListener("mousedown", close);
    window.addEventListener("keydown", close);
    return () => {
      window.removeEventListener("mousedown", close);
      window.removeEventListener("keydown", close);
    };
  }, [settingsOpen]);

  return (
    <div className="topbar" role="toolbar" aria-label="Formatting">
      <select
        aria-label="Block style"
        value={state.style}
        onChange={(e) => {
          // "Footnote" inserts one; the menu goes back to showing the block's style.
          if (e.target.value === FOOTNOTE) insertFootnote(editor);
          else applyBlockStyle(editor, e.target.value as BlockStyle);
        }}
      >
        {BLOCK_STYLES.map((s) => (
          <option
            key={s.value}
            value={s.value}
            disabled={state.disabled.has(s.value)}
          >
            {s.label}
          </option>
        ))}
        <optgroup label="Insert">
          <option value={FOOTNOTE} disabled={!state.canFootnote}>
            Footnote (Ctrl+Alt+F)
          </option>
        </optgroup>
      </select>
      {notice && <span className="muted doc-notice">{notice}</span>}
      <span className="spacer" />
      <button
        aria-label="Focus mode"
        title="Focus mode (Ctrl+Shift+Enter)"
        onClick={onFocusMode}
      >
        Focus
      </button>
      <button
        onClick={onHistory}
        title={
          historyShown
            ? "Show goals (Ctrl+Shift+H)"
            : "Version history (Ctrl+Shift+H)"
        }
      >
        {historyShown ? "Goals" : "History"}
      </button>
      <div className="popover-anchor" ref={popover}>
        <button
          aria-label="Document settings"
          aria-expanded={settingsOpen}
          title="Document settings"
          onClick={() => setSettingsOpen(!settingsOpen)}
        >
          ⚙
        </button>
        {settingsOpen && (
          <div
            className="popover doc-settings"
            role="dialog"
            aria-label="Document settings"
          >
            <fieldset>
              <legend>Font</legend>
              {FONT_IDS.map((f) => (
                <label key={f} style={{ fontFamily: FONT_STACKS[f] }}>
                  <input
                    type="radio"
                    name="doc-font"
                    checked={font === f}
                    onChange={() => onFont(f)}
                  />{" "}
                  {FONT_LABELS[f]}
                </label>
              ))}
            </fieldset>
            <fieldset>
              <legend>Base size</legend>
              <div className="sizes">
                {BASE_SIZES.map((s) => (
                  <label key={s}>
                    <input
                      type="radio"
                      name="doc-size"
                      checked={size === s}
                      onChange={() => onSize(s)}
                    />{" "}
                    {s}
                  </label>
                ))}
              </div>
            </fieldset>
          </div>
        )}
      </div>
    </div>
  );
}

const SIZE_BUTTONS: { size: SizeStep; label: string; name: string }[] = [
  { size: "sm", label: "S", name: "Small" },
  { size: null, label: "N", name: "Normal size" },
  { size: "lg", label: "L", name: "Large" },
  { size: "xl", label: "XL", name: "Extra large" },
];

/** Bold, Italic, Size, Link and Footnote over a text selection (spec §2.2). */
export function SelectionBubble({
  editor,
  onLink,
}: {
  editor: Editor;
  onLink: () => void;
}) {
  const s = useEditorState({
    editor,
    selector: ({ editor: e }) => ({
      bold: e.isActive("bold"),
      italic: e.isActive("italic"),
      link: e.isActive("link"),
      size: currentSize(e),
    }),
  });
  return (
    <BubbleMenu
      editor={editor}
      className="bubble"
      shouldShow={({ state }) =>
        !state.selection.empty && !(state.selection instanceof NodeSelection)
      }
    >
      <button
        aria-pressed={s.bold}
        aria-label="Bold"
        title="Bold (Ctrl+B)"
        onClick={() => editor.chain().focus().toggleBold().run()}
      >
        <b>B</b>
      </button>
      <button
        aria-pressed={s.italic}
        aria-label="Italic"
        title="Italic (Ctrl+I)"
        onClick={() => editor.chain().focus().toggleItalic().run()}
      >
        <i>I</i>
      </button>
      <span className="sep" />
      {SIZE_BUTTONS.map((b) => (
        <button
          key={b.label}
          aria-pressed={s.size === b.size}
          aria-label={b.name}
          title={`${b.name} (Ctrl+[ / Ctrl+])`}
          onClick={() => setSize(editor, b.size)}
        >
          {b.label}
        </button>
      ))}
      <span className="sep" />
      <button
        aria-pressed={s.link}
        aria-label="Link"
        title="Link (Ctrl+K)"
        onClick={onLink}
      >
        Link
      </button>
      <button
        aria-label="Footnote"
        title="Footnote (Ctrl+Alt+F)"
        onClick={() => insertFootnote(editor)}
      >
        Note
      </button>
    </BubbleMenu>
  );
}
