import { describe, expect, it } from "vitest";
import fixtures from "../../tests/fixtures/wordcount.json";
import type { Block, Footnote } from "./ast";
import { countBlocks, countText } from "./wordcount";

interface Fixture {
  name: string;
  text?: string;
  blocks?: Block[];
  footnotes?: Footnote[];
  words: number;
  chars: number;
}

describe("word count", () => {
  it.each(fixtures as Fixture[])("$name", (f) => {
    const got =
      f.text !== undefined
        ? countText(f.text)
        : countBlocks(f.blocks ?? [], f.footnotes ?? []);
    expect(got).toEqual({ words: f.words, chars: f.chars });
  });
});
