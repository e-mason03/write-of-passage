// Views of the library tree: sorting, filtering, lookups and quick open
// (Phase 2 spec §4). None of these change the manual `order`.
import {
  UNSORTED_ID,
  type FolderCount,
  type TreeNode,
  type TreeSort,
} from "../lib/ipc";

/** Lower-case without accents, so "Cafe" matches "Café". */
export function fold(s: string): string {
  return s.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
}

const byName = (a: TreeNode, b: TreeNode) =>
  a.name.localeCompare(b.name, undefined, {
    sensitivity: "base",
    numeric: true,
  });

/** The tree sorted for the view. Manual returns it unchanged. */
export function sortTree(nodes: TreeNode[], sort: TreeSort): TreeNode[] {
  if (sort === "manual") return nodes;
  const cmp =
    sort === "name"
      ? byName
      : (a: TreeNode, b: TreeNode) => b.modified - a.modified || byName(a, b);
  const walk = (list: TreeNode[]): TreeNode[] =>
    [...list]
      .sort(cmp)
      .map((n) =>
        n.children.length ? { ...n, children: walk(n.children) } : n,
      );
  // Projects stay in their own order, with Unsorted last; their contents are sorted.
  return nodes.map((p) => ({ ...p, children: walk(p.children) }));
}

/** Nodes whose names match `query`, with their ancestors (spec §4.5). */
export function filterTree(nodes: TreeNode[], query: string): TreeNode[] {
  const q = fold(query.trim());
  if (!q) return nodes;
  const walk = (list: TreeNode[]): TreeNode[] =>
    list.flatMap((n) => {
      const kids = walk(n.children);
      if (kids.length || fold(n.name).includes(q))
        return [{ ...n, children: kids }];
      return [];
    });
  return walk(nodes);
}

export function findNode(nodes: TreeNode[], id: string): TreeNode | null {
  for (const n of nodes) {
    if (n.id === id) return n;
    const found = findNode(n.children, id);
    if (found) return found;
  }
  return null;
}

/** The node and its ancestors, from the project down. Empty if it isn't there. */
export function pathTo(nodes: TreeNode[], id: string): TreeNode[] {
  for (const n of nodes) {
    if (n.id === id) return [n];
    const rest = pathTo(n.children, id);
    if (rest.length) return [n, ...rest];
  }
  return [];
}

export function parentOf(nodes: TreeNode[], id: string): TreeNode | null {
  const path = pathTo(nodes, id);
  return path.length > 1 ? path[path.length - 2] : null;
}

/** Every document, depth first, with its project's name. */
export function allDocuments(
  nodes: TreeNode[],
): { node: TreeNode; project: TreeNode }[] {
  const out: { node: TreeNode; project: TreeNode }[] = [];
  const walk = (list: TreeNode[], project: TreeNode) => {
    for (const n of list) {
      if (n.kind === "document") out.push({ node: n, project });
      else walk(n.children, project);
    }
  };
  for (const p of nodes) walk(p.children, p);
  return out;
}

/**
 * A fuzzy match score for `query` in `text`, or null if its letters don't all
 * appear in order. Runs of letters and letters at word starts score higher.
 */
export function fuzzyScore(query: string, text: string): number | null {
  const q = fold(query).replace(/\s+/g, "");
  const t = fold(text);
  if (!q) return 0;
  let score = 0;
  let ti = 0;
  let prev = -2;
  for (const ch of q) {
    const i = t.indexOf(ch, ti);
    if (i < 0) return null;
    score += 1;
    if (i === prev + 1) score += 3;
    if (i === 0 || /[\s\-_.(]/.test(t[i - 1])) score += 2;
    prev = i;
    ti = i + 1;
  }
  return score - t.length * 0.01;
}

export interface QuickOpenHit {
  id: string;
  title: string;
  project: string;
}

export function quickOpen(
  nodes: TreeNode[],
  query: string,
  limit = 50,
): QuickOpenHit[] {
  return allDocuments(nodes)
    .map(({ node, project }) => ({
      hit: { id: node.id, title: node.name, project: project.name },
      score: fuzzyScore(query, node.name),
    }))
    .filter((x) => x.score !== null)
    .sort(
      (a, b) =>
        (b.score as number) - (a.score as number) ||
        byName(
          { name: a.hit.title } as TreeNode,
          { name: b.hit.title } as TreeNode,
        ),
    )
    .slice(0, limit)
    .map((x) => x.hit);
}

/**
 * The words the status bar shows for a project or folder: the sum of its
 * documents, its largest or smallest, or the one chosen for it (the sum
 * when none is chosen). `chosen` names the document used, if one was.
 */
export function folderCount(
  node: TreeNode,
  rule: FolderCount,
): { words: number; documents: number; chosen: string | null } {
  const docs: TreeNode[] = [];
  const walk = (n: TreeNode) =>
    n.children.forEach((c) => (c.kind === "document" ? docs.push(c) : walk(c)));
  walk(node);
  const sum = {
    words: docs.reduce((t, d) => t + d.word_count, 0),
    documents: docs.length,
    chosen: null,
  };
  if (!docs.length) return sum;
  let pick: TreeNode | undefined;
  if (rule === "largest")
    pick = docs.reduce((a, b) => (b.word_count > a.word_count ? b : a));
  else if (rule === "smallest")
    pick = docs.reduce((a, b) => (b.word_count < a.word_count ? b : a));
  else if (rule === "chosen") pick = docs.find((d) => d.id === node.count_doc);
  return pick
    ? { words: pick.word_count, documents: docs.length, chosen: pick.name }
    : sum;
}

/**
 * Where a new document goes (Ctrl+N): the selected folder, else the folder of
 * the selected or open document, else the first project, else Unsorted.
 */
export function defaultFolder(
  tree: TreeNode[],
  selectedId: string | null,
  openId: string | null,
): string {
  const sel = selectedId ? findNode(tree, selectedId) : null;
  if (sel && sel.kind !== "document") return sel.id;
  const ref = sel?.id ?? openId;
  return (ref && parentOf(tree, ref)?.id) ?? tree[0]?.id ?? UNSORTED_ID;
}
