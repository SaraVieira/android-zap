# ⚡ Android ZAP

Free, open-source file transfer between Android phones and your Mac. Plug in a phone with a
USB cable and it shows up in Finder as a drive named after the phone. Drag files in and out.

- No kernel extension, no account, no subscription
- Several phones at once, each with its own drive
- Mac clutter (`.DS_Store`, `._*` files) never lands on your phone

## Requirements

- macOS 13 or later
- Android 8 or later with **USB debugging** turned on (the app walks you through it)

## Install

1. Download `Android-ZAP-<version>-universal.dmg` from the latest
   [release](https://github.com/SaraVieira/android-zap/releases/latest).
2. Open it and drag **Android ZAP** to Applications.
3. The app isn't notarized by Apple, so the first time you open it macOS asks you to allow it:
   right-click the app → **Open**, or go to System Settings → Privacy & Security → **Open Anyway**.

## Releases

Releases are automatic. Every push to `main` updates a "release" pull request with a changelog
built from conventional commit messages (`feat:`, `fix:`). Merging that pull request bumps the
version, tags it, publishes a GitHub Release and attaches a universal (Apple Silicon + Intel) DMG.

## Build from source

    pnpm install
    pnpm tauri build

The app is written to `target/release/bundle/macos/Android ZAP.app`.

## How it works

Android ZAP talks to the phone over ADB, directly over USB (no Android SDK needed). It serves the
phone's shared storage (`/sdcard`) through a small NFS server bound to `127.0.0.1`, and mounts it at
`~/Android ZAP/<Phone Name>`. Finder lists it under Locations like any other drive.

- Copies to the phone land on your Mac first and upload a second later, so Finder never waits on
  USB. The menu bar shows "Uploading N files…" until they are on the phone.
- Each upload is verified (size check) and swapped into place atomically, so an interrupted
  transfer never leaves a half-written file.
- After uploads, renames and deletes, Android ZAP asks the phone to re-index the changed files,
  so they show up in Photos, Files and Downloads right away.
- If the phone is unplugged mid-upload, the unsent files are copied to
  `~/Library/Application Support/dev.androidzap.app/Unsent/` and a notification tells you.

## Known limits

- Internal storage and SD cards (each as its own drive). Cards inserted while connected appear
  after Eject + Mount or a replug. App-private folders are not shown.
- If Android Studio or `adb` is running it holds the USB connection: quit it first.
- Eject waits for uploads to finish (up to 8 seconds on quit). If the phone stops responding
  mid-upload, unplugging it releases the drive immediately and rescues the unsent files.
- The NFS server has no password, like any local NFS share. It only listens on
  `127.0.0.1`, so only accounts on this Mac can reach it.
- Tested on a Pixel 8 (Android 17). Older Android versions use a slower fallback for reading
  parts of files.

## Development

    pnpm tauri dev        # run the app
    pnpm test             # frontend tests
    pnpm check:rust       # fmt, clippy, Rust tests
    pnpm test:mount       # real NFS mount tests (mount temporary volumes)
    cargo run -p zap-core --example adb_smoke                  # read-only check with a phone
    cargo run -p zap-core --example adb_smoke -- --write-test  # writes and deletes one test file

## License

MIT
