import { $, browser, expect } from "@wdio/globals";
import fs from "node:fs";
import path from "node:path";

// The Phase 0 smoke test (spec §8), plus the Phase 1 storage commands.
const home = process.env.WOP_E2E_HOME as string;
const libraryPath = path.join(home, "WriteOfPassage");
const settingsPath = path.join(home, "config/write-of-passage/settings.json");

const cssVar = (name: string) =>
  browser.execute(
    (n) =>
      getComputedStyle(document.documentElement)
        .getPropertyValue(n)
        .trim()
        .toUpperCase(),
    name,
  );

describe("Phase 0 smoke test", () => {
  it("starts and shows the first-run library picker", async () => {
    await expect($("h1")).toHaveText("Write of Passage");
    await expect($("button*=Create library at")).toBeDisplayed();
  });

  it("creates a library and saves settings with a device id", async () => {
    await $("button*=Create library at").click();
    await expect($("aside[aria-label='Projects']")).toBeDisplayed();

    expect(fs.existsSync(path.join(libraryPath, ".wop/library.json"))).toBe(
      true,
    );
    const settings = JSON.parse(fs.readFileSync(settingsPath, "utf8"));
    expect(settings.device_id).toMatch(/^[0-9a-f-]{36}$/);
    expect(settings.library_path).toBe(libraryPath);
  });

  it("changes --wop-bg when the palette is switched", async () => {
    const before = await cssVar("--wop-bg");
    await $("button=Settings").click();
    await $("button[aria-label='Palette 2']").click();
    await browser.waitUntil(async () => (await cssVar("--wop-bg")) !== before, {
      timeoutMsg: "--wop-bg didn't change",
    });
    // Palette 2's background in whichever variant the desktop resolves to.
    expect(["#0D0D0D", "#E8E8E8"]).toContain(await cssVar("--wop-bg"));
    const settings = JSON.parse(fs.readFileSync(settingsPath, "utf8"));
    expect(settings.theme.palette).toBe(2);
  });
});

// Calls a backend command from the page, as the UI will.
const invoke = <T>(cmd: string, args?: Record<string, unknown>) =>
  browser.execute(
    (c, a) =>
      (
        window as unknown as {
          __TAURI_INTERNALS__: {
            invoke: (c: string, a?: unknown) => Promise<unknown>;
          };
        }
      ).__TAURI_INTERNALS__.invoke(c, a),
    cmd,
    args,
  ) as Promise<T>;

interface Node {
  id: string;
  name: string;
  children: Node[];
}

describe("Phase 1 storage", () => {
  const id = "3f0b2a4e-5a2f-4b8e-9c1d-7c1e9a52aaaa";
  const file = path.join(libraryPath, "Essays", "walk.md");
  // Not canonical: `*` bullets and a missing blank line after the front matter.
  const original = `---\nid: ${id}\ntitle: On Walking\n---\n* first step\n* second step\n`;

  it("indexes a file added outside the app", async () => {
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, original);
    await browser.waitUntil(
      async () => {
        const tree = await invoke<Node[]>("library_tree");
        return tree.some((p) => p.children.some((d) => d.id === id));
      },
      { timeoutMsg: "the watcher didn't pick up the new file" },
    );
  });

  it("loads and closes it without rewriting it", async () => {
    const loaded = await invoke<{ meta: unknown; ast: unknown; hash: string }>(
      "doc_load",
      { id },
    );
    const saved = await invoke<{ written: boolean }>("doc_save", {
      id,
      meta: loaded.meta,
      ast: loaded.ast,
      baseHash: loaded.hash,
      dirty: false,
    });
    expect(saved.written).toBe(false);
    expect(fs.readFileSync(file, "utf8")).toBe(original);
  });

  it("finds it with full-text search", async () => {
    const hits = await invoke<{ id: string }[]>("search", {
      query: "second",
      limit: 5,
    });
    expect(hits.map((h) => h.id)).toEqual([id]);
  });
});
