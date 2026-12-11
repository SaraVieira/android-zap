import type { DeviceStatus } from "../lib/api";
import { describeState, type Tone } from "../lib/describe";
import { Button } from "./Button";

const toneDot: Record<Tone, string> = {
  ok: "bg-emerald-500",
  busy: "bg-sky-500 motion-safe:animate-pulse",
  warn: "bg-amber-500",
  error: "bg-rose-500",
  idle: "bg-zinc-400",
};

interface Props {
  devices: DeviceStatus[];
  onOpen: (id: string) => void;
  onEject: (id: string) => void;
  onSetup: () => void;
}

export function DeviceList({ devices, onOpen, onEject, onSetup }: Props) {
  if (devices.length === 0) {
    return (
      <div className="rounded-xl border border-dashed border-zinc-300 p-6 text-center text-zinc-500 dark:border-zinc-700">
        Plug in an Android phone with a USB cable.
      </div>
    );
  }
  return (
    <ul className="divide-y divide-zinc-200 rounded-xl border border-zinc-200 dark:divide-zinc-800 dark:border-zinc-800">
      {devices.map((device) => {
        const { label, tone } = describeState(device.state);
        return (
          <li key={device.id} className="flex items-center gap-3 px-4 py-3">
            <span aria-hidden className={`h-2.5 w-2.5 shrink-0 rounded-full ${toneDot[tone]}`} />
            <div className="min-w-0 flex-1">
              <p className="truncate font-medium">{device.name}</p>
              <p className="truncate text-xs text-zinc-500" title={label}>
                {label}
              </p>
            </div>
            {device.state.kind === "mounted" && (
              <>
                <Button aria-label={`Open ${device.name}`} onClick={() => onOpen(device.id)}>
                  Open
                </Button>
                <Button aria-label={`Eject ${device.name}`} onClick={() => onEject(device.id)}>
                  Eject
                </Button>
              </>
            )}
            {device.state.kind === "needsDebugging" && (
              <Button onClick={onSetup}>Show me how</Button>
            )}
          </li>
        );
      })}
    </ul>
  );
}
