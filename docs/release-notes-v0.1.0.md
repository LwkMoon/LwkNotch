<p align="center"><img src="https://raw.githubusercontent.com/LwkMoon/LwkNotch/main/docs/screenshots/home.png" width="560" alt="LWK Notch"></p>

**The first release of LWK Notch: a Dynamic-Island-style notch for Windows that gets out of your way.**

Most notch apps sit on top of whatever you're doing. LWK Notch slides away the moment a window needs the top of your screen, and comes back when you push your cursor against the top edge. It's a single ~1 MB native app that uses **0% CPU when idle** and about 11 MB of RAM.

## Highlights

**Never in the way**
- Hides whenever a window overlaps it (maximized, snapped, full-screen or just dragged up).
- Peek by resting the cursor on the very top pixel row for a quarter of a second; clicking (say, on a browser tab) cancels it.
- Pop-ups still drop down over maximized windows, but never over full-screen games or videos.

**Pop-ups**
- Volume and brightness, replacing Windows' own volume box. If LWK Notch exits or crashes, Windows' box comes back automatically.
- The output device when it switches.
- Charging and low battery, Caps Lock, Wi-Fi and Bluetooth.
- Microphone and camera in use.
- Downloads.
- Calendar reminders.
- Timer done.
- Quiet mode pauses them for an hour.

**Claude Code alerts**
- The notch drops down when Claude needs you or finishes a turn. Click it to jump to the window Claude is running in.
- One-click setup in ⚙, or run `lwknotch setup-claude`.

**Tabs**
- **Home:** music controls with album art and seeking, a clock, weather and quick-launch apps.
- **Calendar:** month view and agenda from Google or Outlook links.
- **Claude:** your Claude Code usage (today, the 5-hour window, the last 30 days).
- **Clipboard:** history of text and images, with pins.
- **Shelf:** drag files in and out.
- **Focus:** Pomodoro timer and a quick note.
- **GitHub:** anyone's contribution graph and streaks.

**Tools**
- Quick Snip (`Alt+Shift+S`).
- Volume mixer with a slider per app.
- Settings panel with a switch for every feature.
- Size, monitor and accent color.
- `Alt+Shift+N` opens the notch, `Alt+Shift+V` opens the clipboard.

## Install

1. Download **`lwknotch.exe`** below and put it somewhere permanent, for example `%LOCALAPPDATA%\Programs\LwkNotch\`.
2. Run it.
3. Open the notch → ⚙ → turn on **Start with Windows**.

The exe isn't code-signed yet, so Windows SmartScreen may warn you. Choose **More info → Run anyway**.

**Requirements:** Windows 10 (1809+) or Windows 11, 64-bit.

## Files

| File | What it is |
|---|---|
| `lwknotch.exe` | The app (portable, nothing to install) |
| `lwknotch-v0.1.0-windows-x64.zip` | The exe with README and license |
| `lwknotch.exe.sha256` | Checksum to verify the download |

## Known limitations
- No blur behind the glass: Windows 10's blur can't follow the notch's rounded shape, so it uses a dark translucent tint.
- Hiding Windows' own volume box works on Windows 10 only; Windows 11 builds that box differently.
- Calendar events come from iCal links: Windows only lets packaged Store apps read its built-in calendar.

Full list of changes: [CHANGELOG.md](https://github.com/LwkMoon/LwkNotch/blob/main/CHANGELOG.md)
