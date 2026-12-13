# LWK Notch — Plan

A Dynamic-Island-style notch for Windows that **never gets in your way** and
**costs almost nothing** to run.

---

## 1. Core principle: the notch is never an obstacle

| Situation | Behaviour |
|---|---|
| Any real app window overlaps the notch area (maximized, full-screen, snapped, or just dragged to the top) | Notch slides up and hides completely |
| Nothing covers the top-center | Notch sits there, collapsed |
| Mouse pushed against the **very top pixel row**, inside the trigger zone, held **250 ms** | Notch slides down (peek) over the app |
| Mouse leaves the revealed notch | Short grace delay, then it slides back up |
| A mouse button is pressed during the dwell | Peek is cancelled (clicking browser tabs never opens it) |
| Exclusive full-screen game / presentation mode | Notch fully hidden, peek disabled (configurable) |
| Transient events while hidden (volume, battery, agent alert) | Notch drops down briefly, shows it, slides back up |
| In full-screen games/movies | Volume/brightness HUD still shows; everything else waits until you leave full-screen |

The "covered" rule: enumerate visible, non-minimized, non-cloaked, real
top-level windows (ignoring the desktop, taskbar and tool windows). If any
intersects the notch rectangle on the notch's monitor → hide.

## 2. Performance budget (hard requirement)

| Metric | Target |
|---|---|
| Idle RAM | < 15 MB |
| Idle CPU | 0 % — no polling, fully event-driven |
| GPU | only while an animation is running |
| Binary | single portable `.exe`, < 5 MB |
| Startup | < 200 ms |

How:
- `SetWinEventHook` for foreground / move / resize / minimize / cloak events
  (debounced), never a polling loop.
- Top-edge detection via a low-level mouse hook on its own tiny thread that does
  nothing but compare two integers and post a message on state changes.
- Render loop only runs while animating, paced by `DwmFlush` (vsync); otherwise
  the main thread blocks in `GetMessage`.
- When hidden, the window is actually hidden (`SW_HIDE`), so DWM composes nothing.

## 3. Tech stack

- **Rust** (stable, MSVC toolchain) + official **`windows`** crate.
- **Direct2D + DirectWrite** for drawing, **WIC** for images (album art).
- Icons from the system icon font (Segoe Fluent Icons on Win11, Segoe MDL2 Assets on Win10): no image assets.
- WinRT `GlobalSystemMediaTransportControlsSessionManager` for media.
- `serde` / `serde_json` for settings. No web views, no Electron, no .NET.
- Supports Windows 10 (1809+) and Windows 11.

## 4. Look & feel

- Black pill attached to the top edge, rounded bottom corners.
- **Default: dark translucent glass.** Option: **solid black**.
  Note: Windows 10's system blur can only blur a plain rectangle and ignores
  custom window shapes, so the glass is a translucent tint without blur.
- Spring-physics animations (width, height, radius, content fade), like a
  phone's dynamic island.
- Collapsed: tiny live info (album art + sound-wave while music plays).
- Expanded: tabs: **Home**, **GitHub**, **Clipboard**, **AI** + a settings button.

## 5. Phases

### Phase 1: Core ✅
1. Notch window (topmost, no focus steal, not in Alt+Tab/taskbar), per-monitor DPI aware.
2. Auto-hide + top-edge peek system (section 1).
3. Collapse ⇄ expand on hover/click with spring animations.
4. Media controls: album art, title, artist, play/pause/next/prev, progress
   (Spotify, browsers, VLC… anything using Windows media controls).
5. Tray icon: Settings, Pause auto-hide, Start with Windows, Quit.
6. Settings in `%APPDATA%\LwkNotch\settings.json`, live-reloaded on save:
   size, dwell time, trigger zone, hide delay, animation speed, glass/solid,
   per-app exceptions, monitor choice.
7. Multi-monitor + DPI scaling.

### Phase 2: System takeover + agent alerts ✅
8. Volume / brightness / media-key HUD in the notch; Windows' own OSD hidden.
   **Safety rule:** if LWK Notch exits or crashes, Windows' OSD comes back.
9. Battery: charging animation, low-battery warning.
10. Indicators: mic / camera in use, Caps Lock, Bluetooth device connected.
11. **Agent alerts (Claude Code):** `lwknotch notify` command wired to
    Claude Code hooks (`Notification`, `Stop`). The notch drops down: *"Claude Code
    needs you in <project>"*; click to focus the terminal. One-click hook setup.

### Phase 3: Your tools ✅
12. **AI usage tab (Claude Code):** tokens, estimated cost, sessions per
    day/week/month from local logs (`~/.claude/projects/**.jsonl`). Plan-limit %
    shown only as a clearly labelled *estimate*. Other tools (Codex, etc.) are optional plug-ins later.
13. **Clipboard history:** event-driven (`AddClipboardFormatListener`), text +
    images, last 25 items, in memory only (lost on restart) unless pinned. Skips
    content password managers mark as private.
14. **GitHub contributions:** type a username (no login), shows the contribution
    grid, yearly total and current streak; cached, refreshed hourly.

### Phase 4: Productivity
15. File shelf (drag files in, drag them out later).
16. Timer / stopwatch / Pomodoro (countdown visible in collapsed notch).
17. Quick note.
18. Clock + calendar.

### Phase 5: Extras & release
19. Weather (opt-in, network).
20. Themes, colors, notch shapes, global hotkey.
21. Public GitHub release, README with GIFs, Scoop / winget, opt-in update check.

### Dropped
- Notification takeover: Windows notifications stay as they are.

## 6. Project

- MIT license, no telemetry, no network unless a network feature is used
  (GitHub tab, weather, update check).
- Build: `cargo build --release` → `target/release/lwknotch.exe`.
