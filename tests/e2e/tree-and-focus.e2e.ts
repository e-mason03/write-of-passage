import { $, browser, expect } from "@wdio/globals";
import fs from "node:fs";
import path from "node:path";

// Fixes from the first hands-on test. Runs after editor.e2e.ts, on its library.
const home = process.env.WOP_E2E_HOME as string;
const library = path.join(home, "WriteOfPassage");

async function row(name: string, trash = false) {
  const find = () =>
    browser.execute(
      (n, inTrash) =>
        [...document.querySelectorAll(".tree-row")]
          .filter((e) => {
            const id = e.getAttribute("data-row-id") ?? "";
            return inTrash
              ? id.startsWith("trash:") && id !== "trash:"
              : id === "trash:" ||
                  (!id.startsWith("recent:") && !id.startsWith("trash:"));
          })
          .find((e) => e.querySelector(".name")?.textContent === n)
          ?.getAttribute("data-row-id") ?? null,
      name,
      trash,
    );
  await browser.waitUntil(async () => (await find()) !== null, {
    timeoutMsg: `no tree row named ${name}`,
  });
  return $(`[data-row-id="${await find()}"]`);
}

/** Makes sure a folder's row is open, so its children are in the tree. */
async function expand(name: string) {
  const r = await row(name);
  if ((await r.parentElement().getAttribute("aria-expanded")) !== "true") {
    await r.click();
    await browser.waitUntil(
      async () =>
        (await (
          await row(name)
        )
          .parentElement()
          .getAttribute("aria-expanded")) === "true",
    );
  }
}

async function menu(item: string) {
  const el = $(`li[role='menuitem']=${item}`);
  await el.waitForDisplayed();
  await el.click();
}

/** Opens a row's context menu with Shift+F10 (right-clicks stall in WebKitWebDriver). */
/** Clicks a row, finding it again if the tree redrew it in between. */
async function clickRow(name: string, trash = false) {
  for (let attempt = 0; ; attempt++) {
    try {
      return await (await row(name, trash)).click();
    } catch (e) {
      if (attempt >= 3 || !String(e).includes("stale")) throw e;
      await browser.pause(200);
    }
  }
}

async function contextMenu(name: string, trash = false) {
  await clickRow(name, trash);
  await browser.keys(["Shift", "F10"]);
}

const exists = (rel: string) => fs.existsSync(path.join(library, rel));
const alive = () => browser.execute(() => document.title !== undefined);
const focusMode = () =>
  browser.execute(() => !!document.querySelector(".editor-pane.focus-mode"));

describe("Tree and focus mode fixes", () => {
  before(async () => {
    await $("aside[aria-label='Projects']").waitForDisplayed();
  });

  for (const which of ["Part One", "Chapter 1"]) {
    it(`enters focus mode with Ctrl+Shift+Enter while “${which}” is selected in the tree`, async () => {
      await (await row(which)).click();
      await browser.keys(["Control", "Shift", "Enter"]);
      await browser.waitUntil(focusMode, {
        timeoutMsg: "focus mode didn't start",
      });
      expect(await alive()).toBe(true);
      await expect($(".focus-exit")).toHaveText(expect.stringContaining("Esc"));
      await browser.keys("Escape");
      await browser.waitUntil(async () => !(await focusMode()), {
        timeoutMsg: "Esc didn't leave",
      });
    });
  }

  it("fills the screen with the document in focus mode, even when it's short", async () => {
    await (await row("Chapter 1")).click();
    await browser.keys("Enter");
    await browser.keys(["Control", "Shift", "Enter"]);
    await browser.waitUntil(focusMode);
    // At least as tall as the pane, so its outline reaches the bottom of the screen.
    const fills = await browser.execute(() => {
      const doc = document.querySelector(".doc") as HTMLElement;
      const pane = document.querySelector(".doc-scroll") as HTMLElement;
      const bottom = pane.getBoundingClientRect().bottom;
      return (
        doc.offsetHeight >= pane.clientHeight - 1 &&
        Math.abs(window.innerHeight - bottom) < 2
      );
    });
    await browser.keys("Escape");
    expect(fills).toBe(true);
  });

  it("makes a new document with Ctrl+N while the Projects panel is hidden", async () => {
    await (await row("Part One")).click();
    await browser.keys(["Control", "\\"]);
    await $("button[aria-label='Show Projects panel']").waitForDisplayed();
    const before = fs.readdirSync(path.join(library, "Novel/Part One")).length;
    await browser.keys(["Control", "n"]);
    await browser.waitUntil(() => exists("Novel/Part One/Untitled.md"), {
      timeoutMsg: "Ctrl+N didn't make a document",
    });
    expect(fs.readdirSync(path.join(library, "Novel/Part One")).length).toBe(
      before + 1,
    );
    await browser.waitUntil(() =>
      browser.execute(
        () =>
          document.activeElement?.classList.contains("ProseMirror") ?? false,
      ),
    );
    await $("button[aria-label='Show Projects panel']").click();
  });

  it("shows a folder's word count in the status bar, by the rule in Settings", async () => {
    await (await row("Part One")).click();
    await browser.waitUntil(async () =>
      (
        await $(".statusbar [aria-label='Folder statistics']")
          .getText()
          .catch(() => "")
      ).includes("Part One"),
    );
    await expect($(".statusbar [aria-label='Folder statistics']")).toHaveText(
      expect.stringMatching(/sum of 2 documents/),
    );
    await expand("Part One");
    await contextMenu("Chapter 1");
    await menu("Count this for “Part One”");
    const settings = path.join(home, "config/write-of-passage/settings.json");
    const json = JSON.parse(fs.readFileSync(settings, "utf8"));
    expect(json.view.folder_count).toBe("sum");
    await browser.waitUntil(
      () =>
        JSON.parse(
          fs.readFileSync(
            path.join(library, "Novel/Part One/.folder.json"),
            "utf8",
          ),
        ).count_doc,
    );
  });

  it("moves a project into a folder and back to the top level", async () => {
    await $("button[aria-label='New project']").click();
    await browser.waitUntil(
      async () =>
        (await browser.execute(() =>
          document.activeElement?.getAttribute("aria-label"),
        )) === "New name",
    );
    // One step, so a tree redraw can't reset the value before Enter.
    await browser.execute(() => {
      const input = document.activeElement as HTMLInputElement;
      input.value = "Short pieces";
      input.dispatchEvent(
        new KeyboardEvent("keydown", { key: "Enter", bubbles: true }),
      );
    });
    await browser.waitUntil(() => exists("Short pieces/.project.json"));

    await contextMenu("Short pieces");
    await menu("Move to…");
    const partOne = JSON.parse(
      fs.readFileSync(
        path.join(library, "Novel/Part One/.folder.json"),
        "utf8",
      ),
    ).id;
    await $(`[aria-label^='Move'] input[value='${partOne}']`).click();
    await $("[aria-label^='Move']").$("button=Move").click();
    await browser.waitUntil(
      () => exists("Novel/Part One/Short pieces/.folder.json"),
      {
        timeoutMsg: "the project didn't become a folder",
      },
    );

    await (await row("Short pieces")).click();
    await browser.keys(["Control", "z"]);
    await browser.waitUntil(() => exists("Short pieces/.project.json"), {
      timeoutMsg: "Ctrl+Z didn't put the project back",
    });
  });

  it("restores a document by dragging it out of Trash into a folder", async () => {
    await expand("Part One");
    await (await row("Untitled")).click();
    await browser.keys("Delete");
    await browser.waitUntil(() => !exists("Novel/Part One/Untitled.md"));
    await expand("Trash");
    // Ids, not elements: the tree redraws its rows, which makes elements stale.
    const src = await (await row("Untitled", true)).getAttribute("data-row-id");
    const dst = await (await row("Short pieces")).getAttribute("data-row-id");
    await browser.execute(
      (s, d) => {
        const from = document.querySelector(
          `[data-row-id="${s}"]`,
        ) as HTMLElement;
        const to = document.querySelector(
          `[data-row-id="${d}"]`,
        ) as HTMLElement;
        const dt = new DataTransfer();
        const r = to.getBoundingClientRect();
        const at = {
          clientX: r.left + r.width / 2,
          clientY: r.top + r.height / 2,
        };
        const fire = (el: Element, type: string, pos = at) =>
          el.dispatchEvent(
            new DragEvent(type, {
              bubbles: true,
              cancelable: true,
              dataTransfer: dt,
              ...pos,
            }),
          );
        const fr = from.getBoundingClientRect();
        fire(from, "dragstart", { clientX: fr.left + 10, clientY: fr.top + 5 });
        fire(to, "dragenter");
        fire(to, "dragover");
        fire(to, "drop");
        fire(from, "dragend");
      },
      src,
      dst,
    );
    await browser.waitUntil(() => exists("Short pieces/Untitled.md"), {
      timeoutMsg: "dropping the Trash entry didn't restore it there",
    });
  });

  it("lists the keyboard shortcuts", async () => {
    await browser.keys(["Control", "/"]);
    await $("[aria-label='Keyboard shortcuts']").waitForExist();
    await expect($("[aria-label='Keyboard shortcuts']")).toHaveText(
      expect.stringContaining("Ctrl+Shift+Enter"),
    );
    await browser.keys("Escape");
    // Its overlay would catch the next test's clicks.
    await $("[aria-label='Keyboard shortcuts']").waitForExist({
      reverse: true,
      timeoutMsg: "Esc didn't close the shortcuts list",
    });
  });

  it("has no Close button on the delete-permanently confirmation", async () => {
    await expand("Short pieces");
    await clickRow("Untitled");
    await browser.keys("Delete");
    await expand("Trash");
    await contextMenu("Untitled", true);
    await menu("Delete permanently…");
    const dialog = $("[aria-label='Delete permanently']");
    await dialog.waitForExist();
    await expect(dialog.$("button=Close")).not.toBeExisting();
    await dialog.$("button=Cancel").click();
  });
});
