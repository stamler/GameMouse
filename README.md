# GameMouse

Use a game controller as a mouse and keyboard on macOS.

GameMouse is a small Rust app (a single binary of about 700 KB) with two parts:

- a **background task** that reads the controller and moves the pointer, clicks, scrolls and presses keys;
- a **settings window** for tuning the sticks and assigning the buttons.

It was built for an 8BitDo Pro 2 over Bluetooth. Other controllers that macOS recognises should work, though only the Pro 2 has been tried.

## What it does

| Control | Default |
| --- | --- |
| Left stick | Moves the pointer. Speed follows how far the stick is pushed. |
| Right stick | Scrolls whatever is under the pointer, like two fingers on a trackpad. |
| B | Left click |
| A | Right click |
| Y | Locks or unlocks the left mouse button, for dragging |
| X | Dictation, hold to talk |
| D-pad | Arrow keys |
| L / R | Previous / next app (the ⌘Tab switcher) |
| Select + Start, held 1 s | Pauses or resumes GameMouse |

Every button can be reassigned in the settings window to:

- a mouse button, or a lock on one;
- a key or key combination, either picked from a list or recorded from the keyboard;
- a held modifier (Shift, Command, Option, Control);
- an app to open, a Shortcut to run, or Siri.

One button can be the **layer button** (Select by default). While it is held, every other button can have a second assignment. The layer button keeps its own assignment too.

Each stick has its own maximum speed, dead zone, response curve and smoothing.

## Requirements

- macOS 11 or later
- A Rust toolchain (`cargo`)
- Accessibility permission for GameMouse, which macOS asks for on first run. It is what allows the app to move the pointer and press keys.

## Build and install

```sh
scripts/bundle.sh
```

This builds a release binary, wraps it as `GameMouse.app`, signs it and copies it to `/Applications`. Pass `--no-install` to only build the app in the project folder.

Open GameMouse from Applications. The first run starts the background task and macOS asks for Accessibility permission; grant it under System Settings → Privacy & Security → Accessibility.

### Keeping the permission across rebuilds

macOS ties the Accessibility permission to the app's signature. Without a signing certificate the script signs ad hoc, and every rebuild then needs the permission granted again.

To avoid that, create a self-signed code signing certificate named `GameMouse Local Signing` in your login keychain (Keychain Access → Certificate Assistant → Create a Certificate, with certificate type "Code Signing"). The script uses it when it exists.

## Using it

The settings window has an On/Off switch for the background task and a "Start at login" option. Closing the window quits the settings app only; the background task keeps running.

Settings are saved to `~/.config/gamemouse/config.toml` as you change them, and apply immediately. The background task logs to `~/Library/Logs/GameMouse.log`.

## How it works

- Controller input comes from [`gilrs`](https://crates.io/crates/gilrs). The task sleeps while the controller is idle, so it uses no CPU at rest.
- Pointer, scroll and key events are posted through Core Graphics.
- The background task is a launchd agent (`local.gamemouse.agent`) running the same binary with `--agent`.
- The settings window is a native window hosting the system web view. The page is compiled into the binary and talks to the background task over a server bound to `127.0.0.1:47800`, which rejects requests from other origins.

`cargo run --example events` prints raw controller events, which helps when a controller's buttons are reported differently.

## Known limits

- A modifier held on the controller applies to keys GameMouse sends, not to keys typed on a real keyboard.
- Hold-to-talk dictation depends on macOS dictation, which can take a moment to start listening and may drop the last words on release. The "Keep listening" setting delays the stop to help with this.
- The hold-to-talk Siri options send Siri's keyboard shortcut and have not been confirmed to work.
