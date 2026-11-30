// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import { normalizePastedHTML } from "./extensions/paste";

const clean = (html: string) =>
  normalizePastedHTML(html).replace(/\s+</g, "<").replace(/>\s+/g, ">");

describe("normalizePastedHTML", () => {
  it("joins the paragraphs of an item with line breaks", () => {
    expect(clean("<ul><li><p>one</p><p>two</p></li></ul>")).toBe(
      "<ul><li><p>one<br>two</p></li></ul>",
    );
  });

  it("moves lists deeper than 4 levels up to level 4", () => {
    const deep =
      "<ul><li>1<ul><li>2<ul><li>3<ul><li>4<ul><li>5a</li><li>5b<ul><li>6</li></ul></li></ul></li><li>4b</li></ul></li></ul></li></ul></li></ul>";
    expect(clean(deep)).toBe(
      "<ul><li>1<ul><li>2<ul><li>3<ul><li>4</li><li>5a</li><li>5b</li><li>6</li><li>4b</li></ul></li></ul></li></ul></li></ul>",
    );
  });

  it("keeps one nested list per item", () => {
    expect(
      clean("<ol><li>a<ul><li>b</li></ul><ul><li>c</li></ul></li></ol>"),
    ).toBe("<ol><li>a<ul><li>b</li><li>c</li></ul></li></ol>");
  });

  it("leaves other HTML alone", () => {
    const html = "<p>Hello <b>there</b></p>";
    expect(normalizePastedHTML(html)).toBe(html);
  });
});
