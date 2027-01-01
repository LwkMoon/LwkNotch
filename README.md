<div align="center">

<picture><source media="(max-width:600px) and (prefers-color-scheme:dark)" srcset=".github/banner/banner-phone-dark.svg"><source media="(max-width:600px)" srcset=".github/banner/banner-phone-light.svg"><source media="(prefers-color-scheme: dark)" srcset=".github/banner/banner-dark.svg"><source media="(prefers-color-scheme: light)" srcset=".github/banner/banner-light.svg"><img src=".github/banner/banner-dark.svg" width="100%" alt="LwkNotch: A Dynamic Island style notch for Windows. One native exe, 0% CPU when idle."></picture>

# LwkNotch

**A Dynamic-Island-style notch for Windows that gets out of your way.**

Music, Claude Code alerts, volume pop-ups, clipboard history, calendar, a file
shelf, timers and more, in a notch that slides away the moment a window
needs the top of your screen. A single ~1 MB native app that uses 0% CPU when idle.

<img src="docs/screenshots/home.png" width="560" alt="The expanded notch on Home">

</div>

---

## Why another notch?

Most notch apps sit on top of whatever you're doing. Maximize a browser and the
notch covers your tabs. LwkNotch never does that:

- **It hides when it's in the way.** Whenever a window (maximized, snapped,
  full-screen, or just dragged up) overlaps the notch, it slides up out of sight.
- **Peek when you want it.** Push your cursor against the very top pixel row and
  hold it there for a quarter of a second: the notch slides down over the app.
  Clicking (say, on a browser tab) cancels the peek, so it never opens by accident.
- **Pop-ups still reach you.** Volume, battery, Bluetooth and Claude alerts
  drop down over any window (maximized included) and slide away again. In a
  full-screen game or video, nothing pops up at all; Claude alerts wait until
  you leave full screen.
- **Light enough for any laptop.** Native Rust + Win32, fully event-driven:
  **0% CPU and ~10 MB RAM when idle**, no Electron, no .NET, no web view.

## Features

| | |
|---|---|
| <img src="docs/screenshots/volume.png" width="420"> | **System pop-ups:** volume, brightness, the output device when it switches, charging / low battery, Caps Lock, Wi-Fi and Bluetooth connect/disconnect (with the battery level of earbuds and headsets, plus a low-battery warning), an orange/green dot while an app uses your microphone/camera, and a red dot while the microphone is muted (`Alt+Shift+M`). Pop-ups stay quiet while Windows Focus Assist is on. Pause them for an hour from the tray menu. Windows' own volume box is hidden so you never see two (and comes back automatically if LwkNotch closes or crashes). |
| <img src="docs/screenshots/claude-alert.png" width="420"> | **Claude Code alerts:** the notch drops down when Claude needs your input or finishes a turn (with the start of its reply). Click to jump to the terminal, editor or Claude app it's running in. |
| <img src="docs/screenshots/calendar.png" width="420"> | **Calendar:** month view plus your agenda, from Google or Outlook calendar links (recurring events included), and a reminder pop-up 5 minutes before each event. The next event also shows on Home. |
| <img src="docs/screenshots/focus.png" width="420"> | **Focus:** a Pomodoro timer (the countdown stays on the small notch), a quick note, and **Keep awake** (`Alt+Shift+K`): the PC and screen stay on for 30 min, 1 or 2 hours, or until you turn it off, with an amber dot on the small notch. |
| <img src="docs/screenshots/github.png" width="420"> | **GitHub:** anyone's contribution graph, yearly total and streaks. Just type a username, no login. |
| <img src="docs/screenshots/sound.png" width="420"> | **Volume mixer:** switch the output device (speakers, headphones) in one click, master volume and a slider for every app playing sound, with mute. |
| <img src="docs/screenshots/settings.png" width="420"> | **Settings in the notch:** every feature has an on/off switch, plus size and monitor choices. **Themes:** eight colour themes, accent swatches or your Windows accent colour, an optional glow and three animation speeds, all applied live. |

And also:

- **Media controls** for Spotify, browsers, VLC… with album art, the app
  that's playing, a progress bar you can click to seek, and an animated
  sound-wave on the small notch. Pick **Album art** as the accent and the
  notch takes the colour of whatever's playing.
  Scroll over the small notch to change the volume.
- **Quick Snip** (`Alt+Shift+S` or the ✂ button): freeze the screen, drag a box,
  and it's on your clipboard, with Save and Show in folder buttons.
- **Colour picker** (`Alt+Shift+C`): a magnifier over the frozen screen; click
  any pixel to copy it as HEX, RGB or HSL. The pop-up shows all three and your
  last 8 colours.
- **Text from screen** (`Alt+Shift+T`): drag over any text, even in a picture
  or a video, and it's copied. It uses the text recognition built into Windows,
  so it works offline. Images in the clipboard history have a button that
  copies their text too.
- **Wi-Fi and Bluetooth switches:** click their icons in the open notch to
  turn them on or off.
- **A button for every shortcut:** the colour picker and text from screen sit
  next to the clipboard search, the microphone mute is in the Sound panel, and
  all of them are in the tray menu.
- **Clipboard history:** the last 25 things you copied, text and images. Pin
  favourites; anything password managers mark as private is never recorded.
- **File shelf:** drag files onto the notch (it peeks open mid-drag), then drag
  them out into any app later.
- **Download progress:** browser downloads show name, size and speed on the
  notch, then a "Downloaded" pop-up that opens the folder.
- **Quick launch:** your favourite apps one click away on Home.
- **Claude Code usage:** tokens today, the current 5-hour window (and when it
  resets), the last 30 days and a 7-day chart, read from Claude Code's local logs.
- **Status at a glance:** Wi-Fi signal, Bluetooth, battery in the header.
- **Weather** (optional): type your city in settings; from Open-Meteo, no account.
- **Update check** (optional): once a day against GitHub releases.

## Install

**Installer (recommended):** download `LwkNotch-Setup-x.y.z.exe` from the
[latest release](../../releases/latest) and run it. No admin rights needed: it
installs to `%LOCALAPPDATA%\Programs\LwkNotch`, adds a Start menu entry, can
start LwkNotch with Windows, and shows up in *Apps & features* for uninstalling
(which also removes the Claude Code hooks). With the update check on, new
versions install with one click from the "is out" pop-up.

**Portable:** download `lwknotch.exe`, put it anywhere and run it, then open
the notch → ⚙ → turn on **Start with Windows**. If you move it later, just run
it from the new place: Start with Windows and the Claude hooks follow it.

> Windows SmartScreen may warn about an unrecognized app because the exe isn't
> code-signed. Choose **More info → Run anyway**, or build it yourself.

With [Scoop](https://scoop.sh):

```powershell
scoop install https://raw.githubusercontent.com/LwkMoon/LwkNotch/main/packaging/scoop/lwknotch.json
```

With winget:

```powershell
winget install LwkMoon.LwkNotch
```

Requires Windows 10 (1809 or newer) or Windows 11.

## Using it

| Do this | To |
|---|---|
| Hover the notch | Expand it (tabs: Home, Calendar, Claude, Clipboard, Shelf, Focus, GitHub) |
| Push the cursor against the top edge when a window covers it | Peek |
| `Alt+Shift+N` | Open / close the notch |
| `Alt+Shift+S` | Quick Snip |
| `Alt+Shift+V` | Open the Clipboard tab |
| `Alt+Shift+M` | Mute / unmute the microphone |
| `Alt+Shift+C` | Pick a colour from the screen |
| `Alt+Shift+T` | Copy text from the screen |
| `Alt+Shift+K` | Keep awake on / off |
| Scroll over the small notch | Change the volume |
| Scroll in the open notch | Scroll lists (clipboard, shelf, settings) |
| Click the song's progress bar | Seek |
| Right-click an app shortcut / clipboard item | Remove it |
| Right-click the notch or the tray icon | Quick menu (quit, settings file…) |

### Claude Code alerts

Turn on **Claude Code alerts** in the notch's settings (or from the tray menu).
LwkNotch adds two hooks to `~/.claude/settings.json` (and keeps a backup of the
original next to it). From a terminal:

```powershell
lwknotch.exe setup-claude            # add the hooks
lwknotch.exe setup-claude --remove   # remove them
```

Claude Code then runs `lwknotch.exe hook` when it needs you (`Notification`)
or finishes (`Stop`). A "finished" alert is skipped if you're already looking at
that window. If you move the exe, the hooks are updated the next time it starts.

### Calendar

Windows only lets packaged Store apps read its own calendar, so LwkNotch reads
calendar links instead. Open the Calendar tab → **Add a calendar link** and paste:

- **Google Calendar:** Settings → your calendar → *Integrate calendar* →
  **Secret address in iCal format**
- **Outlook:** Settings → Calendar → Shared calendars → *Publish a calendar* →
  **ICS** link

Links are refreshed every 30 minutes while the calendar is in view.

## Settings

Most things have a switch in the notch (⚙). Everything lives in
`%APPDATA%\LwkNotch\settings.json`, which is reloaded the moment you save it.
Highlights:

| Key | Default | Meaning |
|---|---|---|
| `style` | `"glass"` | `"glass"` (dark translucent) or `"solid"` (black) |
| `glass_tint` | `0.86` | Darkness of the glass, 0–1 |
| `theme` | `"midnight"` | Colour theme: `midnight`, `lwkmoon`, `graphite`, `ocean`, `forest`, `rose`, `sunset`, `lavender`, `mono` |
| `accent_color` | `"#D97757"` | Highlight color (today, timer, buttons) |
| `accent_source` | `"custom"` | `"custom"` (uses `accent_color`), `"windows"` (the Windows accent colour) or `"album"` (the album art's colour while music plays) |
| `glow` | `false` | Thin accent glow around the notch; pop-ups glow in their own colour |
| `animation_speed` | `1.0` | Relaxed 0.7 · Normal 1.0 · Snappy 1.4 |
| `ui_scale` | `1.0` | Overall size (Small 0.9 · Normal 1.0 · Large 1.15 · Larger 1.3) |
| `monitor` | `0` | 0 = primary, 1.. = other monitors |
| `collapsed_width` / `expanded_width` | `190` / `440` | Sizes in DIPs |
| `auto_hide` | `true` | Hide when a window covers the notch |
| `peek_dwell_ms` | `250` | How long to rest on the top edge before peeking |
| `peek_zone_width` | `300` | Width of the top-edge trigger zone |
| `ignored_apps` | `[]` | Process names that never hide the notch, e.g. `"Rainmeter.exe"` |
| `hud_duration_ms` | `1600` | How long pop-ups stay |
| `low_battery_percent` | `20` | When to warn (also at 10%) |
| `snip_hotkey` / `toggle_hotkey` / `clipboard_hotkey` | `"Alt+Shift+S"` / `"Alt+Shift+N"` / `"Alt+Shift+V"` | Global shortcuts (`""` to disable) |
| `snip_auto_save` | `false` | Save every snip to Pictures\Screenshots |
| `focus_minutes` / `break_minutes` | `25` / `5` | Pomodoro lengths |
| `launchers` | `[]` | Quick-launch apps (add them with the + button) |
| `calendar_urls` | `[]` | iCal links (add them in the Calendar tab) |
| `event_reminder_minutes` | `5` | Reminder before calendar events (`0` = off) |
| `github_username` | `""` | Set it from the GitHub tab |
| `weather_city` / `weather_fahrenheit` | `""` / `false` | Weather on Home (set the city in ⚙) |
| `scroll_volume` | `true` | Mouse wheel over the small notch changes the volume |
| `check_updates` | `false` | Look for a newer release once a day |
| `mic_hotkey` | `"Alt+Shift+M"` | Mute / unmute the microphone (`""` to disable) |
| `respect_focus_assist` | `true` | Pop-ups stay quiet while Windows' Focus Assist is on |
| `keep_awake_hotkey` | `"Alt+Shift+K"` | Keep awake on / off (`""` to disable) |
| `keep_awake_minutes` | `60` | How long Keep awake lasts (`0` = until turned off) |
| `keep_awake_screen` | `true` | Keep the screen on too, not just the PC |
| `colour_hotkey` | `"Alt+Shift+C"` | Colour picker (`""` to disable) |
| `colour_format` | `"hex"` | How picked colours are copied: `"hex"`, `"rgb"` or `"hsl"` |
| `text_hotkey` | `"Alt+Shift+T"` | Text from screen (`""` to disable) |

Other data stays next to it: pinned clipboard items (`pins.json`), the shelf
(`shelf.json`), the quick note (`note.txt`) and caches.

## Performance

Measured on a Dell Latitude E5450 (Core i5-5300U from 2015, 8 GB RAM, Windows 10, 1366×768):

| | |
|---|---|
| Idle CPU | **0%** (no polling: Windows notifies the app of every change) |
| Idle memory | ~10 MB private |
| One open/close animation | ~45 ms of CPU in total |
| Binary | ~1 MB, single portable exe |

Frames are drawn on the CPU and handed to Windows as a layered window, so the
notch keeps working even when the GPU driver misbehaves.

## FAQ

**Why no blur behind the glass?** Windows 10's blur only works on plain
rectangles and ignores custom window shapes, so the rounded notch uses a dark
translucent tint instead (or solid black).

**Windows' volume pop-up still shows on Windows 11.** Hiding it relies on how
Windows 10 builds that pop-up; Windows 11 does it differently.

**The notch disappeared!** A window is probably covering the top of the screen:
push your cursor to the top edge to peek, or press `Alt+Shift+N`. To keep it
always visible, turn off *Hide when a window covers the notch*.

**Something's off.** Start it with `LWKNOTCH_LOG=1` set and check
`%TEMP%\lwknotch.log`, then [open an issue](../../issues).

## Building

Requires Rust (stable, MSVC toolchain) and the Windows SDK (for the resource compiler).

```powershell
cargo build --release
.\target\release\lwknotch.exe
```

See [CONTRIBUTING.md](CONTRIBUTING.md) for how the code is organized.

## License

[MIT](LICENSE) © LwkMoon
