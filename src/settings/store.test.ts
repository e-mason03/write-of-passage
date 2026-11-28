import { describe, expect, it } from "vitest";
import { createSettingsStore } from "./store";
import type { Ipc, Settings } from "../lib/ipc";

const base: Settings = {
  schema_version: 1,
  device_id: "d",
  library_path: null,
  theme: { palette: 1, variant: "system" },
  editor: { default_font: "literata", default_size: 18, zoom: 1 },
  recent_documents: [],
  layout: {
    left_width: 260,
    right_width: 300,
    left_collapsed: false,
    right_collapsed: false,
  },
};

describe("settings store", () => {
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
