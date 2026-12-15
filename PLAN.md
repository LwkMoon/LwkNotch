# LwkNotch: plan and status

A Dynamic-Island-style notch for Windows that **never gets in your way** and
**costs almost nothing** to run.

## Core principle: the notch is never an obstacle ✅

| Situation | Behaviour |
|---|---|
| A window overlaps the notch (maximized, snapped, full screen, dragged up) | Slides up and hides |
| Nothing covers the top-center | Sits there, collapsed |
| Cursor pushed against the top pixel row for 250 ms | Peeks down over the app |
| A mouse button is pressed during the dwell | Peek is cancelled |
| Cursor leaves a peeked notch | Slides back up |
| Pop-ups (volume, battery, Bluetooth, Wi-Fi, downloads, Claude…) | Show over any window except full-screen apps |
| Full-screen app (game, F11 browser, video) | No pop-ups; Windows' own volume box gives feedback; Claude alerts wait |

## Performance budget ✅

| Metric | Target | Measured |
|---|---|---|
| Idle CPU | 0% | 0 ms over 15 s |
| Idle RAM | < 15 MB | ~11 MB private |
| Binary | < 5 MB | ~1 MB |

## Phases

- **Phase 1: Core** ✅ window, auto-hide + peek, springs, media controls, tray, settings, DPI.
- **Phase 2: System takeover + agent alerts** ✅ volume/brightness HUD (Windows OSD hidden, crash-safe watchdog), battery, mic/camera, Caps Lock, Bluetooth, Claude Code alerts.
- **Phase 3: Your tools** ✅ Claude Code usage tab, clipboard history, GitHub contributions.
- **Phase 4: Productivity** ✅ Quick Snip, Wi-Fi/Bluetooth status, download progress, quick launch, calendar (iCal), Focus timer + note, file shelf.
- **Phase 5: Polish & release** ✅ settings panel (size, monitor), accent color, global shortcuts, weather, update check, calendar reminders, volume mixer, output-device pop-up, quiet mode, seek, scroll-for-volume, app icon + version info, CI and release workflows, docs.

- **v0.2.0** ✅ themes and accents (Windows / album colour), glow, animation speed, clipboard search, output device switching, playing app on the media card, Bluetooth battery levels, mic mute shortcut, Focus Assist, installer, one-click updates, self-repairing paths, winget manifest.
- **v0.2.1** ✅ silent installs no longer start the app (winget install test).
- **v0.2.2** ✅ the C runtime is built into the exe (no Visual C++ Redistributable needed).
- **v0.3.0** ✅ keep awake, colour picker, text from screen, Screen tools section in settings.

## v0.3.0: screen tools

Three small tools, all off the hot path: nothing runs until you press the
shortcut, so idle CPU stays at 0%. Built in this order, one commit each.

**1. Keep awake** (`Alt+Shift+K`, Focus tab button, tray menu)
- `SetThreadExecutionState` keeps the PC (and optionally the screen) awake.
  Windows drops the request by itself if the app exits or crashes, so no
  watchdog is needed.
- For 30 min / 1 h / 2 h or until turned off. The time limit is a one-shot
  timer, not a poll.
- A small amber dot on the closed notch while it's on, and a pop-up when it
  turns on or off.
- Settings: shortcut, keep the screen on too (default on).

**2. Colour picker** (`Alt+Shift+C`, tray menu)
- Freezes the screen like Quick Snip, then a magnifier follows the cursor
  with a pixel grid, crosshair and the HEX value. Arrow keys move one pixel,
  click picks, Esc cancels.
- Copies the colour in the chosen format (HEX, RGB or HSL). The pop-up shows
  the swatch with all three; click one to copy that instead.
- The last 8 colours stay in the pop-up for this session.
- Settings: shortcut, copy format.

**3. Text from screen** (`Alt+Shift+T`, tray menu)
- The same frozen screen and drag-to-select as Quick Snip, then
  `Windows.Media.Ocr` reads the text offline on a background thread and
  copies it.
- Small selections are scaled up first for better accuracy; large ones are
  scaled down to the engine's size limit.
- Pop-up: "Copied N lines" with the first line, or "No text found".
- Uses the OCR languages Windows already has for your display languages.
- Settings: shortcut.

**Shared work**
- Quick Snip's overlay gets a mode (Snip, Colour, Text) instead of three
  copies of it.
- A "Screen tools" section in settings for the three tools and Quick Snip.
- Tests for the colour formats, OCR line joining and keep-awake labels (no
  tests that move the mouse).
- README, CHANGELOG, release notes, and three new feature cards on the site.
- New `windows` features: `Media_Ocr`, `Graphics_Imaging`, `Globalization`.

**Not in 0.3.0:** calculator, Microsoft Store listing, live demo on the site.

## Ideas for later

- Calendar: Join button for Meet / Zoom / Teams links (planned for 0.2.0, moved).
- Notification takeover (needs a packaged app identity; dropped for now).
- Windows 11 volume flyout replacement.
- Battery levels for Bluetooth LE devices (mice, keyboards).
- Multi-monitor: follow the cursor; checks at 125% / 150% scaling.
- Light theme, keyboard navigation, code signing, translations.
