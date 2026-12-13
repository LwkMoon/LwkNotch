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
- **Glass or solid:** blurred dark glass by default, solid black for weak GPUs.
- **Light:** a single native exe, event-driven, ~0% CPU when idle.

See [PLAN.md](PLAN.md) for the roadmap (system HUDs, Claude Code alerts, AI
usage, clipboard history, GitHub contributions, and more).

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

## License

MIT
