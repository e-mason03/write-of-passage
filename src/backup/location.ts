// What Settings → Backups does with a chosen folder (Phase 3 spec §3.1).
import type { LocationCheck } from "../lib/ipc";

export type LocationVerdict =
  { kind: "use" } | { kind: "confirm" } | { kind: "refused"; message: string };

export function locationVerdict(check: LocationCheck): LocationVerdict {
  switch (check.result) {
    case "inside-library":
      return {
        kind: "refused",
        message: "Choose a folder outside the library.",
      };
    case "not-writable":
      return { kind: "refused", message: "That folder can't be written to." };
    case "not-folder":
      return { kind: "refused", message: "That folder doesn't exist." };
    case "ok":
      return check.same_disk ? { kind: "confirm" } : { kind: "use" };
  }
}
