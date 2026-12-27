# Changelog

## 0.3.1 (2026-12-27)

### Features
- LwkMoon theme: warm black with a thin gold rim, the same look as LwkDock.
  Text and icons turn cream and the music visualizer and progress bar are gold.

## 0.3.0 (2026-12-17)

### Features
- Keep awake (`Alt+Shift+K`, the cup in the Focus tab, or the tray menu):
  the PC and screen stay on for 30 min, 1 or 2 hours, or until turned off,
  with an amber dot on the small notch.
- Colour picker (`Alt+Shift+C` or the tray menu): a magnifier over the frozen
  screen, arrow keys for single pixels, and a click copies the colour as HEX,
  RGB or HSL. The pop-up shows all three formats and the last 8 colours.
- Text from screen (`Alt+Shift+T` or the tray menu): drag over any text and
  Windows' offline OCR reads it and copies it.
- Copy the text in an image: hover an image in the Clipboard tab and click
  the Aa button.
- Every shortcut now has a button too: the colour picker and text from screen
  sit next to the clipboard search, and the microphone mute is in the Sound
  panel and the tray menu.
- Click the Wi-Fi or Bluetooth icon in the open notch to turn it on or off.
  The Bluetooth icon now shows whenever the PC has Bluetooth, dimmed with a
  slash while it's off.

### Settings
- Quick Snip, the colour picker and text from screen are grouped under
  Screen tools.

### Fixes
- Play / pause shows right away. Before, the notch could keep showing
  "paused" for a few seconds while music was already playing, because it
  redrew the album art on every play or pause before updating the button.

## 0.2.2 (2026-12-15)

### Install
- The C runtime is now built into the exe, so LwkNotch installs and runs on
  PCs without the Microsoft Visual C++ Redistributable. Before, Windows showed
  a "VCRUNTIME140.dll was not found" error there.

## 0.2.1 (2026-12-15)

### Install and updates
- A silent install no longer starts the notch unless it was already
  running, so `winget install` finishes cleanly. One-click updates and
  `winget upgrade` still restart it.

## 0.2.0 (2026-12-15)

### Appearance
- Eight colour themes (Midnight, Graphite, Ocean, Forest, Rose, Sunset,
  Lavender, Mono) in a new Appearance section of the settings.
- Accent swatches, the Windows accent colour, or the album art's colour
  while music plays.
- Optional glow around the notch; pop-ups glow in their own colour.
- Relaxed / Normal / Snappy animation speeds.

### Features
- Clipboard search: filter the history as you type; Enter copies the top
  match and closes the notch.
- Switch the output device from the Sound panel.
- The media card shows which app is playing, with its icon.
- Bluetooth earbuds and headsets show their battery level in the connect
  pop-up and the header, with a warning at 20% and 10%.
- Alt+Shift+M mutes the microphone (pop-up and a red dot while muted).
- Pop-ups stay quiet while Windows Focus Assist is on.

### Install and updates
- Per-user installer (no admin): Start menu entry, optional autostart,
  uninstaller that also removes the Claude Code hooks.
- One-click updates: download, SHA-256 check and silent install from the
  update pop-up.
- Start with Windows and the Claude Code hooks follow the exe when it moves.
- `lwknotch --quit` closes a running notch cleanly.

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
