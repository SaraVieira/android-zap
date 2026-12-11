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
  it("waits for both listeners before loading state", async () => {
    const resolvers: Record<string, () => void> = {};
    listenMock.mockImplementation(
      (name: string) =>
        new Promise((resolve) => {
          resolvers[name] = () => resolve(() => {});
        }),
    );
    render(<App />);
    await waitFor(() => expect(Object.keys(resolvers)).toHaveLength(2));
    const fetched = (cmd: string) => invokeMock.mock.calls.some(([c]) => c === cmd);
    expect(fetched("get_devices")).toBe(false);
    expect(fetched("get_config")).toBe(false);

    resolvers["devices-changed"]();
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(fetched("get_devices")).toBe(false);
    expect(fetched("get_config")).toBe(false);

    resolvers["show-tab"]();
    await waitFor(() => {
      expect(fetched("get_devices")).toBe(true);
      expect(fetched("get_config")).toBe(true);
    });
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
