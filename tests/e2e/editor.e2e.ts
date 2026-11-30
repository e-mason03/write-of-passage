import { $, $$, browser, expect } from "@wdio/globals";
import fs from "node:fs";
import path from "node:path";

// Phase 2 end-to-end tests (spec §6). Runs after smoke.e2e.ts, which creates the library.
const home = process.env.WOP_E2E_HOME as string;
const library = path.join(home, "WriteOfPassage");
const openerLog = path.join(home, "opener.log");

type Win = Window & {
  __wopEditor: {
    getText: () => string;
    commands: {
      insertContent: (c: unknown) => boolean;
      focus: (p?: unknown) => boolean;
    };
    view: { dom: HTMLElement };
  };
};

const editorText = () =>
  browser.execute(() => (window as unknown as Win).__wopEditor.getText());

/** The tree row showing `name`: a library node, or with `trash`, an entry in Trash. Never Recent. */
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

/**
 * Opens a row's context menu from the keyboard. Right-clicks through
 * WebKitWebDriver stall for seconds and sometimes never return (SCRATCH-PAD.md).
 */
async function contextMenu(name: string, trash = false) {
  await (await row(name, trash)).click();
  await browser.keys(["Shift", "F10"]);
}

async function rename(name: string) {
  // WebKitWebDriver doesn't count the rename box as displayed, so wait for focus.
  await browser.waitUntil(
    async () =>
      (await browser.execute(() =>
        document.activeElement?.getAttribute("aria-label"),
      )) === "New name",
    { timeoutMsg: "the rename box didn't get focus" },
  );
  // Typed capitals are unreliable after pointer actions in WebKitWebDriver, so
  // set the value, and press Enter in the same step so a tree redraw can't reset it.
  await browser.execute((n) => {
    const input = document.activeElement as HTMLInputElement;
    input.value = n;
    input.dispatchEvent(
      new KeyboardEvent("keydown", { key: "Enter", bubbles: true }),
    );
  }, name);
}

async function menu(item: string) {
  const el = $(`li[role='menuitem']=${item}`);
  await el.waitForDisplayed();
  await el.click();
}

const read = (rel: string) => fs.readFileSync(path.join(library, rel), "utf8");
const waitFor = (rel: string, test: (text: string) => boolean, msg: string) =>
  browser.waitUntil(
    () => fs.existsSync(path.join(library, rel)) && test(read(rel)),
    { timeoutMsg: msg },
  );

async function waitSaved() {
  await browser.waitUntil(
    async () =>
      (await $(".statusbar .save-state")
        .getText()
        .catch(() => "")) === "Saved",
    { timeoutMsg: "the document wasn't saved" },
  );
}

async function quickOpen(title: string) {
  await browser.keys(["Control", "p"]);
  const input = $("input[aria-label='Document title']");
  await input.waitForDisplayed();
  await input.setValue(title);
  await browser.keys("Enter");
  await browser.waitUntil(async () => await $(".doc").isDisplayed());
}

const CHAPTER = "Novel/Part One/Chapter 1.md";
/** Where Chapter 1 is now; the tree tests move it around. */
let chapter = CHAPTER;

describe("Phase 2: writing and organizing", () => {
  it("creates a project, a folder and a document from the tree", async () => {
    await $("aside[aria-label='Projects']").waitForDisplayed();
    await $("button[aria-label='New project']").click();
    await rename("Novel");
    await browser.waitUntil(() =>
      fs.existsSync(path.join(library, "Novel/.project.json")),
    );

    await contextMenu("Novel");
    await menu("New folder");
    await rename("Part One");
    await browser.waitUntil(() =>
      fs.existsSync(path.join(library, "Novel/Part One/.folder.json")),
    );

    await (await row("Part One")).click();
    await browser.keys(["Control", "n"]);
    await rename("Chapter 1");
    await waitFor(
      CHAPTER,
      (t) => t.includes("title: Chapter 1"),
      "the document wasn't created",
    );
    await $(".doc").waitForDisplayed();
  });

  it("writes every format from the keyboard and saves it as Markdown", async () => {
    await $(".doc").click();
    const k = (...keys: string[]) => browser.keys(keys);
    // A burst of synthetic keys loses spaces in WebKitGTK; 15 ms apart they all arrive.
    const type = async (text: string) => {
      for (const ch of text) {
        await browser.keys(ch);
        await browser.pause(15);
      }
    };
    await k("Control", "Alt", "1");
    await type("The Road");
    await k("Enter");
    await type("Plain ");
    await k("Control", "b");
    await type("bold");
    await k("Control", "b");
    await type(" and ");
    await k("Control", "i");
    await type("italic");
    await k("Control", "i");
    await type(" and big");
    // Shift+Arrow selections are flaky through WebKitWebDriver, so select "big" directly.
    await browser.execute(() => {
      const e = (window as unknown as Win).__wopEditor as unknown as {
        state: { selection: { from: number } };
        commands: {
          setTextSelection: (r: { from: number; to: number }) => boolean;
        };
      };
      const end = e.state.selection.from;
      e.commands.setTextSelection({ from: end - 3, to: end });
    });
    await k("Control", "]");
    await k("End");
    await k("Control", "[");
    await type(". See https://example.com/road ");
    await k("Enter");
    await type("- First item");
    await k("Enter");
    await k("Tab");
    await type("Nested item");
    await k("Enter");
    await k("Enter");
    await k("Enter");
    await type("1. Numbered");
    await k("Enter");
    await k("Enter");
    await k("Control", "Shift", "q");
    await type("To be quoted");
    await k("Control", "Shift", "a");
    await type("Someone");
    await k("Enter");
    await type("Last line");
    await k("Control", "Alt", "f");
    await type("A note.");
    await waitSaved();

    const md = read(CHAPTER);
    for (const piece of [
      "# The Road\n",
      "Plain **bold** and *italic* and [big]{.size-lg}. See <https://example.com/road>",
      "- First item\n  - Nested item\n",
      "1. Numbered\n",
      "> To be quoted\n>\n> — Someone\n",
      "Last line[^1]\n",
      "[^1]: A note.\n",
    ])
      expect(md).toContain(piece);
  });

  it("restores everything after quitting and relaunching", async () => {
    await browser.reloadSession();
    await $("aside[aria-label='Projects']").waitForDisplayed();
    await quickOpen("Chapter 1");
    await expect($(".doc h1")).toHaveText("The Road");
    await expect($(".doc strong")).toHaveText("bold");
    await expect($(".doc em")).toHaveText("italic");
    await expect($(".doc .size-lg")).toHaveText("big");
    await expect($(".doc a[href='https://example.com/road']")).toBeExisting();
    await expect($(".doc ul ul li")).toHaveText("Nested item");
    await expect($(".doc > ol li")).toHaveText("Numbered");
    await expect($(".doc blockquote footer")).toHaveText("Someone");
    await expect($(".doc sup.footnote-ref[data-n='1']")).toBeExisting();
    await expect($(".doc li.footnote")).toHaveText(
      expect.stringContaining("A note."),
    );
  });

  it("reloads quietly when the file changes on disk and nothing is unsaved", async () => {
    const before = read(CHAPTER);
    fs.writeFileSync(
      path.join(library, CHAPTER),
      before.replace("Last line", "Last line, edited outside"),
    );
    await browser.waitUntil(
      async () => (await editorText()).includes("edited outside"),
      {
        timeoutMsg: "the editor didn't reload",
      },
    );
    await expect($(".banner*=changed on disk")).not.toBeExisting();
  });

  it("asks when the file changes on disk with unsaved edits", async () => {
    await browser.execute(() => {
      const e = (window as unknown as Win).__wopEditor;
      e.commands.focus("end");
      e.commands.insertContent(" Mine.");
    });
    const disk = read(CHAPTER).replace("Plain", "Theirs");
    fs.writeFileSync(path.join(library, CHAPTER), disk);
    await $(".banner*=This document changed on disk.").waitForDisplayed();
    await $("button=Compare").click();
    await $("[aria-label='Compare versions']").waitForDisplayed();
    expect(
      (await $$("[aria-label='Mine'] .diff-added")).length,
    ).toBeGreaterThan(0);
    await $("[aria-label='Compare versions']").$("button=Keep mine").click();
    await waitFor(
      CHAPTER,
      (t) => t.includes("Mine.") && !t.includes("Theirs"),
      "Keep mine didn't overwrite the disk version",
    );
  });

  it("moves a document with the context menu", async () => {
    await contextMenu("Chapter 1");
    await menu("Move to…");
    const novelId = JSON.parse(read("Novel/.project.json")).id;
    const target = $(`[aria-label^='Move'] input[value='${novelId}']`);
    await target.waitForExist();
    await target.click();
    await $("[aria-label^='Move']").$("button=Move").click();
    chapter = "Novel/Chapter 1.md";
    await waitFor(chapter, () => true, "Move to… didn't move the file");
    // The tree shows it in Novel, one level down.
    await browser.waitUntil(
      async () =>
        (await (
          await row("Chapter 1")
        )
          .parentElement()
          .getAttribute("aria-level")) === "2",
      { timeoutMsg: "the tree didn't show the move" },
    );
  });

  it("reorders with Alt+Up", async () => {
    await (await row("Chapter 1")).click();
    await browser.keys(["Alt", "ArrowUp"]);
    const chapterId = /^id: (.+)$/m.exec(read(chapter))?.[1];
    await browser.waitUntil(
      () => JSON.parse(read("Novel/.project.json")).order[0] === chapterId,
      {
        timeoutMsg: "Alt+Up didn't reorder",
      },
    );
  });

  it("trashes and restores, and undoes a rename with Ctrl+Z", async () => {
    await (await row("Chapter 1")).click();
    await browser.keys("Delete");
    await browser.waitUntil(() => !fs.existsSync(path.join(library, chapter)), {
      timeoutMsg: "Delete didn't trash it",
    });
    const trashed = fs.readdirSync(path.join(library, ".wop/trash"));
    expect(trashed.length).toBe(1);

    await (await row("Trash")).click();
    await contextMenu("Chapter 1", true);
    await menu("Restore");
    await waitFor(chapter, () => true, "Restore didn't put it back");

    await (await row("Chapter 1")).click();
    await browser.keys("F2");
    await rename("Renamed");
    await waitFor(
      path.join(path.dirname(chapter), "Renamed.md"),
      () => true,
      "F2 didn't rename",
    );
    await (await row("Renamed")).click();
    await browser.keys(["Control", "z"]);
    await waitFor(
      chapter,
      (t) => t.includes("title: Chapter 1"),
      "Ctrl+Z didn't undo the rename",
    );
  });

  it("finds a word typed seconds earlier", async () => {
    await quickOpen("Chapter 1");
    await browser.execute(() => {
      const e = (window as unknown as Win).__wopEditor;
      e.commands.focus("end");
      e.commands.insertContent(" zephyrine");
    });
    await browser.pause(3000);
    await browser.keys(["Control", "Shift", "f"]);
    const input = $("input[aria-label='Search all documents']");
    await input.waitForDisplayed();
    const treeShown = () =>
      browser.execute(
        () => !document.querySelector(".tree-box")?.hasAttribute("hidden"),
      );
    expect(await treeShown()).toBe(true);
    await input.setValue("zephyr");
    await browser.waitUntil(
      () =>
        browser.execute(() =>
          [...document.querySelectorAll(".results .title")].some(
            (t) => t.textContent === "Chapter 1",
          ),
        ),
      { timeoutMsg: "search didn't find the word" },
    );
    await browser.keys("Enter");
    await $(".doc .search-match").waitForDisplayed();
    await expect($(".doc .search-match")).toHaveText("zephyr");
    expect(await treeShown()).toBe(false);
    // An empty search box shows the tree again.
    await browser.execute(() => {
      const box = document.querySelector(
        "input[aria-label='Search all documents']",
      ) as HTMLInputElement;
      const set = Object.getOwnPropertyDescriptor(
        HTMLInputElement.prototype,
        "value",
      )?.set;
      set?.call(box, "");
      box.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await browser.waitUntil(treeShown, {
      timeoutMsg: "the tree didn't come back",
    });
    await $("button[aria-label='Close search']").click();
  });

  it("opens links only with Ctrl+click and drops unsafe pasted links", async () => {
    fs.rmSync(openerLog, { force: true });
    const link = $(".doc a[href='https://example.com/road']");
    await link.click();
    await browser.pause(500);
    expect(fs.existsSync(openerLog)).toBe(false);
    await browser.performActions([
      {
        type: "key",
        id: "keyboard",
        actions: [{ type: "keyDown", value: "" }],
      },
    ]);
    await link.click();
    await browser.releaseActions();
    await browser.waitUntil(() => fs.existsSync(openerLog), {
      timeoutMsg: "Ctrl+click didn't open the link",
    });
    expect(fs.readFileSync(openerLog, "utf8")).toBe(
      "open https://example.com/road\n",
    );

    await browser.execute(() => {
      const e = (window as unknown as Win).__wopEditor;
      e.commands.focus("end");
      const dt = new DataTransfer();
      dt.setData(
        "text/html",
        '<p><a href="javascript:alert(1)">evil</a> <a href="https://ok.example">fine</a></p>',
      );
      dt.setData("text/plain", "evil fine");
      e.view.dom.dispatchEvent(
        new ClipboardEvent("paste", {
          clipboardData: dt,
          bubbles: true,
          cancelable: true,
        }),
      );
    });
    await browser.waitUntil(async () => (await editorText()).includes("evil"));
    await expect($(".doc a[href^='javascript']")).not.toBeExisting();
    await expect($(".doc a[href='https://ok.example']")).toBeExisting();
  });

  it("never navigates away from the app", async () => {
    const before = await browser.execute(() => location.href);
    await browser.execute(() => {
      location.href = "https://example.com/";
    });
    await browser.pause(1500);
    expect(await browser.execute(() => location.href)).toBe(before);
    await expect($("aside[aria-label='Projects']")).toBeDisplayed();
  });

  it("moves a document by drag-and-drop", async () => {
    const src = await row("Chapter 1");
    const dst = await row("Part One");
    // The events a mouse drag fires, since WebDriver can't drive HTML5 drag-and-drop.
    await browser.execute(
      (s, d) => {
        const from = s as unknown as HTMLElement;
        const to = d as unknown as HTMLElement;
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
    chapter = CHAPTER;
    await waitFor(chapter, () => true, "drag-and-drop didn't move the file");
  });

  it("loses at most the last 10 seconds of typing when killed", async () => {
    await quickOpen("Chapter 1");
    await waitSaved();
    const start = await browser.execute(() => {
      const e = (window as unknown as Win).__wopEditor;
      e.commands.focus("end");
      e.commands.insertContent({ type: "paragraph" });
      let i = 0;
      const begin = Date.now();
      setInterval(() => e.commands.insertContent(` w${i++}`), 100);
      return begin;
    });
    await browser.pause(13_000);
    const killedAt = Date.now();
    killApp();
    await browser.reloadSession().catch(() => browser.reloadSession());
    const text = read(chapter);
    const words = [...text.matchAll(/ w(\d+)/g)].map((m) => Number(m[1]));
    const last = Math.max(-1, ...words);
    // Every word typed more than 10 seconds before the kill was saved.
    const mustHave = Math.floor((killedAt - 10_000 - start) / 100) - 2;
    expect(last).toBeGreaterThanOrEqual(mustHave);
    await $("aside[aria-label='Projects']").waitForDisplayed();
  });
});

/** kill -9 the app started for this run (found by its throwaway HOME). */
function killApp() {
  for (const pid of fs.readdirSync("/proc").filter((p) => /^\d+$/.test(p))) {
    try {
      const cmd = fs.readFileSync(`/proc/${pid}/cmdline`, "utf8");
      const env = fs.readFileSync(`/proc/${pid}/environ`, "utf8").split("\0");
      if (cmd.includes("write-of-passage") && env.includes(`HOME=${home}`))
        process.kill(Number(pid), "SIGKILL");
    } catch {
      // Gone, or not ours to read.
    }
  }
}
