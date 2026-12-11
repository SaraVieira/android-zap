import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type DeviceState =
  | { kind: "connecting" }
  | { kind: "awaitingAuth" }
  | { kind: "needsDebugging" }
  | { kind: "busy" }
  | { kind: "ready" }
  | { kind: "mounted"; mountPoint: string; uploading: number }
  | { kind: "ejecting" }
  | { kind: "error"; message: string };

export interface DeviceStatus {
  id: string;
  name: string;
  state: DeviceState;
}

export interface Config {
  autoMount: boolean;
  openFinderOnMount: boolean;
  setupGuideSeen: boolean;
}

export type Tab = "general" | "setup";

export const getDevices = () => invoke<DeviceStatus[]>("get_devices");
export const getConfig = () => invoke<Config>("get_config");
export const setConfig = (config: Config) => invoke<void>("set_config", { config });
export const eject = (id: string) => invoke<string[]>("eject", { id });
export const openInFinder = (id: string) => invoke<void>("open_in_finder", { id });

export const onDevicesChanged = (cb: (devices: DeviceStatus[]) => void): Promise<UnlistenFn> =>
  listen<DeviceStatus[]>("devices-changed", (event) => cb(event.payload));

export const onShowTab = (cb: (tab: Tab) => void): Promise<UnlistenFn> =>
  listen<Tab>("show-tab", (event) => cb(event.payload));
