import { useCallback, useEffect, useState } from "react";
import { DeviceList } from "./components/DeviceList";
import { SettingsForm } from "./components/SettingsForm";
import { SetupGuide } from "./components/SetupGuide";
import {
  type Config,
  type DeviceStatus,
  type Tab,
  eject,
  getConfig,
  getDevices,
  onDevicesChanged,
  onShowTab,
  openInFinder,
  setConfig,
} from "./lib/api";

const tabs: { id: Tab; label: string }[] = [
  { id: "general", label: "General" },
  { id: "setup", label: "Setup guide" },
];

export default function App() {
  const [tab, setTab] = useState<Tab>("general");
  const [devices, setDevices] = useState<DeviceStatus[]>([]);
  const [config, setLocalConfig] = useState<Config | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    getDevices()
      .then(setDevices)
      .catch((e) => setError(String(e)));
    getConfig()
      .then(setLocalConfig)
      .catch((e) => setError(String(e)));
    const unlisteners = [onDevicesChanged(setDevices), onShowTab(setTab)];
    return () => unlisteners.forEach((p) => void p.then((off) => off()));
  }, []);

  const saveConfig = useCallback((next: Config) => {
    setConfig(next)
      .then(() => setLocalConfig(next))
      .catch((e) => setError(String(e)));
  }, []);

  useEffect(() => {
    if (tab === "setup" && config && !config.setupGuideSeen) {
      saveConfig({ ...config, setupGuideSeen: true });
    }
  }, [tab, config, saveConfig]);

  const handleEject = (id: string) => {
    eject(id)
      .then((lost) => {
        if (lost.length > 0) setError(`These files didn't upload: ${lost.join(", ")}`);
      })
      .catch((e) => setError(String(e)));
  };

  const handleOpen = (id: string) => {
    openInFinder(id).catch((e) => setError(String(e)));
  };

  return (
    <main className="flex h-screen flex-col bg-white text-sm text-zinc-900 dark:bg-zinc-900 dark:text-zinc-100">
      <header className="flex items-center gap-2 border-b border-zinc-200 px-5 py-4 dark:border-zinc-800">
        <span aria-hidden className="text-xl">
          ⚡
        </span>
        <h1 className="text-base font-semibold">Android ZAP</h1>
        <nav className="ml-auto flex gap-1" aria-label="Sections">
          {tabs.map((t) => (
            <button
              key={t.id}
              type="button"
              onClick={() => setTab(t.id)}
              className={`rounded-md px-3 py-1.5 ${
                tab === t.id
                  ? "bg-zinc-900 text-white dark:bg-zinc-100 dark:text-zinc-900"
                  : "text-zinc-600 hover:bg-zinc-100 dark:text-zinc-300 dark:hover:bg-zinc-800"
              }`}
            >
              {t.label}
            </button>
          ))}
        </nav>
      </header>
      <div className="flex-1 space-y-6 overflow-y-auto px-5 py-5">
        {error && (
          <p
            role="alert"
            className="rounded-md bg-rose-50 px-3 py-2 text-rose-700 dark:bg-rose-950 dark:text-rose-300"
          >
            {error}
          </p>
        )}
        {tab === "general" ? (
          <>
            <section>
              <h2 className="mb-2 text-xs font-semibold uppercase tracking-wide text-zinc-500">
                Phones
              </h2>
              <DeviceList
                devices={devices}
                onOpen={handleOpen}
                onEject={handleEject}
                onSetup={() => setTab("setup")}
              />
            </section>
            {config && (
              <section>
                <h2 className="mb-2 text-xs font-semibold uppercase tracking-wide text-zinc-500">
                  Settings
                </h2>
                <SettingsForm config={config} onChange={saveConfig} />
              </section>
            )}
          </>
        ) : (
          <SetupGuide />
        )}
      </div>
    </main>
  );
}
