import { describe, expect, it } from "vitest";
import { locationVerdict } from "./location";

describe("locationVerdict", () => {
  it("refuses folders that can't be used, with a reason", () => {
    expect(locationVerdict({ result: "inside-library" })).toEqual({
      kind: "refused",
      message: "Choose a folder outside the library.",
    });
    expect(locationVerdict({ result: "not-writable" })).toEqual({
      kind: "refused",
      message: "That folder can't be written to.",
    });
    expect(locationVerdict({ result: "not-folder" })).toEqual({
      kind: "refused",
      message: "That folder doesn't exist.",
    });
  });

  it("asks first about a folder on the library's disk", () => {
    expect(
      locationVerdict({ result: "ok", same_disk: true, hardlinks: true }),
    ).toEqual({ kind: "confirm" });
  });

  it("accepts any other folder", () => {
    expect(
      locationVerdict({ result: "ok", same_disk: false, hardlinks: false }),
    ).toEqual({ kind: "use" });
  });
});
