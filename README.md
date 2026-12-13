# LWK Notch

A Dynamic-Island-style notch for Windows that **never gets in your way** and
**costs almost nothing** to run.

Most notch apps sit on top of whatever you're doing: maximize a browser and the
notch covers your tabs. LWK Notch slides away the moment any window needs the
top of the screen, and comes back when you push your cursor against the top
edge.

## Features

- **Gets out of the way:** hides automatically when a maximized, full-screen,
  snapped or simply nearby window overlaps it.
- **Peek:** rest the cursor on the very top pixel row for 250 ms and the notch
  slides down over the app. Clicking (e.g. on a browser tab) cancels it.
- **Media controls:** album art, title, artist, progress and play/pause/next/
  previous for Spotify, browsers, VLC… anything Windows can control.
- **Live activity:** a small album thumbnail and sound-wave while music plays.
- **Volume & brightness:** changes show in the notch, and Windows' own pop-up
  is hidden so you never see both. If LWK Notch closes or crashes, a tiny
  watchdog brings Windows' pop-up straight back.
- **Pop-ups everywhere except full screen:** volume, brightness, battery,
  Bluetooth, Caps Lock and Claude alerts drop down over any window, maximized
  included, then slide away. In a full-screen app (games, F11 browsers, videos)
  the notch stays out of sight; Windows' own small volume box is used for
  feedback there, and Claude alerts wait until you leave full screen.
- **Status pop-ups:** charging / unplugged / low battery, Caps Lock on/off,
  Bluetooth device connected/disconnected.
- **Privacy dots:** orange while an app uses your microphone, green for the
  camera, with a pop-up naming the app.
- **Claude Code alerts:** the notch drops down when Claude needs your input or
  finishes a turn (with the start of its reply). Click to jump to the window
  it's running in. Turn on from the tray menu → *Claude Code alerts*.
- **Glass or solid:** blurred dark glass by default, solid black for weak GPUs.
- **Light:** a single native exe, event-driven, ~0% CPU when idle.

- **Tabs in the expanded notch:**
  - **Home:** music, or a big clock and date when nothing plays.
  - **Claude:** Claude Code usage from its local logs: today, the current
    5-hour window (with time until it resets), the last 30 days, a 7-day chart,
    and an estimate of the API value. Nothing is uploaded.
  - **Clipboard:** the last 25 things you copied, text and images. Click to
    copy again, pin to keep across restarts. Private copies from password
    managers are never recorded.
  - **GitHub:** your contribution graph, yearly total and streaks. Click the
    name field and type any username; no login needed.

See [PLAN.md](PLAN.md) for the roadmap (file shelf, timers, quick note and more).

## Claude Code alerts

Tray menu → **Claude Code alerts** adds two hooks to `~/.claude/settings.json`
(a backup of the original is saved next to it). Or from a terminal:

```powershell
lwknotch.exe setup-claude            # add the hooks
lwknotch.exe setup-claude --remove   # remove them
```

Claude Code then runs `lwknotch.exe hook` when it needs you (`Notification`)
or finishes (`Stop`). The alert for a finished turn is skipped if you're
already looking at that window.

## Build

Requires Rust (stable, MSVC toolchain).

```powershell
cargo build --release
.\target\release\lwknotch.exe
```

## Settings

Right-click the tray icon (or click the gear in the expanded notch) for quick
toggles. Everything else lives in `%APPDATA%\LwkNotch\settings.json`, which is
reloaded automatically when you save it.

| Key | Default | Meaning |
|---|---|---|
| `style` | `"glass"` | `"glass"` or `"solid"` |
| `glass_tint` | `0.86` | Darkness of the glass (0–1) |
| `ears` | `true` | Concave corners where the notch meets the screen edge |
| `monitor` | `0` | 0 = primary, 1.. = other monitors |
| `collapsed_width` / `collapsed_height` | `190` / `32` | Collapsed size (DIPs) |
| `expanded_width` / `expanded_height` | `440` / `176` | Expanded size (DIPs) |
| `auto_hide` | `true` | Hide when a window covers the notch |
| `peek_dwell_ms` | `250` | Time on the top edge before peeking |
| `peek_zone_width` | `300` | Width of the top-edge trigger zone |
| `peek_in_games` | `false` | Allow peeking in exclusive full-screen games |
| `hide_delay_ms` | `450` | Delay before a peeked notch slides away |
| `hover_expand_delay_ms` | `120` | Hover time before expanding |
| `collapse_delay_ms` | `350` | Delay before collapsing after the cursor leaves |
| `animation_speed` | `1.0` | Animation speed multiplier |
| `show_visualizer` | `true` | Sound-wave animation while music plays |
| `ignored_apps` | `[]` | Process names that never hide the notch, e.g. `"Rainmeter.exe"` |
| `volume_hud` / `brightness_hud` | `true` | Show volume / brightness changes |
| `hide_system_osd` | `true` | Hide Windows' own volume pop-up (Windows 10) |
| `hud_duration_ms` | `1600` | How long pop-ups stay |
| `battery_alerts` | `true` | Charging / unplugged / low-battery pop-ups |
| `low_battery_percent` | `20` | Level that counts as low (also warns at 10%) |
| `caps_lock_hud` | `true` | Caps Lock pop-up (restart to apply) |
| `bluetooth_hud` | `true` | Bluetooth connect/disconnect pop-ups |
| `privacy_indicators` | `true` | Mic / camera dots and pop-ups |
| `agent_alerts` | `true` | Claude Code alerts |
| `agent_alert_on_finish` | `true` | Also alert when Claude finishes a turn |
| `agent_alert_duration_ms` | `7000` | How long an alert stays |
| `github_username` | `""` | Username for the GitHub tab (set it from the notch) |

## Debugging

Set `LWKNOTCH_LOG=1` before starting and events are written to
`%TEMP%\lwknotch.log`.

## License

MIT
