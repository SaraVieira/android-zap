import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { SettingsForm } from "./SettingsForm";

vi.mock("@tauri-apps/plugin-autostart", () => ({
  isEnabled: () => Promise.resolve(false),
  enable: () => Promise.reject("denied"),
  disable: () => Promise.resolve(),
}));

describe("SettingsForm", () => {
  it("reports launch-at-login failures", async () => {
    const onError = vi.fn();
    render(
      <SettingsForm
        config={{ autoMount: true, openFinderOnMount: false, setupGuideSeen: true }}
        onChange={() => {}}
        onError={onError}
      />,
    );
    fireEvent.click(screen.getByLabelText(/launch at login/i));
    await waitFor(() => expect(onError).toHaveBeenCalledWith("denied"));
  });
});
