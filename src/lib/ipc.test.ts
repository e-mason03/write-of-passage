import { describe, expect, it } from "vitest";
import { createIpc, isAppError, toAppError } from "./ipc";

describe("toAppError", () => {
  it("passes an AppError through", () => {
    const err = { code: "library-not-found", message: "Not a library" };
    expect(toAppError(err)).toEqual(err);
    expect(isAppError(err)).toBe(true);
  });

  it("wraps anything else without exposing raw text", () => {
    const err = toAppError(new Error("ENOENT /home/me/secret"));
    expect(err.code).toBe("internal");
    expect(err.message).not.toContain("/home/me");
  });
});

describe("createIpc", () => {
  it("sends each command with its arguments", async () => {
    const calls: [string, unknown][] = [];
    const ipc = createIpc(async (cmd, args) => {
      calls.push([cmd, args]);
      return null as never;
    });
    await ipc.settingsUpdate({ theme: { palette: 3 } });
    await ipc.libraryOpen("/lib");
    await ipc.libraryCreate("/new");
    await ipc.libraryInspect("/x");
    expect(calls).toEqual([
      ["settings_update", { patch: { theme: { palette: 3 } } }],
      ["library_open", { path: "/lib" }],
      ["library_create", { path: "/new" }],
      ["library_inspect", { path: "/x" }],
    ]);
  });

  it("rejects with an AppError", async () => {
    const ipc = createIpc(async () => {
      throw { code: "library-format-too-new", message: "Too new" };
    });
    await expect(ipc.libraryOpen("/lib")).rejects.toEqual({
      code: "library-format-too-new",
      message: "Too new",
    });
    const broken = createIpc(async () => {
      throw "boom";
    });
    await expect(broken.settingsGet()).rejects.toMatchObject({
      code: "internal",
    });
  });
});
