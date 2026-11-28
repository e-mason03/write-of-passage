// Generated from src-tauri/src/storage/ast.rs by `UPDATE_BINDINGS=1 cargo test bindings`. Don't edit.

export type Document = { meta: Meta, blocks: Array<Block>, footnotes: Array<Footnote>, };

export type DocBody = { blocks: Array<Block>, footnotes: Array<Footnote>, };

export type Meta = { id: string | null, title: string | null, font: string | null, size: number | null, created: string | null, last_device: string | null, extra: Array<ExtraKey>, };

export type ExtraKey = { key: string, source: string, };

export type Block = { "type": "paragraph" } & Paragraph | { "type": "heading", level: number, inlines: Array<Inline>, } | { "type": "block_quote", blocks: Array<Paragraph>, attribution: Array<Inline> | null, } | { "type": "list" } & List | { "type": "raw", text: string, };

export type Paragraph = { inlines: Array<Inline>, };

export type List = { ordered: boolean, 
/**
 * 1 for bulleted lists.
 */
start: number, items: Array<ListItem>, };

export type ListItem = { inlines: Array<Inline>, sublist: List | null, };

export type Inline = { "type": "text", text: string, marks: Marks, } | { "type": "hard_break" } | { "type": "footnote_ref", id: string, };

export type Marks = { bold: boolean, italic: boolean, size: Size, link: Link | null, };

export type Size = "small" | "normal" | "large" | "xlarge";

export type Link = { href: string, };

export type Footnote = { id: string, inlines: Array<Inline>, };
