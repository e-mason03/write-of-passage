import { $, browser, expect } from "@wdio/globals";
import fs from "node:fs";
import path from "node:path";

// Phase 4 end to end (spec §8): a goal, 50 words typed, progress within 3
// seconds, and the same progress after quitting and relaunching.
const home = process.env.WOP_E2E_HOME as string;
const project = "Goal Test";
const card = `li.goal-card[aria-label='Words · this week · ${project}']`;

type Win = Window & {
  __wopEditor: {
    commands: {
      focus: (p?: unknown) => boolean;
      insertContent: (c: unknown) => boolean;
    };
  };
};

async function showGoals() {
  await $("aside[aria-label='Projects']").waitForDisplayed();
  const tab = $("button[aria-label='Show Goals panel']");
  if (await tab.isExisting()) await tab.click();
  await $("aside[aria-label='Goals']").waitForDisplayed();
}

async function adjust(words: number, remove: boolean) {
  await $("button=Add entry ▾").click();
  await $("li[role='menuitem']=Adjust words…").click();
  const dialog = $("div[role='dialog'][aria-label='Adjust words']");
  await dialog.waitForDisplayed();
  await dialog.$("input[type='number']").setValue(String(words));
  if (remove) await dialog.$("label=Take these words away").click();
  await dialog.$(`label=${project}`).click();
  await dialog.$("button=Add entry").click();
  await dialog.waitForExist({ reverse: true });
}

const amount = () =>
  $(`${card} .amount`)
    .getText()
    .catch(() => "");

describe("Phase 4: goals", () => {
  before(async () => {
    const dir = path.join(home, "WriteOfPassage", project);
    fs.mkdirSync(dir, { recursive: true });
    fs.writeFileSync(
      path.join(dir, "Goal words.md"),
      "---\nid: 5c9e3f40-0000-4000-8000-000000000005\ntitle: Goal words\n---\n\nStart.\n",
    );
    await showGoals();
    await browser.waitUntil(() =>
      browser.execute(
        (p) => document.body.textContent?.includes(p) ?? false,
        project,
      ),
    );
  });

  it("creates a goal for one project", async () => {
    await $("button=+ New goal").click();
    const dialog = $("div[role='dialog'][aria-label='New goal']");
    await dialog.waitForDisplayed();
    const target = $("input[aria-label='Target']");
    await target.clearValue();
    await target.setValue("100");
    await dialog.$(`label=${project}`).click();
    await dialog.$("button=Create goal").click();
    await dialog.waitForExist({ reverse: true });
    await $(card).waitForDisplayed();
    await browser.waitUntil(async () => (await amount()) === "0 / 100");
  });

  it("counts 50 typed words within 3 seconds", async () => {
    await browser.keys(["Control", "p"]);
    await $("input[aria-label='Document title']").setValue("Goal words");
    await browser.keys("Enter");
    await browser.waitUntil(async () =>
      (await $(".statusbar .save-state").getText()).startsWith("Saved"),
    );
    const fifty = Array.from({ length: 50 }, (_, i) => `word${i}`).join(" ");
    await browser.execute((t) => {
      const ed = (window as unknown as Win).__wopEditor;
      ed.commands.focus("end");
      ed.commands.insertContent(` ${t}`);
    }, fifty);
    await browser.waitUntil(async () => (await amount()) === "50 / 100", {
      timeout: 3000,
      interval: 100,
      timeoutMsg: "progress didn't show the 50 words within 3 seconds",
    });
    await expect($(`${card} .pace`)).toHaveText(
      expect.stringContaining("/day to go"),
    );
  });

  it("keeps the progress after quitting and relaunching", async () => {
    // Ctrl+Q closes normally, so the last minute's batch is written.
    await browser.keys(["Control", "q"]).catch((e: unknown) => {
      if (!/session (deleted|terminated)|invalid session id/i.test(String(e)))
        throw e;
    });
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
    await browser.reloadSession().catch(() => browser.reloadSession());
    await showGoals();
    await browser.waitUntil(async () => (await amount()) === "50 / 100", {
      timeoutMsg: "the progress was lost on restart",
    });
    const log = fs
      .readdirSync(path.join(home, "WriteOfPassage", ".wop", "log"))
      .filter((f) => f.endsWith(".jsonl"));
    expect(log).toHaveLength(1);
  });

  it("records and revokes a manual word adjustment", async () => {
    await adjust(20, true);
    await browser.waitUntil(async () => (await amount()) === "30 / 100");

    await $("button=Settings").click();
    await $("button[role='tab']=Goals").click();
    const entries = $("ul[aria-label='Manual entries']");
    await entries.waitForDisplayed();
    await expect(entries).toHaveText(expect.stringContaining("−20 words"));
    await entries.$("button=Delete").click();
    await $("div[role='dialog'][aria-label='Delete entry']")
      .$("button=Delete")
      .click();
    await browser.waitUntil(async () => (await amount()) === "50 / 100");
    await browser.keys("Escape");
  });

  it("pops up when a goal is reached, and can be turned off there", async () => {
    const popup = $("div.goal-reached[role='dialog']");
    await adjust(50, false);
    await browser.waitUntil(async () => (await amount()) === "100 / 100");
    await popup.waitForDisplayed();
    await expect(popup).toHaveText(
      expect.stringContaining(`Words · this week · ${project}: 100 / 100`),
    );
    // It doesn't take focus from the document.
    expect(
      await browser.execute(
        () => !!document.activeElement?.closest(".goal-reached"),
      ),
    ).toBe(false);
    await popup.$("label=Show this when I reach a goal").click();
    await popup.$("button=Close").click();
    await popup.waitForExist({ reverse: true });

    await $("button=Settings").click();
    await $("button[role='tab']=Goals").click();
    const box = $("label=Show a message when I reach a goal").$("input");
    await expect(box).not.toBeSelected();
    await box.click();
    await expect(box).toBeSelected();
    await browser.keys("Escape");
  });

  it("lets the streak threshold be cleared and retyped", async () => {
    const open = async () => {
      await $("button=Settings").click();
      await $("button[role='tab']=Goals").click();
    };
    const box = () =>
      $("label*=Words for a day to count toward the writing streak").$("input");
    await open();
    await box().click();
    await browser.keys(["Control", "a"]);
    await browser.keys("Backspace");
    await expect(box()).toHaveValue("");
    await browser.keys(["5", "0"]);
    await expect(box()).toHaveValue("50");
    await browser.keys("Escape");
    await open();
    await expect(box()).toHaveValue("50");
    // Leaving it empty puts back the saved value.
    await box().click();
    await browser.keys(["Control", "a"]);
    await browser.keys("Backspace");
    await browser.keys("Tab");
    await expect(box()).toHaveValue("50");
    await box().click();
    await browser.keys(["Control", "a"]);
    await browser.keys("1");
    await expect(box()).toHaveValue("1");
    await browser.keys("Escape");
  });

  it("hides streaks when they're turned off", async () => {
    const streak = $("p[aria-label='Writing streak']");
    await streak.waitForDisplayed();
    await expect($(`${card} .pace`)).toHaveText(
      expect.stringContaining("×1 wk"),
    );
    await $("button=Settings").click();
    await $("button[role='tab']=Goals").click();
    await $("label*=Show streaks").$("input").click();
    await browser.keys("Escape");
    await streak.waitForExist({ reverse: true });
    await expect($(`${card} .pace`)).not.toHaveText(
      expect.stringContaining("×"),
    );
  });

  it("sets the reminder time by hour, minute and AM or PM", async () => {
    const open = async () => {
      await $("button=Settings").click();
      await $("button[role='tab']=Goals").click();
    };
    const picker = () => $("fieldset.time-picker");
    await open();
    await $("label*=Remind me at the end of the day").$("input").click();
    await expect(picker().$("select[aria-label='Hour']")).toHaveValue("8");
    await picker().$("select[aria-label='Hour']").selectByVisibleText("9");
    await picker().$("select[aria-label='Minute']").selectByVisibleText("05");
    await picker().$("select[aria-label='AM or PM']").selectByVisibleText("AM");
    if (process.env.WOP_E2E_SHOTS)
      await picker().saveScreenshot(process.env.WOP_E2E_SHOTS);
    await browser.keys("Escape");
    await open();
    await expect(picker().$("select[aria-label='Hour']")).toHaveValue("9");
    await expect(picker().$("select[aria-label='Minute']")).toHaveValue("5");
    await expect(picker().$("select[aria-label='AM or PM']")).toHaveValue("am");
    await $("label*=Remind me at the end of the day").$("input").click();
    await browser.keys("Escape");
  });

  it("takes an uncounted paste back off the goal", async () => {
    const before = await amount();
    await browser.keys(["Control", "p"]);
    await $("input[aria-label='Document title']").setValue("Goal words");
    await browser.keys("Enter");
    await browser.waitUntil(async () =>
      (await $(".statusbar .save-state").getText()).startsWith("Saved"),
    );
    const paste = Array.from({ length: 5001 }, (_, i) => `paste${i}`).join(" ");
    await browser.execute((t) => {
      const ed = (window as unknown as Win).__wopEditor;
      ed.commands.focus("end");
      ed.commands.insertContent(` ${t}`);
    }, paste);
    const undo = $("button=Don't count this paste");
    await undo.waitForDisplayed({ timeout: 10_000 });
    await undo.click();
    await browser.waitUntil(async () => (await amount()) === before, {
      timeoutMsg: "the paste still counts",
    });
    await $("button=Settings").click();
    await $("button[role='tab']=Goals").click();
    await expect($("ul[aria-label='Manual entries']")).toHaveText(
      expect.stringContaining("−5,001 words · Didn't count a paste"),
    );
    await browser.keys("Escape");
  });
});
