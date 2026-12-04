import { $, browser, expect } from "@wdio/globals";
import fs from "node:fs";
import path from "node:path";

// Phase 3 end-to-end tests: version history and backups. Runs after the
// Phase 2 specs, which create the library.
const home = process.env.WOP_E2E_HOME as string;
const backups = path.join(home, "Backups");

type Win = Window & {
  __wopEditor: {
    getText: () => string;
    commands: {
      insertContent: (c: unknown) => boolean;
      focus: (p?: unknown) => boolean;
      selectAll: () => boolean;
    };
  };
  __TAURI_INTERNALS__: {
    invoke: (cmd: string, args?: unknown) => Promise<unknown>;
  };
};

const editorText = () =>
  browser.execute(() => (window as unknown as Win).__wopEditor.getText());

async function waitSaved() {
  await browser.waitUntil(
    async () =>
      (await $(".statusbar .save-state")
        .getText()
        .catch(() => "")) === "Saved",
    { timeoutMsg: "the document wasn't saved" },
  );
}

/** Replaces the document's text through the editor, as typing would. */
async function setText(text: string) {
  await browser.execute((t) => {
    const ed = (window as unknown as Win).__wopEditor;
    ed.commands.focus("end");
    ed.commands.selectAll();
    ed.commands.insertContent(t);
  }, text);
  await browser
    .waitUntil(
      async () => (await $(".statusbar .save-state").getText()) !== "Saved",
      { timeout: 3000 },
    )
    .catch(() => {});
  await waitSaved();
}

describe("Phase 3: version history and backups", () => {
  before(async () => {
    const dir = path.join(home, "WriteOfPassage", "Phase Three");
    fs.mkdirSync(dir, { recursive: true });
    fs.writeFileSync(
      path.join(dir, "History test.md"),
      "---\nid: 3a7c1d2e-0000-4000-8000-000000000003\ntitle: History test\n---\n\nStarting text.\n",
    );
    await $("aside[aria-label='Projects']").waitForDisplayed();
    await browser.waitUntil(() =>
      browser.execute(
        () => document.body.textContent?.includes("Phase Three") ?? false,
      ),
    );
    // The library has well over 1,000 words and no backup folder, so the
    // one-time reminder appears.
    const nag = $("div[role='dialog'][aria-label='Back up your writing']");
    await nag.waitForDisplayed();
    await $("button=Not now").click();
    await nag.waitForExist({ reverse: true });
    await browser.keys(["Control", "p"]);
    const input = $("input[aria-label='Document title']");
    await input.waitForDisplayed();
    await input.setValue("History test");
    await browser.keys("Enter");
    await browser.waitUntil(async () =>
      (await editorText()).includes("Starting text."),
    );
  });

  it("saves a named version and restores it as an undoable edit", async () => {
    await setText("The first version of this chapter.");
    await browser.keys(["Control", "Shift", "h"]);
    const panel = $("aside[aria-label='Version history']");
    await panel.waitForDisplayed();

    await $("input[aria-label='Version name (optional)']").setValue(
      "Draft one",
    );
    await $("button=Save a version now").click();
    const named = $("button.history-entry*=Draft one");
    await named.waitForDisplayed();

    await setText("A rewrite that went badly.");
    await named.click();
    await browser.waitUntil(async () =>
      (await $(".history-doc").getText()).includes("first version"),
    );

    await $("label*=Show changes").click();
    await $(".history-diff ins").waitForDisplayed();

    await $("button=Restore this version").click();
    await browser.waitUntil(async () =>
      (await editorText()).includes("The first version of this chapter."),
    );
    await browser.execute(() =>
      (window as unknown as Win).__wopEditor.commands.focus(),
    );
    // TipTap focuses on the next frame; a key sent before that goes to the
    // Restore button instead.
    await browser.waitUntil(() =>
      browser.execute(
        () => document.activeElement?.closest(".ProseMirror") != null,
      ),
    );
    await browser.keys(["Control", "z"]);
    await browser.waitUntil(async () =>
      (await editorText()).includes("went badly"),
    );
    await waitSaved();
    // A before-restore snapshot was taken too.
    await $(
      ".history-entry .reason[aria-label='Before a restore']",
    ).waitForExist();

    await browser.keys(["Control", "Shift", "h"]);
    await $("aside[aria-label='Goals']").waitForDisplayed();
  });

  it("backs up to a folder, checks it, and lists it for restore", async () => {
    fs.mkdirSync(backups, { recursive: true });
    await browser.execute(
      (p) =>
        (window as unknown as Win).__TAURI_INTERNALS__.invoke(
          "backup_set_location",
          { path: p },
        ),
      backups,
    );
    // The folder dialog is native, so the location was set directly; reload
    // so the window reads the new settings.
    await browser.refresh();
    await $("aside[aria-label='Projects']").waitForDisplayed();
    await $("button=Settings").click();
    await $("button[role='tab']=Backups").click();
    await $("button=Back up now").click();
    const result = $(".backups p[role='status']");
    await result.waitForDisplayed({ timeout: 60_000 });
    expect(await result.getText()).toContain("Backed up");

    const base = fs
      .readdirSync(backups)
      .find((n) => n.startsWith("wop-backup-"));
    expect(base).toBeDefined();
    const snaps = fs
      .readdirSync(path.join(backups, base as string))
      .filter((n) => /_hourly$/.test(n));
    expect(snaps.length).toBe(1);
    const manifest = JSON.parse(
      fs.readFileSync(
        path.join(backups, base as string, snaps[0], "manifest.json"),
        "utf8",
      ),
    );
    expect(manifest.documents).toBeGreaterThan(0);

    await $("button=Restore…").click();
    const snapshot = $(".snapshot-list button");
    await snapshot.waitForDisplayed();
    await snapshot.click();
    await $("button.snap-node=History test").waitForDisplayed();
    await $("button.snap-node=History test").click();
    await $("label*=As a copy").waitForDisplayed();
    await browser.keys("Escape");
    await browser.keys("Escape");
    await browser.waitUntil(async () => !(await $(".dialog").isExisting()), {
      timeoutMsg: "the dialogs didn't close",
    });
    await browser.waitUntil(async () =>
      (await $(".backup-badge").getText()).startsWith("Backed up"),
    );
  });
});
