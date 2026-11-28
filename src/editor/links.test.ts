import { describe, expect, it } from "vitest";
import fixtures from "../../tests/fixtures/urls.json";
import { completeHref, findAutolink, isValidHref } from "./links";

describe("isValidHref", () => {
  it("agrees with the Rust check on every shared fixture", () => {
    expect(fixtures.length).toBeGreaterThan(20);
    for (const f of fixtures) {
      expect([f.href, isValidHref(f.href)]).toEqual([f.href, f.valid]);
    }
  });

  it("rejects URLs over 2,048 bytes", () => {
    const ok = `https://x.com/${"a".repeat(2048 - 14)}`;
    expect(isValidHref(ok)).toBe(true);
    expect(isValidHref(`${ok}a`)).toBe(false);
  });
});

describe("completeHref", () => {
  it("keeps a valid URL as it is", () => {
    expect(completeHref(" https://x.com/a ")).toEqual({
      href: "https://x.com/a",
      completed: false,
    });
  });

  it("adds https:// to a bare domain and mailto: to an address", () => {
    expect(completeHref("example.com")).toEqual({
      href: "https://example.com",
      completed: true,
    });
    expect(completeHref("example.com:8080/x")).toEqual({
      href: "https://example.com:8080/x",
      completed: true,
    });
    expect(completeHref("me@example.com")).toEqual({
      href: "mailto:me@example.com",
      completed: true,
    });
  });

  it("explains anything still invalid", () => {
    for (const bad of ["", "javascript:alert(1)", "ftp://x.com", "a b"]) {
      expect(completeHref(bad)).toEqual({
        error: "Only web (https://) and email links are supported",
      });
    }
  });
});

describe("findAutolink", () => {
  it("finds a URL typed with its scheme", () => {
    expect(findAutolink("see https://x.com/a")).toEqual({
      start: 4,
      end: 19,
      href: "https://x.com/a",
    });
  });

  it("adds https:// to www addresses", () => {
    expect(findAutolink("www.example.com")).toEqual({
      start: 0,
      end: 15,
      href: "https://www.example.com",
    });
  });

  it("leaves trailing punctuation out", () => {
    expect(findAutolink("(see https://x.com/a).")).toEqual({
      start: 5,
      end: 20,
      href: "https://x.com/a",
    });
    expect(findAutolink("https://en.wikipedia.org/wiki/A_(b)")?.href).toBe(
      "https://en.wikipedia.org/wiki/A_(b)",
    );
  });

  it("finds mailto: links but nothing with another scheme", () => {
    expect(findAutolink("mailto:me@x.com")?.href).toBe("mailto:me@x.com");
    expect(findAutolink("ftp://x.com")).toBeNull();
    expect(findAutolink("javascript:alert(1)")).toBeNull();
    expect(findAutolink("plain words")).toBeNull();
    expect(findAutolink("https://")).toBeNull();
  });
});
