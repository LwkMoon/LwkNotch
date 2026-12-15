# Contributing to LwkNotch

Thanks for helping! Bug reports, ideas and pull requests are all welcome.

## Ground rules

- **Stay light.** Idle CPU must stay at 0%: react to Windows notifications,
  never poll. Anything that needs a periodic timer should only run while it's
  visible or actually needed (see the visualizer, the focus timer, downloads).
- **Never be in the way.** New UI must respect auto-hide, peeking and full screen.
- **No new heavy dependencies.** The app is Rust + the `windows` crate + serde.
- Run `cargo fmt`, `cargo clippy` and `cargo test` before opening a PR.

## How the code is organized

```
src/
  main.rs          entry point, single instance, helper modes (hook, watchdog, setup-claude)
  app.rs           the notch window, its state machine and the main loop
  app/             views and features that extend `App`
    header.rs      tab bar and status icons
    tabs.rs        Home, Claude usage, Clipboard, GitHub
    calendar_view.rs, focus.rs, shelf.rs, launch.rs, settings_view.rs, sound_view.rs
    popups.rs      pop-ups (HUDs, alerts) and when they show
    collapsed.rs   the small notch's live activities
    snip_ui.rs     Quick Snip overlay and preview
    edit.rs        text fields
    util.rs        shared drawing/formatting helpers
  gfx.rs           Direct2D/DirectWrite drawing into a layered window
  anim.rs, shape.rs  springs and the notch outline
  coverage.rs      "is a window covering the notch?" + full-screen detection
  mousehook.rs     top-edge peek trigger and Caps Lock (low-level hooks)
  media.rs, audio.rs, power.rs, wifi.rs, bluetooth.rs, privacy.rs, downloads.rs
                   event sources, each on its own thread or callback
  osd.rs           hiding Windows' volume pop-up + crash-safe watchdog
  agent.rs         Claude Code hook + alert delivery (WM_COPYDATA)
  usage.rs         Claude Code usage from local transcripts
  mixer.rs         per-app volume (audio sessions)
  clipboard.rs, dragdrop.rs, shell.rs, snip.rs, http.rs, github.rs, calendar.rs,
  weather.rs, updates.rs
  settings.rs      settings.json (watched and live-reloaded)
```

### The event model

The window procedure never touches app state. It only pushes an `Ev` onto a
queue; the main loop drains the queue and calls `App::handle`. Background
threads post window messages to wake it. This keeps re-entrant Win32 calls
(ShowWindow, menus, drag and drop) from ever clashing with app state.

The loop blocks in `GetMessage` when idle and only renders frames (paced by
`DwmFlush`) while a spring animation is running.

## Debugging

Set `LWKNOTCH_LOG=1` and every event is written to `%TEMP%\lwknotch.log`.
Use the `log!` macro to add your own lines; it costs nothing when logging is off.

## Releasing

1. Bump the version in `Cargo.toml` and update `CHANGELOG.md`.
2. Write the notes in `docs/release-notes-vX.Y.Z.md`.
3. Push a tag like `v0.2.0`.

The release workflow builds `lwknotch.exe`, a zip, the installer
(`LwkNotch-Setup-x.y.z.exe`, from `packaging/installer/lwknotch.iss` with Inno
Setup, plus a copy named `LwkNotch-Setup.exe` that the website links to) and SHA-256 checksums, and creates a **draft** GitHub release with
those notes. The installer's checksum file is what one-click updates verify
against, so keep both assets in every release. Check it, then publish it.
Finally, update the version and hash in `packaging/scoop/lwknotch.json`, and
the version, URL and installer hash in `packaging/winget/` (then submit those
three files to [winget-pkgs](https://github.com/microsoft/winget-pkgs) under
`manifests/l/LwkMoon/LwkNotch/<version>/`).
