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

  it("describes the remaining states", () => {
    expect(describeState({ kind: "connecting" })).toEqual({ label: "Connecting…", tone: "busy" });
    expect(describeState({ kind: "needsDebugging" })).toEqual({
      label: "Needs USB debugging",
      tone: "warn",
    });
    expect(describeState({ kind: "busy" })).toEqual({
      label: "Quit adb / Android Studio, then reconnect",
      tone: "error",
    });
    expect(describeState({ kind: "ready" })).toEqual({ label: "Connected", tone: "idle" });
    expect(describeState({ kind: "ejecting" })).toEqual({ label: "Ejecting…", tone: "busy" });
  });
});
