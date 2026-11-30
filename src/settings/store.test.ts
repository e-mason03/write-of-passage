import { describe, expect, it } from "vitest";
import { createSettingsStore } from "./store";
import type { Ipc, Settings } from "../lib/ipc";
import { testSettings } from "../test/settings";

const base: Settings = testSettings;

describe("settings store", () => {
  it("takes settings another command already saved", () => {
    const store = createSettingsStore({} as Ipc, base);
    const next = { ...base, backup: { ...base.backup, location: "/m" } };
    store.getState().replace(next);
    expect(store.getState().settings.backup.location).toBe("/m");
  });

  it("applies the backend's result after an update", async () => {
    const ipc = {
      settingsUpdate: async () => ({
        ...base,
        theme: { palette: 3, variant: "dark" },
      }),
    } as unknown as Ipc;
    const store = createSettingsStore(ipc, base);
    await store.getState().update({ theme: { palette: 3 } });
    expect(store.getState().settings.theme).toEqual({
      palette: 3,
      variant: "dark",
    });
    expect(store.getState().error).toBeNull();
  });

  it("keeps the old settings and records the error when an update fails", async () => {
    const ipc = {
      settingsUpdate: async () => {
        throw { code: "settings-invalid", message: "Bad" };
      },
    } as unknown as Ipc;
    const store = createSettingsStore(ipc, base);
    await store.getState().update({ theme: { palette: 99 } });
    expect(store.getState().settings).toEqual(base);
    expect(store.getState().error).toEqual({
      code: "settings-invalid",
      message: "Bad",
    });
  });
});
