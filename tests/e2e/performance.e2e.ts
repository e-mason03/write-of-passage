import { $, browser, expect } from "@wdio/globals";
import fs from "node:fs";
import path from "node:path";

// Phase 2 performance budgets (spec §2.8, §6). CI fails at a 25 ms 95th
// percentile, leaving headroom above the 16 ms budget.
const home = process.env.WOP_E2E_HOME as string;
const library = path.join(home, "WriteOfPassage");

const WORDS =
  "the quick brown fox jumps over a lazy dog while writers keep typing".split(
    " ",
  );

/** A document of `words` words in paragraphs of about 25, with some formatting. */
function fixture(id: string, title: string, words: number): string {
  const paragraphs: string[] = [];
  for (let n = 0, i = 0; n < words; i++) {
    const len = Math.min(25, words - n);
    const w = Array.from(
      { length: len },
      (_, k) => WORDS[(i + k) % WORDS.length],
    );
    if (i % 7 === 0) w[2] = `**${w[2]}**`;
    if (i % 11 === 0) w[4] = `*${w[4]}*`;
    paragraphs.push(
      i % 40 === 0 ? `## ${w.slice(0, 4).join(" ")}` : `${w.join(" ")}.`,
    );
    n += i % 40 === 0 ? 4 : len;
  }
  return `---\nid: ${id}\ntitle: ${title}\n---\n\n${paragraphs.join("\n\n")}\n`;
}

async function open(title: string) {
  await browser.keys(["Control", "p"]);
  const input = $("input[aria-label='Document title']");
  await input.waitForDisplayed();
  await input.setValue(title);
  const start = Date.now();
  await browser.keys("Enter");
  await browser.waitUntil(() =>
    browser.execute(
      (t) =>
        document.querySelector(".doc")?.textContent?.startsWith(t) ?? false,
      WORDS.slice(0, 4).join(" "),
    ),
  );
  return Date.now() - start;
}

describe("Phase 2 performance", () => {
  before(async () => {
    fs.mkdirSync(path.join(library, "Perf"), { recursive: true });
    fs.writeFileSync(
      path.join(library, "Perf/Fifty.md"),
      fixture("9b6c1d2e-0000-4000-8000-000000050000", "Fifty thousand", 50_000),
    );
    fs.writeFileSync(
      path.join(library, "Perf/Hundred.md"),
      fixture(
        "9b6c1d2e-0000-4000-8000-000000100000",
        "Hundred thousand",
        100_000,
      ),
    );
    await $("aside[aria-label='Projects']").waitForDisplayed();
    await browser.waitUntil(() =>
      browser.execute(
        () => document.body.textContent?.includes("Perf") ?? false,
      ),
    );
  });

  it("opens a 100,000-word document in under a second", async () => {
    const ms = await open("Hundred thousand");
    console.log(`open 100,000 words: ${ms} ms`);
    expect(ms).toBeLessThan(1000);
  });

  it("keeps keystroke latency in a 50,000-word document under budget", async () => {
    await open("Fifty thousand");
    const times = await browser.execute(
      () =>
        new Promise<number[]>((done) => {
          const e = (
            window as unknown as {
              __wopEditor: {
                commands: { focus: (p: string) => boolean };
                view: {
                  dom: HTMLElement;
                  dispatch: (tr: unknown) => void;
                  state: { tr: { insertText: (t: string) => unknown } };
                };
              };
            }
          ).__wopEditor;
          e.commands.focus("end");
          const out: number[] = [];
          let i = 0;
          // One keystroke: the transaction, the DOM update and the layout it forces.
          // setTimeout, not requestAnimationFrame, which Xvfb may never fire.
          const step = () => {
            const t0 = performance.now();
            e.view.dispatch(
              e.view.state.tr.insertText(i % 6 === 5 ? " " : "x"),
            );
            void e.view.dom.getBoundingClientRect().height;
            out.push(performance.now() - t0);
            if (++i < 200) setTimeout(step, 5);
            else done(out);
          };
          setTimeout(step, 5);
        }),
    );
    const sorted = [...times].sort((a, b) => a - b);
    const p95 = sorted[Math.floor(sorted.length * 0.95)];
    console.log(
      `keystroke p50 ${sorted[100].toFixed(1)} ms, p95 ${p95.toFixed(1)} ms`,
    );
    expect(p95).toBeLessThan(25);
  });
});
