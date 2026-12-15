**LwkNotch 0.2.2: runs on every PC, not just ones with the Visual C++ runtime.**

Nothing changes inside the app. Everything from [0.2.0](https://github.com/LwkMoon/LwkNotch/releases/tag/v0.2.0) is still here.

## What's fixed

- LwkNotch needed Microsoft's Visual C++ Redistributable, which many PCs have but clean installs don't. Without it, Windows showed a "VCRUNTIME140.dll was not found" error and the notch wouldn't start. The runtime is now built into the exe, so there's nothing extra to install.
- This also lets the installer pass winget's install test.

## Install

Download **LwkNotch-Setup.exe** below and run it. It installs for your user only (no admin needed) and adds a Start menu entry.

**Coming from 0.2.x:** click **Update** in the update pop-up, or just run the installer. Your settings are kept.

The app isn't code-signed yet, so Windows SmartScreen may warn you. Choose **More info → Run anyway**.

**Requirements:** Windows 10 (1809+) or Windows 11, 64-bit.

## Files

| File | What it is |
|---|---|
| `LwkNotch-Setup-0.2.2.exe` | Installer (recommended) |
| `LwkNotch-Setup-0.2.2.exe.sha256` | Installer checksum (used by one-click updates) |
| `LwkNotch-Setup.exe` | The same installer under a fixed name (always the latest) |
| `lwknotch.exe` | The app on its own (portable) |
| `lwknotch-v0.2.2-windows-x64.zip` | The portable exe with README and license |
| `lwknotch.exe.sha256` | Checksum of the portable exe |

Full list of changes: [CHANGELOG.md](https://github.com/LwkMoon/LwkNotch/blob/main/CHANGELOG.md)
