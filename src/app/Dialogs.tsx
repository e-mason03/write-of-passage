import { useEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { onEscape } from "./escape";

/** Renders on <body>, so nothing later in the page can paint over it. */
export function Overlay({ children }: { children: ReactNode }) {
  return createPortal(children, document.body);
}

export function Modal({
  title,
  onClose,
  children,
  className = "",
  closeButton = true,
}: {
  title: string;
  onClose: () => void;
  children: ReactNode;
  className?: string;
  /** Dialogs with their own Cancel button don't need one in the header. */
  closeButton?: boolean;
}) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    const first = ref.current?.querySelector<HTMLElement>(
      "input, button.primary, button, select",
    );
    (first ?? ref.current)?.focus();
    return () => before?.focus?.();
  }, []);
  const close = useRef(onClose);
  useEffect(() => {
    close.current = onClose;
  });
  useEffect(() => onEscape(() => close.current()), []);
  return (
    <Overlay>
      <div
        className="backdrop"
        onMouseDown={(e) => e.target === e.currentTarget && onClose()}
      >
        <div
          ref={ref}
          className={`dialog ${className}`}
          role="dialog"
          aria-modal="true"
          aria-label={title}
          tabIndex={-1}
        >
          <header>
            <h2>{title}</h2>
            {closeButton && <button onClick={onClose}>Close</button>}
          </header>
          {children}
        </div>
      </div>
    </Overlay>
  );
}

export function ConfirmDialog({
  title,
  message,
  confirm,
  onConfirm,
  onCancel,
}: {
  title: string;
  message: string;
  confirm: string;
  onConfirm: () => void;
  onCancel: () => void;
}) {
  return (
    <Modal
      title={title}
      onClose={onCancel}
      className="small"
      closeButton={false}
    >
      <p>{message}</p>
      <div className="row">
        <button className="primary" onClick={onConfirm}>
          {confirm}
        </button>
        <button onClick={onCancel}>Cancel</button>
      </div>
    </Modal>
  );
}

export interface MenuItem {
  label: string;
  onSelect: () => void;
  disabled?: boolean;
  separatorBefore?: boolean;
}

/** A context menu at `x`, `y` (viewport), navigable with the arrow keys. */
export function ContextMenu({
  x,
  y,
  items,
  onClose,
}: {
  x: number;
  y: number;
  items: MenuItem[];
  onClose: () => void;
}) {
  const ref = useRef<HTMLUListElement>(null);
  const [active, setActive] = useState(() =>
    items.findIndex((i) => !i.disabled),
  );
  useEffect(() => {
    ref.current?.focus();
    const away = (e: MouseEvent) =>
      !ref.current?.contains(e.target as Node) && onClose();
    window.addEventListener("mousedown", away);
    return () => window.removeEventListener("mousedown", away);
  }, [onClose]);
  const move = (dir: 1 | -1) => {
    for (let n = 1; n <= items.length; n++) {
      const i = (active + dir * n + items.length) % items.length;
      if (!items[i].disabled) return setActive(i);
    }
  };
  return createPortal(
    <ul
      ref={ref}
      className="menu"
      role="menu"
      tabIndex={-1}
      style={{
        left: Math.min(x, window.innerWidth - 220),
        top: Math.min(y, window.innerHeight - items.length * 30 - 16),
      }}
      onKeyDown={(e) => {
        e.stopPropagation();
        if (e.key === "ArrowDown") move(1);
        else if (e.key === "ArrowUp") move(-1);
        else if (e.key === "Escape" || e.key === "Tab") onClose();
        else if (e.key === "Enter" || e.key === " ") {
          const item = items[active];
          if (item && !item.disabled) {
            onClose();
            item.onSelect();
          }
        } else return;
        e.preventDefault();
      }}
    >
      {items.map((item, i) => (
        <li
          key={item.label}
          role="menuitem"
          aria-disabled={item.disabled || undefined}
          className={`${i === active ? "active" : ""}${item.separatorBefore ? " sep-before" : ""}`}
          onMouseEnter={() => setActive(i)}
          onClick={() => {
            if (item.disabled) return;
            onClose();
            item.onSelect();
          }}
        >
          {item.label}
        </li>
      ))}
    </ul>,
    document.body,
  );
}
