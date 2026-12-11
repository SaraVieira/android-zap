const steps = [
  {
    title: "Open Settings → About phone",
    detail: "On Samsung: Settings → About phone → Software information.",
  },
  { title: "Tap “Build number” 7 times", detail: "Your phone says “You are now a developer”." },
  {
    title: "Open Settings → System → Developer options",
    detail: "Some phones list it directly under Settings.",
  },
  { title: "Turn on “USB debugging”", detail: "Confirm the warning." },
  {
    title: "Plug the phone into your Mac and tap “Allow”",
    detail: "Tick “Always allow from this computer” so it only asks once.",
  },
];

export function SetupGuide() {
  return (
    <div className="space-y-5">
      <p className="text-zinc-600 dark:text-zinc-300">
        Android ZAP talks to your phone over USB debugging. You only set this up once per phone.
      </p>
      <ol className="space-y-3">
        {steps.map((step, index) => (
          <li key={step.title} className="flex gap-3">
            <span className="flex h-6 w-6 shrink-0 items-center justify-center rounded-full bg-amber-400 text-xs font-bold text-zinc-900">
              {index + 1}
            </span>
            <span>
              <span className="block font-medium">{step.title}</span>
              <span className="block text-xs text-zinc-500">{step.detail}</span>
            </span>
          </li>
        ))}
      </ol>
      <p className="rounded-md bg-zinc-100 px-3 py-2 text-xs text-zinc-600 dark:bg-zinc-800 dark:text-zinc-300">
        If Android Studio or <code>adb</code> is running, quit it first: it holds the phone's USB
        connection.
      </p>
    </div>
  );
}
