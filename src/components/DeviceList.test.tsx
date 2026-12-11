import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { DeviceList } from "./DeviceList";

const noop = () => {};

describe("DeviceList", () => {
  it("shows a hint when nothing is connected", () => {
    render(<DeviceList devices={[]} onOpen={noop} onEject={noop} onSetup={noop} />);
    expect(screen.getByText(/plug in an android phone/i)).toBeInTheDocument();
  });

  it("offers open and eject for a mounted phone", () => {
    const onEject = vi.fn();
    const onOpen = vi.fn();
    render(
      <DeviceList
        devices={[
          { id: "a", name: "Pixel 8", state: { kind: "mounted", mountPoint: "/m", uploading: 0 } },
        ]}
        onOpen={onOpen}
        onEject={onEject}
        onSetup={noop}
      />,
    );
    expect(screen.getByText("Mounted")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Open Pixel 8" }));
    fireEvent.click(screen.getByRole("button", { name: "Eject Pixel 8" }));
    expect(onOpen).toHaveBeenCalledWith("a");
    expect(onEject).toHaveBeenCalledWith("a");
  });

  it("links to the setup guide when USB debugging is off", () => {
    const onSetup = vi.fn();
    render(
      <DeviceList
        devices={[{ id: "b", name: "Galaxy", state: { kind: "needsDebugging" } }]}
        onOpen={noop}
        onEject={noop}
        onSetup={onSetup}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: /show me how/i }));
    expect(onSetup).toHaveBeenCalled();
  });
});
