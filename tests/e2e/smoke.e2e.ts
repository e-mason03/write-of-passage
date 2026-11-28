import { $, browser, expect } from "@wdio/globals";
import fs from "node:fs";
import path from "node:path";

// The Phase 0 smoke test (spec §8).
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
