**LwkNotch 0.3.0: screen tools. Pick a colour, copy text from anything on screen, and keep the PC awake.**

Still one small native app that uses **0% CPU when idle**. None of the new tools run until you press their shortcut.

## What's new

**Colour picker** (`Alt+Shift+C`)
- The screen freezes and a magnifier follows the cursor, with the pixel under it outlined.
- Click to copy the colour as **HEX**, **RGB** or **HSL**. Arrow keys move one pixel (Shift for ten), Enter picks, Esc cancels.
- The pop-up shows all three formats (click one to copy it instead) and your last 8 colours.

**Text from screen** (`Alt+Shift+T`)
- Drag over any text, even in a picture, a video or an app that won't let you select it, and it's copied.
- Uses the text recognition built into Windows: it works offline and nothing leaves your PC.

**Copy the text in an image**
- Hover an image in the Clipboard tab and click **Aa**: its text is read and copied.

**A button for every shortcut**
- The colour picker and text from screen sit next to the clipboard search, the microphone mute is in the Sound panel, and all of them are in the tray menu too.

**Wi-Fi and Bluetooth switches**
- Click the Wi-Fi or Bluetooth icon in the open notch to turn it on or off. The Bluetooth icon now shows whenever your PC has Bluetooth, dimmed with a slash while it's off.

**Keep awake** (`Alt+Shift+K`)
- Stops your PC from sleeping for 30 minutes, 1 or 2 hours, or until you turn it off. The screen stays on too, unless you switch that off.
- Turn it on from the shortcut, the cup in the Focus tab or the tray menu. An amber dot shows on the small notch while it's on.
- If LwkNotch closes, Windows goes back to its normal sleep settings by itself.

**Settings**
- Quick Snip, the colour picker and text from screen now sit together under **Screen tools**. Every shortcut can be turned off.

**Fixes**
- Play / pause shows right away. Before, the notch could keep showing "paused" for a few seconds while the music was already playing.

## Install

Download **LwkNotch-Setup.exe** below and run it. It installs for your user only (no admin needed) and adds a Start menu entry.

**Coming from 0.2.x:** click **Update** in the update pop-up, or just run the installer. Your settings are kept.

The app isn't code-signed yet, so Windows SmartScreen may warn you. Choose **More info → Run anyway**.

**Requirements:** Windows 10 (1809+) or Windows 11, 64-bit.

## Files

| File | What it is |
|---|---|
| `LwkNotch-Setup-0.3.0.exe` | Installer (recommended) |
| `LwkNotch-Setup-0.3.0.exe.sha256` | Installer checksum (used by one-click updates) |
| `LwkNotch-Setup.exe` | The same installer under a fixed name (always the latest) |
| `lwknotch.exe` | The app on its own (portable) |
| `lwknotch-v0.3.0-windows-x64.zip` | The portable exe with README and license |
| `lwknotch.exe.sha256` | Checksum of the portable exe |

## Known limitations
- Text from screen reads the languages Windows has text recognition for, which come with your display languages.
- Bluetooth battery levels still come from headsets and earbuds only.

Full list of changes: [CHANGELOG.md](https://github.com/LwkMoon/LwkNotch/blob/main/CHANGELOG.md)
