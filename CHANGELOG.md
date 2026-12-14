# Changelog

## 0.1.0 (2026-12-14)

The first release.

### The notch
- Slides away whenever a window overlaps it; peek by resting the cursor on the
  top edge (clicks cancel the peek). Hidden entirely in full-screen apps.
- Spring animations, glass or solid look, accent color, per-monitor DPI.
- Drawn on the CPU into a layered window: 0% CPU when idle, works even when
  the GPU driver misbehaves.

### Pop-ups
- Volume and brightness (Windows' own pop-up hidden, restored by a watchdog
  if the app exits or crashes), battery, Caps Lock, Bluetooth, Wi-Fi,
  microphone/camera in use, downloads, Claude Code alerts, timer done.

### Tabs
- Home: media controls with album art, or a big clock; next calendar event;
  quick-launch app shortcuts.
- Calendar: month grid and agenda from iCal links (Google, Outlook), with a
  reminder pop-up before each event.
- Claude: Claude Code usage (today, 5-hour window, 30 days, 7-day chart).
- Clipboard: history of text and images with pins.
- Shelf: drag files in and out.
- Focus: Pomodoro timer and a quick note.
- GitHub: contribution graph and streaks for any username.
- Settings: switches for every feature.

### Tools
- Quick Snip (Alt+Shift+S): region capture to clipboard, save to Pictures.
- Click the progress bar to seek; scroll over the small notch for volume.
- Optional weather (Open-Meteo) and once-a-day update check.
- A welcome pop-up on first run; tray menu with Open, Quick Snip, Settings.
- "Playing on …" pop-up when the audio output device changes.
- Quiet mode: pause pop-ups for an hour (a lavender dot shows it's on).
- Volume mixer: master volume and per-app sliders with mute.
- Alt+Shift+N opens/closes the notch.
- `lwknotch setup-claude` adds Claude Code hooks.
