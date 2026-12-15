<p align="center"><img src="https://github.com/LwkMoon/LwkNotch/blob/main/docs/screenshots/home.png?raw=true" width="560" alt="LwkNotch"></p>

**LwkNotch 0.2.0: themes, a real installer, one-click updates and a lot of small things that add up.**

Still a single native app that uses **0% CPU when idle**. Everything new here is event-driven too: Windows tells the notch when something changes, nothing is polled.

## What's new

**Themes and accents**
- A new **Appearance** section in ⚙ with eight themes: Midnight, Graphite, Ocean, Forest, Rose, Sunset, Lavender and Mono.
- Accent swatches, your **Windows accent colour**, or **Album art**: the notch takes the colour of whatever's playing.
- An optional **glow** around the notch. Pop-ups glow in their own colour: green while charging, red on low battery, blue for Bluetooth, orange for Claude.
- Three animation speeds: Relaxed, Normal and Snappy.

**Clipboard search**
- A search box at the top of the Clipboard tab filters the whole history as you type.
- `Alt+Shift+V`, type, **Enter**: the top match is copied and the notch closes, so you can paste straight away.

**Sound**
- **Switch the output device** from the Sound panel: speakers to headphones in one click.
- The media card shows **which app is playing** (Spotify, Chrome, VLC…) with its icon on the cover.

**Bluetooth battery**
- Earbuds and headsets show their **battery level** in the connect pop-up and in the header.
- A pop-up warns when they drop to 20% and again at 10%.

**Microphone and Focus Assist**
- `Alt+Shift+M` **mutes the microphone**, with a pop-up and a red dot on the notch while it's muted. Mutes from Teams or anywhere else show too.
- While Windows **Focus Assist** is on, pop-ups stay quiet. Things you do yourself (volume, the mic shortcut, Caps Lock) still show.

**Installer and updates**
- A real **installer**: no admin rights, installs to `%LOCALAPPDATA%\Programs\LwkNotch`, adds a Start menu entry, can start with Windows, and uninstalls cleanly from *Apps & features* (Claude Code hooks included).
- **One-click updates**: with the update check on, the "is out" pop-up gets an **Update** button. LwkNotch downloads the installer, checks its SHA-256 and installs it silently, then the new version starts by itself.
- **Moved the exe?** Start with Windows and the Claude Code hooks now follow it automatically.

## Install

**New install:** download **`LwkNotch-Setup-0.2.0.exe`** below and run it.

**Coming from 0.1.0:** just run the installer. It closes the running notch, installs the new one and points Start with Windows and the Claude hooks at it. You can delete the old `lwknotch.exe` afterwards. Your settings are kept.

**Portable:** `lwknotch.exe` still works on its own, no install needed.

The app isn't code-signed yet, so Windows SmartScreen may warn you. Choose **More info → Run anyway**.

**Requirements:** Windows 10 (1809+) or Windows 11, 64-bit.

## Files

| File | What it is |
|---|---|
| `LwkNotch-Setup-0.2.0.exe` | Installer (recommended) |
| `LwkNotch-Setup-0.2.0.exe.sha256` | Installer checksum (used by one-click updates) |
| `LwkNotch-Setup.exe` | The same installer under a fixed name (always the latest) |
| `lwknotch.exe` | The app on its own (portable) |
| `lwknotch-v0.2.0-windows-x64.zip` | The portable exe with README and license |
| `lwknotch.exe.sha256` | Checksum of the portable exe |

## Known limitations
- Bluetooth battery levels come from headsets and earbuds (the hands-free profile). Bluetooth LE mice and keyboards don't show one yet.
- One-click updates start with this version: from 0.1.0, use the installer above once.
- Hiding Windows' own volume box still works on Windows 10 only.

Full list of changes: [CHANGELOG.md](https://github.com/LwkMoon/LwkNotch/blob/main/CHANGELOG.md)
