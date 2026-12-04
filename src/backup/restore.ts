// What the restore screen offers for each item (Phase 3 spec §5).
import {
  UNSORTED_ID,
  type RestoreMode,
  type SnapNode,
  type SnapshotListed,
  type TreeNode,
} from "../lib/ipc";
import { findNode } from "../library/tree";

/** Copy first: it's the default, and it never overwrites anything. */
export function actionsFor(node: SnapNode, current: TreeNode[]): RestoreMode[] {
  if (node.kind === "document" || node.kind === "folder")
    return node.id && findNode(current, node.id)
      ? ["copy", "replace"]
      : ["copy"];
  if (node.kind === "project" && node.id !== UNSORTED_ID)
    return ["copy", "replace"];
  return [];
}

export function checkLabel(check: SnapshotListed["check"]): string {
  switch (check) {
    case "verified":
      return "Checked";
    case "failed":
      return "Failed its check";
    case "checksum-only":
      return "Encrypted; checksum checked";
    case "unchecked":
      return "Not checked yet";
  }
}

export const KIND_LABELS: Record<SnapshotListed["kind"], string> = {
  hourly: "Hourly",
  daily: "Daily",
  "pre-restore": "Before a restore",
  export: "Export",
};

export const ORIGIN_LABELS: Record<SnapshotListed["origin"], string> = {
  location: "",
  fallback: "On this computer",
  file: "Opened file",
};
