// The keyboard shortcuts list (Ctrl+/ or the status bar's Shortcuts button).
import { Modal } from "./Dialogs";

export const SHORTCUTS: { group: string; items: [string, string][] }[] = [
  {
    group: "Formatting",
    items: [
      ["Bold / italic", "Ctrl+B / Ctrl+I"],
      ["Paragraph / Heading 1, 2, 3", "Ctrl+Alt+0 / 1 / 2 / 3"],
      ["Quote", "Ctrl+Shift+Q"],
      ["Quote attribution", "Ctrl+Shift+A"],
      ["Text smaller / larger", "Ctrl+[ / Ctrl+]"],
      ["Bulleted / numbered list", "Ctrl+Shift+8 / Ctrl+Shift+7"],
      ["Indent / outdent a list item", "Tab / Shift+Tab"],
      ["Line break", "Shift+Enter"],
      ["Footnote", "Ctrl+Alt+F"],
    ],
  },
  {
    group: "Links and pasting",
    items: [
      ["Add or edit a link", "Ctrl+K"],
      ["Open the link under the cursor", "Ctrl+Enter or Ctrl+click"],
      ["Paste as plain text", "Ctrl+Shift+V"],
    ],
  },
  {
    group: "Documents and library",
    items: [
      ["New document", "Ctrl+N"],
      ["Open a document by title", "Ctrl+P"],
      ["Search the library", "Ctrl+Shift+F"],
      ["Version history", "Ctrl+Shift+H"],
      ["Undo in the tree", "Ctrl+Z (tree focused)"],
      ["Rename / delete / duplicate", "F2 / Delete / Ctrl+D (tree focused)"],
      ["Move up / down", "Alt+↑ / Alt+↓ (tree focused)"],
      ["Context menu", "Shift+F10 or Menu key"],
    ],
  },
  {
    group: "View",
    items: [
      ["Focus mode / leave it", "Ctrl+Shift+Enter / Esc"],
      ["Zoom in / out / reset", "Ctrl+= / Ctrl+- / Ctrl+0"],
      ["Show or hide Projects / Goals", "Ctrl+\\ / Ctrl+Shift+\\"],
      ["This list", "Ctrl+/"],
      ["Quit", "Ctrl+Q"],
    ],
  },
];

export function ShortcutsDialog({ onClose }: { onClose: () => void }) {
  return (
    <Modal title="Keyboard shortcuts" onClose={onClose} className="shortcuts">
      <div className="shortcut-groups">
        {SHORTCUTS.map((g) => (
          <section key={g.group}>
            <h3>{g.group}</h3>
            <dl>
              {g.items.map(([what, keys]) => (
                <div key={what}>
                  <dt>{what}</dt>
                  <dd>
                    <kbd>{keys}</kbd>
                  </dd>
                </div>
              ))}
            </dl>
          </section>
        ))}
      </div>
    </Modal>
  );
}
