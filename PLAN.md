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

## Ideas for later

- Calendar: Join button for Meet / Zoom / Teams links (planned for 0.2.0, moved).
- Notification takeover (needs a packaged app identity; dropped for now).
- Windows 11 volume flyout replacement.
- Battery levels for Bluetooth LE devices (mice, keyboards).
- Multi-monitor: follow the cursor; checks at 125% / 150% scaling.
- Light theme, keyboard navigation, code signing, translations.
