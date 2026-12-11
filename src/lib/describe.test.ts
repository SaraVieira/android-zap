import { describe, expect, it } from "vitest";
import { describeState } from "./describe";

describe("describeState", () => {
  it("matches the tray wording", () => {
    expect(describeState({ kind: "awaitingAuth" })).toEqual({
      label: "Tap Allow on your phone",
      tone: "warn",
    });
    expect(describeState({ kind: "mounted", mountPoint: "/m", uploading: 0 })).toEqual({
      label: "Mounted",
      tone: "ok",
    });
  });

  it("pluralises uploads", () => {
    expect(describeState({ kind: "mounted", mountPoint: "/m", uploading: 1 }).label).toBe(
      "Uploading 1 file…",
    );
    expect(describeState({ kind: "mounted", mountPoint: "/m", uploading: 4 }).label).toBe(
      "Uploading 4 files…",
    );
  });

  it("shows error messages", () => {
    expect(describeState({ kind: "error", message: "boom" })).toEqual({
      label: "boom",
      tone: "error",
    });
  });
});
