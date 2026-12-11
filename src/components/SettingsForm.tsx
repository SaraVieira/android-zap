import { disable, enable, isEnabled } from "@tauri-apps/plugin-autostart";
import { useEffect, useState } from "react";
import type { Config } from "../lib/api";

interface ToggleProps {
  label: string;
  hint: string;
  checked: boolean;
  onChange: (value: boolean) => void;
}

function Toggle({ label, hint, checked, onChange }: ToggleProps) {
  return (
    <label className="flex cursor-pointer items-start justify-between gap-4 py-3">
      <span>
        <span className="block font-medium">{label}</span>
        <span className="block text-xs text-zinc-500">{hint}</span>
      </span>
      <input
        type="checkbox"
        className="mt-1 h-4 w-4 accent-amber-500"
        checked={checked}
        onChange={(event) => onChange(event.target.checked)}
      />
    </label>
  );
}

interface Props {
  config: Config;
  onChange: (config: Config) => void;
  onError: (message: string) => void;
}

export function SettingsForm({ config, onChange, onError }: Props) {
  const [launchAtLogin, setLaunchAtLogin] = useState(false);

  useEffect(() => {
    isEnabled()
      .then(setLaunchAtLogin)
      .catch(() => setLaunchAtLogin(false));
  }, []);

  const toggleLaunchAtLogin = async (next: boolean) => {
    try {
      await (next ? enable() : disable());
    } catch (e) {
      onError(String(e));
    }
    try {
      setLaunchAtLogin(await isEnabled());
    } catch {
      setLaunchAtLogin(false);
    }
  };

  return (
    <div className="divide-y divide-zinc-200 dark:divide-zinc-800">
      <Toggle
        label="Mount phones automatically"
        hint="Mount as soon as a phone connects."
        checked={config.autoMount}
        onChange={(autoMount) => onChange({ ...config, autoMount })}
      />
      <Toggle
        label="Open in Finder after mounting"
        hint="Show the phone's files right away."
        checked={config.openFinderOnMount}
        onChange={(openFinderOnMount) => onChange({ ...config, openFinderOnMount })}
      />
      <Toggle
        label="Launch at login"
        hint="Keep Android ZAP in the menu bar after a restart."
        checked={launchAtLogin}
        onChange={(next) => void toggleLaunchAtLogin(next)}
      />
    </div>
  );
}
