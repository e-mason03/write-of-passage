import { $, browser, expect } from "@wdio/globals";
import fs from "node:fs";
import path from "node:path";

// Ctrl+Q saves first. Last in the run: it closes the app.
const home = process.env.WOP_E2E_HOME as string;
const file = path.join(home, "WriteOfPassage", "Quitting", "Last words.md");

type Win = Window & {
  __wopEditor: {
    commands: {
      focus: (p?: unknown) => boolean;
      insertContent: (c: unknown) => boolean;
    };
  };
};

describe("Quitting", () => {
  it("saves unsaved changes when Ctrl+Q is pressed", async () => {
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(
      file,
      "---\nid: 4b8d2e3f-0000-4000-8000-000000000004\ntitle: Last words\n---\n\nBefore.\n",
    );
    await $("aside[aria-label='Projects']").waitForDisplayed();
    await browser.waitUntil(() =>
      browser.execute(
        () => document.body.textContent?.includes("Quitting") ?? false,
      ),
    );
    await browser.keys(["Control", "p"]);
    await $("input[aria-label='Document title']").setValue("Last words");
    await browser.keys("Enter");
    await browser.waitUntil(async () =>
      (await $(".statusbar .save-state").getText()).startsWith("Saved"),
    );
    await browser.execute(() => {
      const ed = (window as unknown as Win).__wopEditor;
      ed.commands.focus("end");
      ed.commands.insertContent(" Typed just before quitting.");
    });
    // Straight away, well inside the autosave delay. The window can close
    // before the key is released, which ends the WebDriver session.
    await browser.keys(["Control", "q"]).catch((e: unknown) => {
      if (!/session (deleted|terminated)|invalid session id/i.test(String(e)))
        throw e;
    });
    await browser.waitUntil(
      () =>
        fs.readFileSync(file, "utf8").includes("Typed just before quitting."),
      { timeout: 10_000, timeoutMsg: "the change wasn't saved on quit" },
    );
    // The window goes once the save is done.
    await browser.waitUntil(
      async () => {
        try {
          await browser.getTitle();
          return false;
        } catch {
          return true;
        }
      },
      { timeout: 10_000, timeoutMsg: "the app didn't close" },
    );
    expect(fs.readFileSync(file, "utf8")).toContain("Before.");
  });
});
