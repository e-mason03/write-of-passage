// Mirrors src-tauri/src/storage/wordcount.rs (Phase 1 spec §8). The Rust count
// is authoritative for stats; this one is the editor's live display.
import type { Block, Footnote, Inline, List } from "./ast";

export interface Counts {
  words: number;
  chars: number;
}

const words = new Intl.Segmenter("und", { granularity: "word" });
const graphemes = new Intl.Segmenter("und", { granularity: "grapheme" });

// ICU splits these scripts with dictionaries; UAX #29, which Rust follows, doesn't.
const DICTIONARY_SCRIPT =
  /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Thai}\p{Script=Lao}\p{Script=Khmer}\p{Script=Myanmar}]/u;
// UAX #29's Katakana class: runs of it are one word.
const KATAKANA = /^[\p{Script=Katakana}〱-〵゛゜゠ーｰ]+$/u;
const LETTER_OR_DIGIT = /[\p{L}\p{N}]/u;

/** UAX #29 words in a segment ICU joined by dictionary. */
function uaxWords(segment: string): number {
  let count = 0;
  let inKatakana = false;
  for (const { segment: g } of graphemes.segment(segment)) {
    if (KATAKANA.test(g)) {
      if (!inKatakana) count++;
      inKatakana = true;
      continue;
    }
    inKatakana = false;
    if (LETTER_OR_DIGIT.test(g)) count++;
  }
  return count;
}

export function countText(text: string): Counts {
  let w = 0;
  for (const s of words.segment(text)) {
    if (!s.isWordLike) continue;
    w += DICTIONARY_SCRIPT.test(s.segment) ? uaxWords(s.segment) : 1;
  }
  let chars = 0;
  for (const { segment: g } of graphemes.segment(text)) {
    if (g !== "\n" && g !== "\r\n" && g !== "\r") chars++;
  }
  return { words: w, chars };
}

function add(a: Counts, b: Counts): Counts {
  return { words: a.words + b.words, chars: a.chars + b.chars };
}

/** Hard breaks and footnote references separate words but add no characters. */
function textOf(x: Inline): string {
  return x.type === "text" ? x.text : "\n";
}

function hrefOf(x: Inline): string | null {
  return x.type === "text" ? (x.marks.link?.href ?? null) : null;
}

/** A link whose text is its own URL counts as one word. */
export function countInlines(inlines: Inline[]): Counts {
  let total: Counts = { words: 0, chars: 0 };
  let chunk = "";
  let i = 0;
  while (i < inlines.length) {
    const href = hrefOf(inlines[i]);
    if (href === null) {
      chunk += textOf(inlines[i]);
      i++;
      continue;
    }
    let j = i;
    let text = "";
    while (j < inlines.length && hrefOf(inlines[j]) === href) {
      text += textOf(inlines[j]);
      j++;
    }
    if (text === href || `mailto:${text}` === href) {
      total = add(total, countText(chunk));
      chunk = "";
      total = add(total, { words: 1, chars: countText(text).chars });
    } else {
      chunk += text;
    }
    i = j;
  }
  return add(total, countText(chunk));
}

function countList(list: List): Counts {
  let total: Counts = { words: 0, chars: 0 };
  for (const item of list.items) {
    total = add(total, countInlines(item.inlines));
    if (item.sublist) total = add(total, countList(item.sublist));
  }
  return total;
}

export function countBlocks(blocks: Block[], footnotes: Footnote[]): Counts {
  let total: Counts = { words: 0, chars: 0 };
  for (const b of blocks) {
    switch (b.type) {
      case "paragraph":
      case "heading":
        total = add(total, countInlines(b.inlines));
        break;
      case "block_quote":
        for (const p of b.blocks) total = add(total, countInlines(p.inlines));
        if (b.attribution) total = add(total, countInlines(b.attribution));
        break;
      case "list":
        total = add(total, countList(b));
        break;
      case "raw":
        total = add(total, countText(b.text));
        break;
    }
  }
  for (const f of footnotes) total = add(total, countInlines(f.inlines));
  return total;
}
