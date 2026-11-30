import { describe, expect, it } from "vitest";
import { MATCH_END, MATCH_START } from "../../lib/ipc";
import { snippetParts } from "./SearchPanel";

describe("snippetParts", () => {
  it("splits a snippet into plain and matched text", () => {
    const s = `…the ${MATCH_START}walk${MATCH_END}ing [notes] ${MATCH_START}café${MATCH_END}`;
    expect(snippetParts(s)).toEqual([
      { text: "…the ", match: false },
      { text: "walk", match: true },
      { text: "ing [notes] ", match: false },
      { text: "café", match: true },
    ]);
  });

  it("copes with an unclosed match", () => {
    expect(snippetParts(`a ${MATCH_START}b`)).toEqual([
      { text: "a ", match: false },
      { text: "b", match: true },
    ]);
  });
});
