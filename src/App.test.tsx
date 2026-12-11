import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";

const calls: string[] = [];
const invokeMock = vi.fn();
const listenMock = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (cmd: string, args?: unknown) => invokeMock(cmd, args),
}));
vi.mock("@tauri-apps/api/event", () => ({
  listen: (name: string) => listenMock(name),
}));
vi.mock("@tauri-apps/plugin-autostart", () => ({
  isEnabled: () => Promise.resolve(false),
  enable: () => Promise.resolve(),
  disable: () => Promise.resolve(),
}));

const config = { autoMount: true, openFinderOnMount: false, setupGuideSeen: false };

beforeEach(() => {
  calls.length = 0;
  invokeMock.mockReset();
  listenMock.mockReset();
  listenMock.mockImplementation((name: string) => {
    calls.push(`listen:${name}`);
    return Promise.resolve(() => {});
  });
  invokeMock.mockImplementation((cmd: string) => {
    calls.push(`invoke:${cmd}`);
    if (cmd === "get_devices") return Promise.resolve([]);
    if (cmd === "get_config") return Promise.resolve(config);
    return Promise.resolve();
  });
});

describe("App", () => {
  it("registers listeners before loading state", async () => {
    render(<App />);
    await waitFor(() => expect(calls).toContain("invoke:get_devices"));
    expect(calls.indexOf("listen:devices-changed")).toBeLessThan(
      calls.indexOf("invoke:get_devices"),
    );
  });

  it("shows a dismissible alert when loading devices fails", async () => {
    invokeMock.mockImplementation((cmd: string) =>
      cmd === "get_devices" ? Promise.reject("no core") : Promise.resolve(config),
    );
    render(<App />);
    expect(await screen.findByRole("alert")).toHaveTextContent("no core");
    fireEvent.click(screen.getByRole("button", { name: "Dismiss" }));
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("marks the setup guide as seen once", async () => {
    render(<App />);
    await screen.findByText("Settings");
    fireEvent.click(screen.getByRole("button", { name: "Setup guide" }));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("set_config", {
        config: { ...config, setupGuideSeen: true },
      }),
    );
    expect(invokeMock.mock.calls.filter(([cmd]) => cmd === "set_config")).toHaveLength(1);
  });
});
