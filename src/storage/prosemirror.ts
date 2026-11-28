// AST ⇄ ProseMirror JSON (Phase 1 spec §2). Node and mark names follow the
// Phase 2 TipTap schema (Phase 2 spec §2.1); the schema itself is built there.
import type {
  Block,
  Document,
  Footnote,
  Inline,
  List,
  ListItem,
  Marks,
  Meta,
  Paragraph,
  Size,
} from "./ast";

export interface PMMark {
  type: "bold" | "italic" | "link" | "size";
  attrs?: Record<string, unknown>;
}

export interface PMNode {
  type: string;
  attrs?: Record<string, unknown>;
  content?: PMNode[];
  marks?: PMMark[];
  text?: string;
}

const SIZE_ATTR: Record<Exclude<Size, "normal">, "sm" | "lg" | "xl"> = {
  small: "sm",
  large: "lg",
  xlarge: "xl",
};

const SIZE_FROM_ATTR: Record<string, Size> = {
  sm: "small",
  lg: "large",
  xl: "xlarge",
};

function node(
  type: string,
  content?: PMNode[],
  attrs?: Record<string, unknown>,
): PMNode {
  const n: PMNode = { type };
  if (attrs) n.attrs = attrs;
  if (content && content.length > 0) n.content = content;
  return n;
}

function marksToPM(m: Marks): PMMark[] {
  const out: PMMark[] = [];
  if (m.link) out.push({ type: "link", attrs: { href: m.link.href } });
  if (m.bold) out.push({ type: "bold" });
  if (m.italic) out.push({ type: "italic" });
  if (m.size !== "normal")
    out.push({ type: "size", attrs: { size: SIZE_ATTR[m.size] } });
  return out;
}

function inlinesToPM(inlines: Inline[]): PMNode[] {
  const out: PMNode[] = [];
  for (const x of inlines) {
    if (x.type === "hard_break") out.push({ type: "hardBreak" });
    else if (x.type === "footnote_ref")
      out.push({ type: "footnoteRef", attrs: { fid: x.id } });
    else if (x.text !== "") {
      const t: PMNode = { type: "text", text: x.text };
      const marks = marksToPM(x.marks);
      if (marks.length > 0) t.marks = marks;
      out.push(t);
    }
  }
  return out;
}

function paragraphToPM(p: Paragraph): PMNode {
  return node("paragraph", inlinesToPM(p.inlines));
}

function listToPM(list: List): PMNode {
  const items = list.items.map((item) => {
    const content = [node("paragraph", inlinesToPM(item.inlines))];
    if (item.sublist) content.push(listToPM(item.sublist));
    return node("listItem", content);
  });
  return list.ordered
    ? node("orderedList", items, { start: list.start })
    : node("bulletList", items);
}

function blockToPM(b: Block): PMNode {
  switch (b.type) {
    case "paragraph":
      return paragraphToPM(b);
    case "heading":
      return node("heading", inlinesToPM(b.inlines), { level: b.level });
    case "block_quote": {
      const content = b.blocks.map(paragraphToPM);
      if (b.attribution)
        content.push(node("attribution", inlinesToPM(b.attribution)));
      return node("blockquote", content);
    }
    case "list":
      return listToPM(b);
    case "raw":
      return node("rawBlock", undefined, { text: b.text });
  }
}

/** The editor document for an AST. Front matter stays outside the editor. */
export function toProseMirror(
  doc: Pick<Document, "blocks" | "footnotes">,
): PMNode {
  const content = doc.blocks.map(blockToPM);
  if (doc.footnotes.length > 0) {
    content.push(
      node(
        "footnotes",
        doc.footnotes.map((f) =>
          node("footnote", inlinesToPM(f.inlines), { id: f.id }),
        ),
      ),
    );
  }
  // ProseMirror's doc needs at least one block.
  if (content.length === 0) content.push(node("paragraph"));
  return node("doc", content);
}

function marksFromPM(marks: PMMark[] | undefined): Marks {
  const m: Marks = { bold: false, italic: false, size: "normal", link: null };
  for (const mark of marks ?? []) {
    if (mark.type === "bold") m.bold = true;
    else if (mark.type === "italic") m.italic = true;
    else if (mark.type === "link" && typeof mark.attrs?.href === "string")
      m.link = { href: mark.attrs.href };
    else if (mark.type === "size")
      m.size = SIZE_FROM_ATTR[String(mark.attrs?.size)] ?? "normal";
  }
  return m;
}

function sameMarks(a: Marks, b: Marks): boolean {
  return (
    a.bold === b.bold &&
    a.italic === b.italic &&
    a.size === b.size &&
    (a.link?.href ?? null) === (b.link?.href ?? null)
  );
}

function inlinesFromPM(nodes: PMNode[] | undefined): Inline[] {
  const out: Inline[] = [];
  for (const n of nodes ?? []) {
    if (n.type === "hardBreak") out.push({ type: "hard_break" });
    else if (n.type === "footnoteRef")
      out.push({ type: "footnote_ref", id: String(n.attrs?.fid ?? "") });
    else if (n.type === "text" && n.text) {
      const marks = marksFromPM(n.marks);
      const prev = out[out.length - 1];
      if (prev?.type === "text" && sameMarks(prev.marks, marks))
        prev.text += n.text;
      else out.push({ type: "text", text: n.text, marks });
    }
  }
  return out;
}

function paragraphFromPM(n: PMNode): Paragraph {
  return { inlines: inlinesFromPM(n.content) };
}

function listFromPM(n: PMNode): List {
  const items: ListItem[] = (n.content ?? [])
    .filter((c) => c.type === "listItem")
    .map((item) => {
      const [first, second] = item.content ?? [];
      return {
        inlines:
          first?.type === "paragraph" ? inlinesFromPM(first.content) : [],
        sublist:
          second &&
          (second.type === "bulletList" || second.type === "orderedList")
            ? listFromPM(second)
            : null,
      };
    });
  const ordered = n.type === "orderedList";
  return { ordered, start: ordered ? Number(n.attrs?.start ?? 1) : 1, items };
}

function blockFromPM(n: PMNode): Block | null {
  switch (n.type) {
    case "paragraph":
      return { type: "paragraph", ...paragraphFromPM(n) };
    case "heading":
      return {
        type: "heading",
        level: Number(n.attrs?.level ?? 1),
        inlines: inlinesFromPM(n.content),
      };
    case "blockquote": {
      const kids = n.content ?? [];
      const attr = kids.find((k) => k.type === "attribution");
      return {
        type: "block_quote",
        blocks: kids.filter((k) => k.type === "paragraph").map(paragraphFromPM),
        attribution: attr ? inlinesFromPM(attr.content) : null,
      };
    }
    case "bulletList":
    case "orderedList":
      return { type: "list", ...listFromPM(n) };
    case "rawBlock":
      return { type: "raw", text: String(n.attrs?.text ?? "") };
    default:
      return null;
  }
}

/** The AST for an editor document, with the document's front matter. */
export function fromProseMirror(doc: PMNode, meta: Meta): Document {
  const blocks: Block[] = [];
  const footnotes: Footnote[] = [];
  for (const n of doc.content ?? []) {
    if (n.type === "footnotes") {
      for (const f of n.content ?? []) {
        if (f.type === "footnote")
          footnotes.push({
            id: String(f.attrs?.id ?? ""),
            inlines: inlinesFromPM(f.content),
          });
      }
      continue;
    }
    const block = blockFromPM(n);
    if (block) blocks.push(block);
  }
  return { meta, blocks, footnotes };
}
