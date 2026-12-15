**LwkNotch 0.2.1: an installer fix so LwkNotch can go on winget.**

Nothing changes inside the app. Everything from [0.2.0](https://github.com/LwkMoon/LwkNotch/releases/tag/v0.2.0) is still here: themes, clipboard search, output switching, Bluetooth battery, mic mute and one-click updates.

## What's fixed

- A silent install (`/VERYSILENT`, the way winget installs) no longer starts the notch by itself unless it was already running. Winget's install test now finishes cleanly.
- One-click updates and `winget upgrade` still close the running notch, update it and start it again.
- A normal install still ends with **Start LwkNotch now** ticked.

## Install

Download **LwkNotch-Setup.exe** below and run it. It installs for your user only (no admin needed) and adds a Start menu entry.

**Coming from 0.2.0:** click **Update** in the update pop-up, or just run the installer. Your settings are kept.

The app isn't code-signed yet, so Windows SmartScreen may warn you. Choose **More info → Run anyway**.

**Requirements:** Windows 10 (1809+) or Windows 11, 64-bit.

## Files

| File | What it is |
|---|---|
| `LwkNotch-Setup-0.2.1.exe` | Installer (recommended) |
| `LwkNotch-Setup-0.2.1.exe.sha256` | Installer checksum (used by one-click updates) |
| `LwkNotch-Setup.exe` | The same installer under a fixed name (always the latest) |
| `lwknotch.exe` | The app on its own (portable) |
| `lwknotch-v0.2.1-windows-x64.zip` | The portable exe with README and license |
| `lwknotch.exe.sha256` | Checksum of the portable exe |

Full list of changes: [CHANGELOG.md](https://github.com/LwkMoon/LwkNotch/blob/main/CHANGELOG.md)
