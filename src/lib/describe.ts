import type { DeviceState } from "./api";

export type Tone = "ok" | "busy" | "warn" | "error" | "idle";

export function describeState(state: DeviceState): { label: string; tone: Tone } {
  switch (state.kind) {
    case "connecting":
      return { label: "Connecting…", tone: "busy" };
    case "awaitingAuth":
      return { label: "Tap Allow on your phone", tone: "warn" };
    case "needsDebugging":
      return { label: "Needs USB debugging", tone: "warn" };
    case "busy":
      return { label: "Quit adb / Android Studio, then reconnect", tone: "error" };
    case "ready":
      return { label: "Connected", tone: "idle" };
    case "mounted":
      if (state.uploading === 0) return { label: "Mounted", tone: "ok" };
      return {
        label: `Uploading ${state.uploading} file${state.uploading === 1 ? "" : "s"}…`,
        tone: "busy",
      };
    case "ejecting":
      return { label: "Ejecting…", tone: "busy" };
    case "error":
      return { label: state.message, tone: "error" };
  }
}
