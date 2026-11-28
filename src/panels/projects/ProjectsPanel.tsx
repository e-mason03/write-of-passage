// The Projects panel (Phase 2 spec §4): tree, filter, Recent, Trash and search.
import {
  Tree,
  adjustMoveIndex,
  type NodeApi,
  type NodeRendererProps,
  type TreeApi,
} from "react-arborist";
import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
} from "react";
import { ConfirmDialog, ContextMenu, type MenuItem } from "../../app/Dialogs";
import { useWorkspace, useWorkspaceApi } from "../../app/workspace";
import { UNSORTED_ID, type NodeKind, type TreeSort } from "../../lib/ipc";
import type { TreeActions } from "../../library/actions";
import {
  defaultFolder,
  filterTree,
  findNode,
  parentOf,
  pathTo,
  sortTree,
} from "../../library/tree";
import { useSettings } from "../../settings/context";
import { MoveDialog } from "./MoveDialog";
import {
  TRASH_ID,
  buildRows,
  canDrop,
  isDraggable,
  isLibraryRow,
  type Row,
} from "./rows";
import { SearchPanel } from "./SearchPanel";

const ROW_HEIGHT = 28;
const OPEN_ON_HOVER_MS = 600;
const DEEP_WARNING = 10;

function useSize<T extends HTMLElement>() {
  const ref = useRef<T>(null);
  const [size, setSize] = useState({ width: 240, height: 400 });
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const ro = new ResizeObserver(([entry]) => {
      const r = entry.contentRect;
      setSize({ width: Math.floor(r.width), height: Math.floor(r.height) });
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  return [ref, size] as const;
}

function Icon({ kind }: { kind: Row["kind"] }) {
  const paths: Record<Row["kind"], string> = {
    project: "M2 3h5l1.5 2H14v8H2z",
    folder: "M2 4h4l1.5 1.5H14V13H2z",
    document: "M4 2h5l3 3v9H4z M9 2v3h3",
    recent: "M8 2a6 6 0 1 0 0 12A6 6 0 0 0 8 2z M8 5v3.5l2.5 1.5",
    trash: "M3 4h10 M6 4V2.5h4V4 M4.5 4l.8 9.5h5.4l.8-9.5",
    trashed: "M4 2h5l3 3v9H4z",
  };
  return (
    <svg
      className={`icon icon-${kind}`}
      viewBox="0 0 16 16"
      width="14"
      height="14"
      aria-hidden="true"
    >
      <path
        d={paths[kind]}
        fill="none"
        stroke="currentColor"
        strokeWidth="1.3"
        strokeLinejoin="round"
      />
    </svg>
  );
}

export function ProjectsPanel({
  libraryId,
  actions,
}: {
  libraryId: string;
  actions: TreeActions;
}) {
  const ws = useWorkspaceApi();
  const tree = useWorkspace((s) => s.tree);
  const trash = useWorkspace((s) => s.trash);
  const openId = useWorkspace((s) => s.openId);
  const searchOpen = useWorkspace((s) => s.searchOpen);
  const recent = useSettings((s) => s.settings.recent_documents);
  const treeState = useSettings((s) => s.settings.tree_state[libraryId]);
  const showCounts = useSettings((s) => s.settings.view.show_word_counts);
  const update = useSettings((s) => s.update);
  const sort: TreeSort = treeState?.sort ?? "manual";

  const [filter, setFilter] = useState("");
  /** Whether the library search has text, which hides the tree. */
  const [searching, setSearching] = useState(false);
  const [menu, setMenu] = useState<{
    x: number;
    y: number;
    items: MenuItem[];
  } | null>(null);
  const [moving, setMoving] = useState<string | null>(null);
  const [confirm, setConfirm] = useState<{
    title: string;
    message: string;
    confirm: string;
    run: () => void;
  } | null>(null);
  const [box, size] = useSize<HTMLDivElement>();
  const treeApi = useRef<TreeApi<Row> | null>(null);
  const pendingEdit = useRef<string | null>(null);
  /** A new document, opened once its name is set. */
  const pendingOpen = useRef<string | null>(null);

  const shown = useMemo(
    () => filterTree(sortTree(tree, sort), filter),
    [tree, sort, filter],
  );
  const rows = useMemo(
    () => buildRows(tree, shown, recent, trash, filter.trim() !== ""),
    [tree, shown, recent, trash, filter],
  );

  // Expanded folders are kept per library.
  const [initialOpen] = useState(() =>
    Object.fromEntries((treeState?.expanded ?? []).map((id) => [id, true])),
  );
  const expanded = useRef(new Set(treeState?.expanded ?? []));
  const saveExpanded = useRef<ReturnType<typeof setTimeout> | null>(null);
  const onToggle = (id: string) => {
    const set = expanded.current;
    if (set.has(id)) set.delete(id);
    else set.add(id);
    if (saveExpanded.current) clearTimeout(saveExpanded.current);
    saveExpanded.current = setTimeout(
      () =>
        void update({
          tree_state: { [libraryId]: { expanded: [...set], sort } },
        }),
      300,
    );
  };

  // Start renaming a node created a moment ago, once the tree shows it. Its
  // parents may be collapsed, and the tree only finds visible rows.
  useEffect(() => {
    const id = pendingEdit.current;
    if (!id) return;
    let tries = 0;
    let timer: ReturnType<typeof setTimeout> | null = null;
    const attempt = () => {
      const api = treeApi.current;
      if (!api || pendingEdit.current !== id) return;
      if (!api.get(id)) {
        for (const n of pathTo(ws.getState().tree, id).slice(0, -1))
          api.open(n.id);
        if (++tries < 20) timer = setTimeout(attempt, 25);
        return;
      }
      pendingEdit.current = null;
      api.scrollTo(id);
      void api.edit(id);
    };
    attempt();
    return () => {
      if (timer) clearTimeout(timer);
    };
  }, [rows, ws]);

  // Keep the open document visible.
  useEffect(() => {
    if (!openId) return;
    for (const n of pathTo(tree, openId).slice(0, -1))
      treeApi.current?.open(n.id);
  }, [openId, tree]);

  const setSort = (next: TreeSort) =>
    void update({
      tree_state: {
        [libraryId]: { expanded: [...expanded.current], sort: next },
      },
    });

  const create = useCallback(
    async (kind: NodeKind, parentId: string | null) => {
      if (kind !== "project") {
        const depth = parentId
          ? pathTo(ws.getState().tree, parentId).length
          : 0;
        if (depth >= DEEP_WARNING)
          ws.getState().notify(
            `This is ${depth + 1} levels deep. File paths get long, so some tools may struggle.`,
          );
      }
      const node = await actions.create(kind, parentId);
      if (!node) return;
      pendingEdit.current = node.id;
      if (kind === "document") pendingOpen.current = node.id;
    },
    [actions, ws],
  );

  /** Where Ctrl+N and "New document" put things: the selected folder, or the open document's. */
  const targetFolder = useCallback((): string => {
    const st = ws.getState();
    return defaultFolder(st.tree, st.selectedId, st.openId);
  }, [ws]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (
        e.ctrlKey &&
        !e.shiftKey &&
        !e.altKey &&
        e.key.toLowerCase() === "n"
      ) {
        e.preventDefault();
        void create("document", targetFolder());
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [create, targetFolder]);

  const itemsFor = (row: Row): MenuItem[] => {
    if (row.kind === "trash")
      return [
        {
          label: "Empty trash",
          disabled: trash.length === 0,
          onSelect: () =>
            setConfirm({
              title: "Empty trash",
              message: `Delete ${trash.length} item${trash.length === 1 ? "" : "s"} for good? This can't be undone.`,
              confirm: "Empty trash",
              run: () => void actions.emptyTrash(),
            }),
        },
      ];
    if (row.kind === "trashed")
      return [
        { label: "Restore", onSelect: () => void actions.restore(row.nodeId) },
        {
          label: "Delete permanently…",
          onSelect: () =>
            setConfirm({
              title: "Delete permanently",
              message: `Delete “${row.name}” for good? This can't be undone.`,
              confirm: "Delete",
              run: () => void actions.deleteForever(row.nodeId),
            }),
        },
      ];
    if (row.kind === "recent") return [];
    const id = row.nodeId;
    const unsorted = id === UNSORTED_ID;
    const container = row.kind !== "document";
    const parent = container ? id : (parentOf(tree, id)?.id ?? UNSORTED_ID);
    return [
      {
        label: "New document",
        onSelect: () => void create("document", parent),
      },
      {
        label: "New folder",
        disabled: parent === UNSORTED_ID,
        onSelect: () => void create("folder", parent),
      },
      {
        label: "Rename",
        disabled: unsorted,
        separatorBefore: true,
        onSelect: () => void treeApi.current?.edit(row.id),
      },
      {
        label: "Duplicate",
        disabled: unsorted,
        onSelect: () => void actions.duplicate(id),
      },
      {
        label: "Move to…",
        disabled: unsorted,
        onSelect: () => setMoving(id),
      },
      // The status bar can count a folder as one chosen document (Settings → Editor).
      ...(row.kind === "document"
        ? pathTo(tree, id)
            .slice(0, -1)
            .filter((c) => c.id !== UNSORTED_ID)
            .reverse()
            .map((c) => ({
              label:
                c.count_doc === id
                  ? `Stop counting this for “${c.name}”`
                  : `Count this for “${c.name}”`,
              onSelect: () =>
                void actions.setCountDoc(c.id, c.count_doc === id ? null : id),
            }))
        : []),
      {
        label: "Reveal in file manager",
        onSelect: () => void actions.reveal(id),
      },
      ...(row.kind === "project" && !unsorted
        ? [
            {
              label: "Heading styles…",
              onSelect: () =>
                ws
                  .getState()
                  .set({ settings: { tab: "headings", projectId: id } }),
            },
          ]
        : []),
      {
        label: "Delete",
        disabled: unsorted,
        separatorBefore: true,
        onSelect: () => void actions.trash(id),
      },
    ];
  };

  const openMenu = (row: Row, x: number, y: number) => {
    const items = itemsFor(row);
    if (items.length) setMenu({ x, y, items });
  };

  const onKeyDownCapture = (e: ReactKeyboardEvent) => {
    if ((e.target as HTMLElement).closest("input")) return;
    const node = treeApi.current?.focusedNode;
    const row = node?.data;
    const stop = () => {
      e.preventDefault();
      e.stopPropagation();
    };
    if (e.ctrlKey && !e.shiftKey && e.key.toLowerCase() === "z") {
      stop();
      void actions.undo();
      return;
    }
    if (!node || !row) return;
    const real = isLibraryRow(row.id) && row.nodeId !== UNSORTED_ID;
    // Plain Enter only: Ctrl+Shift+Enter (focus mode) goes on to the window.
    if (e.key === "Enter" && !e.ctrlKey && !e.altKey && !e.shiftKey) {
      stop();
      if (row.kind === "document") ws.getState().open(row.nodeId);
      else activate(node);
    } else if (e.key === "F2" && real) {
      stop();
      void node.edit();
    } else if (e.key === "Delete" && real) {
      stop();
      void actions.trash(row.nodeId);
    } else if (e.ctrlKey && e.key.toLowerCase() === "d" && real) {
      stop();
      void actions.duplicate(row.nodeId);
    } else if (
      e.altKey &&
      (e.key === "ArrowUp" || e.key === "ArrowDown") &&
      real &&
      row.kind !== "project"
    ) {
      stop();
      if (sort !== "manual")
        return ws
          .getState()
          .notify("Choose View → Sort by → Manual to reorder.");
      const parent = parentOf(tree, row.nodeId);
      if (!parent) return;
      const i = parent.children.findIndex((c) => c.id === row.nodeId);
      const to = i + (e.key === "ArrowUp" ? -1 : 1);
      if (to >= 0 && to < parent.children.length)
        void actions.move(row.nodeId, parent.id, to);
    } else if (e.key === "ContextMenu" || (e.shiftKey && e.key === "F10")) {
      stop();
      const el = document.getElementById(`row-${row.id}`);
      const r = el?.getBoundingClientRect();
      openMenu(row, (r?.left ?? 0) + 24, (r?.bottom ?? 0) - 4);
    }
  };

  /** A click: open documents but keep the keyboard in the tree (Enter moves into the editor). */
  const activate = (node: NodeApi<Row>) => {
    const row = node.data;
    if (row.kind === "document") ws.getState().open(row.nodeId, null, false);
    else if (row.kind !== "trashed") node.toggle();
  };

  const disableDrop = ({
    parentNode,
    dragNodes,
  }: {
    parentNode: NodeApi<Row>;
    dragNodes: NodeApi<Row>[];
  }) => {
    const target = !parentNode || parentNode.isRoot ? null : parentNode.data;
    return dragNodes.some(
      (d) =>
        !canDrop(
          d.data,
          { parent: d.parent && !d.parent.isRoot ? d.parent.id : null, sort },
          target,
        ),
    );
  };

  const hasProjects = tree.some((p) => p.id !== UNSORTED_ID);
  return (
    <div className="projects">
      <div className="projects-actions">
        <button
          title="New document (Ctrl+N)"
          aria-label="New document"
          onClick={() =>
            void create(
              "document",
              hasProjects || tree.length ? targetFolder() : UNSORTED_ID,
            )
          }
        >
          + Document
        </button>
        <button
          aria-label="New project"
          onClick={() => void create("project", null)}
        >
          + Project
        </button>
        <button
          aria-label="View options"
          aria-haspopup="menu"
          onClick={(e) => {
            const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
            const check = (on: boolean) => (on ? "✓ " : " ");
            setMenu({
              x: r.left,
              y: r.bottom + 2,
              items: [
                {
                  label: `${check(sort === "manual")}Sort by: Manual`,
                  onSelect: () => setSort("manual"),
                },
                {
                  label: `${check(sort === "name")}Sort by: Name`,
                  onSelect: () => setSort("name"),
                },
                {
                  label: `${check(sort === "modified")}Sort by: Date modified`,
                  onSelect: () => setSort("modified"),
                },
                {
                  label: `${check(showCounts)}Show word counts`,
                  separatorBefore: true,
                  onSelect: () =>
                    void update({ view: { show_word_counts: !showCounts } }),
                },
                {
                  label: "Search library… (Ctrl+Shift+F)",
                  separatorBefore: true,
                  onSelect: () => ws.getState().set({ searchOpen: true }),
                },
              ],
            });
          }}
        >
          View
        </button>
      </div>
      {searchOpen ? (
        <SearchPanel
          tree={tree}
          onSearching={setSearching}
          onClose={() => {
            setSearching(false);
            ws.getState().set({ searchOpen: false });
          }}
        />
      ) : (
        <input
          className="filter"
          type="search"
          placeholder="Filter by name"
          aria-label="Filter the tree by name"
          value={filter}
          onChange={(e) => setFilter(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Escape") setFilter("");
            if (e.key === "ArrowDown")
              treeApi.current?.focus(treeApi.current.firstNode);
          }}
        />
      )}
      {!hasProjects && tree.length === 0 && (
        <p className="muted placeholder">
          No projects yet. Make one with + Project.
        </p>
      )}
      {/* Kept mounted under the results, so it comes back as soon as the search is empty. */}
      <div
        className="tree-box"
        ref={box}
        hidden={searchOpen && searching}
        onKeyDownCapture={onKeyDownCapture}
      >
        <Tree<Row>
          ref={treeApi}
          data={rows}
          width={size.width}
          height={size.height}
          rowHeight={ROW_HEIGHT}
          indent={14}
          aria-label="Projects tree"
          initialOpenState={initialOpen}
          openByDefault={false}
          disableMultiSelection
          disableEdit={(row) =>
            !isLibraryRow(row.id) || row.nodeId === UNSORTED_ID
          }
          disableDrag={(row) => !isDraggable(row)}
          disableDrop={disableDrop}
          selection={openId ?? undefined}
          onToggle={onToggle}
          onActivate={activate}
          onFocus={(node) => {
            const real = isLibraryRow(node.id);
            const container = real && node.data.kind !== "document";
            ws.getState().set({
              selectedId: real ? node.data.nodeId : null,
              // A focused project or folder shows its count in the status bar.
              statusFolder: container ? node.data.nodeId : null,
            });
          }}
          onRename={({ id, name }) => {
            void actions.rename(id, name);
          }}
          onMove={({ dragIds, parentId, index }) => {
            const id = dragIds[0];
            if (!id) return;
            // No parent: the top level, where a folder becomes a project.
            const to = parentId ?? "";
            const parent = to ? findNode(ws.getState().tree, to) : null;
            const siblings = parent?.children.map((c) => c.id) ?? [];
            const at =
              sort === "manual"
                ? adjustMoveIndex({ index, dragIds, siblingIds: siblings })
                : siblings.length;
            if (id.startsWith(TRASH_ID))
              void actions.restoreTo(id.slice(TRASH_ID.length), to, at);
            else void actions.move(id, to, at);
          }}
          onContextMenu={(e) => {
            const el = (e.target as HTMLElement).closest("[data-row-id]");
            const id = el?.getAttribute("data-row-id");
            const node = id ? treeApi.current?.get(id) : null;
            if (!node) return;
            e.preventDefault();
            node.focus();
            openMenu(node.data, e.clientX, e.clientY);
          }}
        >
          {(props) => (
            <TreeRow
              {...props}
              showCounts={showCounts}
              openId={openId}
              onEditEnd={(id) => {
                if (pendingOpen.current !== id) return;
                pendingOpen.current = null;
                ws.getState().open(id);
              }}
            />
          )}
        </Tree>
      </div>
      {menu && <ContextMenu {...menu} onClose={() => setMenu(null)} />}
      {moving && (
        <MoveDialog
          tree={tree}
          id={moving}
          onClose={() => setMoving(null)}
          onMove={(to) => {
            const target = to ? findNode(tree, to) : null;
            setMoving(null);
            void actions.move(moving, to, target?.children.length ?? 0);
          }}
        />
      )}
      {confirm && (
        <ConfirmDialog
          title={confirm.title}
          message={confirm.message}
          confirm={confirm.confirm}
          onCancel={() => setConfirm(null)}
          onConfirm={() => {
            confirm.run();
            setConfirm(null);
          }}
        />
      )}
    </div>
  );
}

function TreeRow({
  node,
  style,
  dragHandle,
  showCounts,
  openId,
  onEditEnd,
}: NodeRendererProps<Row> & {
  showCounts: boolean;
  openId: string | null;
  onEditEnd: (id: string) => void;
}) {
  const row = node.data;
  // Hovering a closed folder during a drag opens it (spec §5).
  const willReceiveDrop = node.willReceiveDrop;
  useEffect(() => {
    if (!willReceiveDrop || node.isOpen || node.isLeaf) return;
    const t = setTimeout(() => node.open(), OPEN_ON_HOVER_MS);
    return () => clearTimeout(t);
  }, [willReceiveDrop, node]);
  const [error, setError] = useState<string | null>(null);

  return (
    <div
      ref={dragHandle}
      style={style}
      id={`row-${row.id}`}
      data-row-id={row.id}
      className={[
        "tree-row",
        `kind-${row.kind}`,
        node.isFocused ? "focused" : "",
        row.nodeId === openId && row.kind === "document" ? "open" : "",
        willReceiveDrop ? "drop-target" : "",
      ].join(" ")}
    >
      <span className="toggle" aria-hidden="true">
        {node.isLeaf ? "" : node.isOpen ? "▾" : "▸"}
      </span>
      <Icon kind={row.kind} />
      {node.isEditing ? (
        <span className="rename">
          <input
            autoFocus
            defaultValue={row.name}
            aria-label="New name"
            aria-invalid={error ? true : undefined}
            onFocus={(e) => e.currentTarget.select()}
            onBlur={(e) => {
              if (e.currentTarget.value.trim())
                node.submit(e.currentTarget.value);
              else node.reset();
              onEditEnd(row.id);
            }}
            onKeyDown={(e) => {
              e.stopPropagation();
              if (e.key === "Escape") {
                node.reset();
                onEditEnd(row.id);
              }
              if (e.key === "Enter") {
                const value = e.currentTarget.value;
                if (!value.trim() || /^[\s./]+$/.test(value)) {
                  setError(
                    "Names can't be empty or made only of dots, slashes and spaces.",
                  );
                  return;
                }
                setError(null);
                node.submit(value);
                onEditEnd(row.id);
              }
            }}
          />
          {error && (
            <span className="field-error" role="alert">
              {error}
            </span>
          )}
        </span>
      ) : (
        <span className="name">{row.name}</span>
      )}
      {showCounts &&
        row.kind !== "recent" &&
        row.kind !== "trash" &&
        row.kind !== "trashed" && (
          <span className="badge" aria-label={`${row.words} words`}>
            {row.words.toLocaleString("en")}
          </span>
        )}
      {row.kind === "trash" && row.children?.length ? (
        <span className="badge">{row.children.length}</span>
      ) : null}
    </div>
  );
}
