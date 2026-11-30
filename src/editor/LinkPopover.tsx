// The link popover (Phase 2 spec §2.4): Ctrl+K or the bubble's Link button.
import type { Editor } from "@tiptap/react";
import { useEffect, useMemo, useRef, useState } from "react";
import { linkAt } from "./extensions/link";
import { completeHref } from "./links";

export function LinkPopover({
  editor,
  anchor,
  onOpen,
  onClose,
}: {
  editor: Editor;
  anchor: { left: number; top: number };
  onOpen: (href: string) => void;
  onClose: () => void;
}) {
  const existing = useMemo(() => linkAt(editor.state), [editor]);
  const empty = editor.state.selection.empty && !existing;
  const [url, setUrl] = useState(existing?.href ?? "");
  const [text, setText] = useState("");
  const [touched, setTouched] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => input.current?.focus(), []);

  const result = completeHref(url);
  const error = touched && "error" in result ? result.error : null;
  const preview = "href" in result && result.completed ? result.href : null;

  const close = () => {
    onClose();
    editor.commands.focus();
  };

  const apply = () => {
    setTouched(true);
    if (!("href" in result)) return;
    const chain = editor.chain().focus();
    if (existing) {
      chain
        .setTextSelection({ from: existing.from, to: existing.to })
        .extendMarkRange("link")
        .setLink({ href: result.href })
        .run();
    } else if (empty) {
      const label = text.trim() || result.href.replace(/^mailto:/, "");
      chain
        .insertContent({
          type: "text",
          text: label,
          marks: [{ type: "link", attrs: { href: result.href } }],
        })
        .run();
    } else {
      chain.setLink({ href: result.href }).run();
    }
    close();
  };

  const remove = () => {
    if (existing)
      editor
        .chain()
        .focus()
        .setTextSelection({ from: existing.from, to: existing.to })
        .unsetLink()
        .run();
    close();
  };

  return (
    <div
      className="popover link-popover"
      role="dialog"
      aria-label="Link"
      style={{ left: anchor.left, top: anchor.top }}
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.preventDefault();
          close();
        } else if (e.key === "Enter") {
          e.preventDefault();
          apply();
        }
      }}
    >
      {empty && (
        <label>
          Text
          <input
            value={text}
            onChange={(e) => setText(e.target.value)}
            placeholder="Link text"
          />
        </label>
      )}
      <label>
        URL
        <input
          ref={input}
          value={url}
          onChange={(e) => {
            setUrl(e.target.value);
            setTouched(false);
          }}
          placeholder="https://"
          aria-invalid={error ? true : undefined}
          aria-describedby="link-help"
        />
      </label>
      <p
        id="link-help"
        className={error ? "field-error" : "muted"}
        role={error ? "alert" : undefined}
      >
        {error ?? (preview ? `Will link to ${preview}` : " ")}
      </p>
      <div className="row">
        <button className="primary" onClick={apply}>
          {existing ? "Update" : "Add link"}
        </button>
        {existing && (
          <>
            <button onClick={() => onOpen(existing.href)}>Open</button>
            <button
              onClick={() => void navigator.clipboard?.writeText(existing.href)}
            >
              Copy
            </button>
            <button onClick={remove}>Remove link</button>
          </>
        )}
        <button onClick={close}>Cancel</button>
      </div>
    </div>
  );
}
