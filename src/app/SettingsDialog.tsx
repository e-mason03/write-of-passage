import { useEffect, useRef } from "react";
import type { Variant } from "../theme/tokens";
import { Appearance } from "./Appearance";

export function SettingsDialog({
  windowTheme,
  onClose,
}: {
  windowTheme: Variant;
  onClose: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);

  useEffect(() => {
    ref.current?.focus();
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  return (
    <div
      className="backdrop"
      onClick={(e) => e.target === e.currentTarget && onClose()}
    >
      <div
        ref={ref}
        className="dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby="settings-title"
        tabIndex={-1}
      >
        <header>
          <h2 id="settings-title">Settings · Appearance</h2>
          <button onClick={onClose}>Close</button>
        </header>
        <Appearance windowTheme={windowTheme} />
      </div>
    </div>
  );
}
