import { describe, expect, it } from "vitest";
import { smartQuote } from "./smartQuotes";

describe("smartQuote", () => {
  it("opens at the start, after spaces and after opening brackets", () => {
    for (const before of ["", " ", "\n", "(", "[", "“"]) {
      expect(smartQuote(before, '"')).toBe("“");
      expect(smartQuote(before, "'")).toBe("‘");
    }
  });

  it("closes after a word or punctuation", () => {
    expect(smartQuote("word", '"')).toBe("”");
    expect(smartQuote("end.", '"')).toBe("”");
    expect(smartQuote("‘inner’", '"')).toBe("”");
  });

  it("makes apostrophes in contractions", () => {
    expect(smartQuote("don", "'")).toBe("’");
    expect(smartQuote("rock ‘n", "'")).toBe("’");
    expect(smartQuote("James", "'")).toBe("’");
  });

  it("opens after an em dash or en dash", () => {
    expect(smartQuote("said—", '"')).toBe("“");
    expect(smartQuote("1990–", "'")).toBe("‘");
  });
});
