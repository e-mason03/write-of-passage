import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Autosaver, type SaveState } from "./autosave";

function setup(save: () => Promise<void> = async () => {}) {
  const states: SaveState[] = [];
  const failures: unknown[] = [];
  const spy = vi.fn(save);
  const a = new Autosaver({
    save: spy,
    onState: (s) => states.push(s),
    onFailure: (e) => failures.push(e),
  });
  return { a, save: spy, states, failures };
}

const last = (states: SaveState[]) => states[states.length - 1];

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

describe("Autosaver", () => {
  it("saves 2 seconds after the last change", async () => {
    const { a, save, states } = setup();
    a.changed();
    expect(last(states)).toEqual({ kind: "unsaved" });
    await vi.advanceTimersByTimeAsync(1900);
    a.changed();
    await vi.advanceTimersByTimeAsync(1900);
    expect(save).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(100);
    expect(save).toHaveBeenCalledTimes(1);
    expect(last(states)).toEqual({ kind: "saved" });
    expect(a.dirty).toBe(false);
  });

  it("saves at least every 10 seconds while typing continues", async () => {
    const { a, save } = setup();
    for (let t = 0; t < 10_000; t += 500) {
      a.changed();
      await vi.advanceTimersByTimeAsync(500);
    }
    expect(save).toHaveBeenCalledTimes(1);
    for (let t = 0; t < 10_000; t += 500) {
      a.changed();
      await vi.advanceTimersByTimeAsync(500);
    }
    expect(save).toHaveBeenCalledTimes(2);
  });

  it("doesn't save when nothing changed", async () => {
    const { a, save } = setup();
    expect(await a.flush()).toBe(true);
    await vi.advanceTimersByTimeAsync(20_000);
    expect(save).not.toHaveBeenCalled();
  });

  it("flush saves straight away and only once", async () => {
    const { a, save } = setup();
    a.changed();
    expect(await a.flush()).toBe(true);
    expect(save).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(20_000);
    expect(save).toHaveBeenCalledTimes(1);
  });

  it("stays dirty when a change arrives during a save", async () => {
    let finish = () => {};
    const { a, save } = setup(
      () => new Promise<void>((r) => (finish = () => r())),
    );
    a.changed();
    const flushed = a.flush();
    await vi.advanceTimersByTimeAsync(0);
    a.changed();
    finish();
    await flushed;
    expect(a.dirty).toBe(true);
    await vi.advanceTimersByTimeAsync(2000);
    finish();
    await vi.advanceTimersByTimeAsync(0);
    expect(save).toHaveBeenCalledTimes(2);
    expect(a.dirty).toBe(false);
  });

  it("retries a failed save at 2, 4 and 8 seconds, then every 30", async () => {
    const err = { code: "io", message: "Disk full" };
    const { a, save, states, failures } = setup(async () => {
      throw err;
    });
    a.changed();
    expect(await a.flush()).toBe(false);
    expect(last(states)).toEqual({ kind: "error", error: err });
    const times = [2000, 4000, 8000, 30_000, 30_000];
    for (const [i, t] of times.entries()) {
      await vi.advanceTimersByTimeAsync(t - 1);
      expect(save).toHaveBeenCalledTimes(i + 1);
      await vi.advanceTimersByTimeAsync(1);
      expect(save).toHaveBeenCalledTimes(i + 2);
    }
    expect(failures.length).toBe(6);
  });

  it("recovers after a failure and resets the backoff", async () => {
    let fail = true;
    const { a, save, states } = setup(async () => {
      if (fail) throw { code: "io", message: "x" };
    });
    a.changed();
    await a.flush();
    fail = false;
    await vi.advanceTimersByTimeAsync(2000);
    expect(last(states)).toEqual({ kind: "saved" });
    fail = true;
    a.changed();
    await a.flush();
    await vi.advanceTimersByTimeAsync(1999);
    expect(save).toHaveBeenCalledTimes(3);
    await vi.advanceTimersByTimeAsync(1);
    expect(save).toHaveBeenCalledTimes(4);
  });

  it("stops on a conflict and leaves it to the caller", async () => {
    const conflict = { code: "doc-conflict", message: "Changed", detail: {} };
    let settled = false;
    const { a, save, states } = setup(async () => {
      if (!settled) throw conflict;
    });
    a.changed();
    expect(await a.flush()).toBe(false);
    expect(last(states)).toEqual({ kind: "conflict", error: conflict });
    await vi.advanceTimersByTimeAsync(60_000);
    expect(save).toHaveBeenCalledTimes(1);
    a.changed();
    await vi.advanceTimersByTimeAsync(60_000);
    expect(save).toHaveBeenCalledTimes(1);
    settled = true;
    a.resume();
    expect(await a.flush()).toBe(true);
    expect(save).toHaveBeenCalledTimes(2);
  });

  it("waits while paused", async () => {
    const { a, save } = setup();
    a.changed();
    a.pause();
    await vi.advanceTimersByTimeAsync(20_000);
    expect(save).not.toHaveBeenCalled();
    a.resume();
    await vi.advanceTimersByTimeAsync(2000);
    expect(save).toHaveBeenCalledTimes(1);
  });

  it("does nothing after dispose", async () => {
    const { a, save } = setup();
    a.changed();
    a.dispose();
    await vi.advanceTimersByTimeAsync(20_000);
    expect(save).not.toHaveBeenCalled();
  });
});
