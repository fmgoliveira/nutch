<div align="center">

<img src="crates/nutch/assets/nutch.ico" width="72" alt="">

# Nutch

**A Dynamic Island for Windows.**
One glass island at the top of the screen that takes the place of a status bar: clock, media, workspaces, system stats, quick controls, notifications and more, a hover away.

Native Rust on the Windows compositor. Idle, it uses 20 to 25 MB of memory and almost no CPU.

https://github.com/user-attachments/assets/5683d721-610f-4397-bc48-f0a220007b60

</div>

## What it does

The island stays small while you work and grows when you rest the pointer on it. Scroll over it to move between views. Everything animates with springs that run in the Windows compositor, so the app itself does no work per frame.

<p align="center"><img src="docs/images/compact.png" width="420" alt="The closed island: workspaces, music playing, the clock, Claude usage, Wi-Fi, Bluetooth and battery"></p>

<div align="center">
<img src="docs/images/home.png" width="720" alt="The Nutch island open on its Home view: the playing song, the weather and the date">
</div>

- **Closed island.** Wyndow, GlazeWM or Komorebi workspaces, the playing media with equalizer bars, the clock, Claude usage, Wi-Fi, Bluetooth, keyboard layout, battery, and badges for new notifications and updates. You choose what goes left, centre and right.
- **Popups.** Volume, brightness, mic mute, Caps/Num Lock, track changes, Bluetooth devices, charging, low battery, layout switches and notifications grow out of the island for a moment and go back.
- **Home.** The playing media with album art, seek, shuffle and repeat, the weather (Open-Meteo, with an hourly forecast on click) and a calendar. The album colour tints the glass.
- **System.** CPU, memory, GPUs, network and disks as tiles with live history. A click grows a tile into full details.
- **Controls.** Wi-Fi and Bluetooth managed in place (join, pair, forget), Do not disturb, mic mute, volume, brightness (external monitors too) and mic sliders with device switching, the volume of each app, the system tray, keyboard layouts and power actions.
- **Inbox.** Windows' notification centre as cards grouped by app, plus pending winget, Scoop and Windows updates with "Update all".
- **Calls.** In a Teams, Discord, WhatsApp or browser call the island shows a timer and a mute button that mutes the system mic.
- **Your phone.** Links with an Android phone through the free KDE Connect app: its notifications in the Inbox with replies, low battery warnings, a shared clipboard, files both ways (Ctrl + drag onto the island), texts, who is calling, its music, ringing a lost phone and joining its hotspot. The app for iPhone links too but offers less: no texts, and notifications only over Bluetooth, to read and dismiss, which is experimental and off by default.
- **Timer and focus.** A timer with presets and a focus mode that keeps notifications away, with the time left beside the clock.
- **Codes and screenshots.** A login code in a notification is one click from the clipboard, and a new screenshot can be dragged straight out of the island.
- **Privacy dots.** A dot while an app uses the camera or the microphone, and a popup with the app's name.
- **File shelf.** Drag files onto the island to park them, then drag them out somewhere else.
- **Open apps.** An optional view of the open windows, as the taskbar would list them: your monitor by Komorebi workspace, the other monitors and untiled windows apart. Click to bring one up, middle-click to close it.
- **Claude Code.** Usage rings for the 5-hour and weekly limits, when they will run out and, through Claude Code hooks, a live list of sessions that are working or waiting for you.
- **Your own widgets.** Any script that prints JSON can be a widget, and a local hook endpoint lets other tools push values and popups (`docs/SCRIPTS.md`).
- **Getting out of the way.** Clicks beside the island go through. Hold Alt over it to see and click through it, drag things across it, stash it with `Win+Alt+N`, hide it in fullscreen apps, or shrink it to a thin line for chosen apps.
- **Themes.** Glass (default), milky light glass, solid graphite, OLED black and hyperglass (calm and dark, with vivid colors and a thin lit edge), with or without a shadow, a floating pill or an attached notch, the Windows accent or your own.
- **Settings app.** Every option has a place in a settings app styled like the island. The YAML file stays the source of truth and both sides reload live.

| System | Controls |
|---|---|
| ![The System view: CPU, memory, GPU, network, disk and Claude usage tiles](docs/images/system.png) | ![The Controls view: Wi-Fi and Bluetooth cards, toggles, sliders and power actions](docs/images/controls.png) |

| Inbox | Settings app |
|---|---|
| ![The Inbox view with notifications grouped by app and pending updates](docs/images/inbox.png) | ![The settings app on its Appearance page](docs/images/settings.png) |

<sub>The island pictures are mock-ups with sample data, drawn to the design tokens (<code>docs/images/mock</code>); the settings app is a real capture.</sub>

## Requirements

- Windows 11 23H2 or later (x64). Windows 10 is not supported.
- Optional: [Wyndow](https://github.com/fmgoliveira/wyndow), [GlazeWM](https://github.com/glzr-io/glazewm) or [Komorebi](https://github.com/LGUG2Z/komorebi) for the workspace dots, [Claude Code](https://claude.com/claude-code) for the Claude widgets, winget or Scoop for update checks, a GPU whose driver reports its temperature (NVIDIA, or AMD and others through Windows, as Task Manager shows it).

## Install

Download `nutch-<version>-setup.exe` from the [latest release](https://github.com/fmgoliveira/nutch/releases/latest) and run it. It isn't signed by a publisher Windows knows, so SmartScreen may warn about it: choose "More info", then "Run anyway".

It installs for your user alone, without administrator rights: it copies Nutch to `%LOCALAPPDATA%\Programs\nutch`, lists it in Settings > Apps and the Start menu, starts it with Windows and starts it now. It looks for a new version on GitHub once a day and installs it while you are away; Settings > Widgets > Nutch updates turns either off. Running the installer of a newer version works too. Your settings stay.

Notifications need one more step. The Inbox then says "Notifications are off. Click to allow them."; the click asks for administrator rights once, to trust the release's certificate, registers Nutch's package identity and restarts Nutch (see below for why). The identity stays through updates. If the weather says "Allow location", the click opens Windows' location settings: turn on location for desktop apps.

### From the zip

1. Download `nutch-<version>.zip` from the [latest release](https://github.com/fmgoliveira/nutch/releases/latest) and unpack it anywhere.
2. In that folder, run:

   ```powershell
   powershell -ExecutionPolicy Bypass -File install.ps1
   ```

The script copies Nutch to `%LOCALAPPDATA%\Programs\nutch`, lists it in Settings > Apps and the Start menu, starts it with Windows and starts it now. Run it again to update.

It asks for administrator rights once, for one thing: trusting the release's certificate (`nutch.cer`) in the machine's *Trusted People* store. Windows needs that to register the small "sparse package" that gives Nutch a package identity, which is what lets it read your notifications. Each release is signed with a fresh self-signed certificate whose private key is deleted right after signing, so it cannot sign anything else. Pass `-NoAutostart` to leave "start with Windows" alone.

### Uninstall

Remove Nutch in Settings > Apps. It also takes Nutch's hooks out of Claude Code's settings and, if you allowed notifications, offers to stop trusting the certificate (one administrator prompt). Your config is kept.

## Configure

The config lives in `%USERPROFILE%\.config\nutch\config.yaml` and is created with the defaults on first run. Edit it by hand or open the settings app (right-click the island, or run `nutch-settings.exe`). Changes apply as soon as the file is saved, and a JSON schema is written next to it so editors can complete and check keys.

```yaml
appearance:
  theme: glass            # glass | milky | graphite | oled | hyperglass
  shape: pill             # pill | notch
  offset_top: 5           # px below the top edge
behavior:
  open_on: hover          # hover | click
  hover_delay: 250ms
  stash_hotkey: "Win+Alt+N"
  app_rules:
    - { exe: "eldenring.exe", mode: strip }   # strip | hide | normal
monitors:
  primary: full
  "*": lite
profiles:
  full:
    compact:
      left: [workspaces, media]
      center: [clock]
      right: [claude, wifi, bluetooth, language, battery, notifications_badge, updates_badge]
    views: [home, system, controls, inbox]
widgets:
  weather: { units: metric, location: auto }   # or { lat, lon, name }
```

The full annotated file is [`docs/examples/config.yaml`](docs/examples/config.yaml), and every key is described in [`docs/CONFIG.md`](docs/CONFIG.md). Script widgets and the hook endpoint are in [`docs/SCRIPTS.md`](docs/SCRIPTS.md).

Default shortcuts: hover or click opens, `Win+Alt+Space` opens from the keyboard, `Esc` closes, `Win+Alt+N` stashes, and holding `Alt` over the island makes it see-through.

## Build from source

You need the Rust toolchain pinned in `rust-toolchain.toml` (rustup installs it on first build) and the Visual Studio 2022 Build Tools with the "Desktop development with C++" workload.

```powershell
git clone https://github.com/fmgoliveira/nutch
cd nutch
cargo build --release
cargo run -p nutch -- --config docs/examples/config.yaml
```

Build the whole workspace, not just the `nutch` crate: `nutch.exe` needs `nutch_trayhook.dll` beside it. `cargo run -p nutch-settings` starts the settings app and `cargo test --workspace` runs the tests.

A local build has no package identity, so the Inbox stays empty. `tools/dev-cert.ps1` creates a development certificate, trusts it (one administrator prompt) and registers the sparse package for your build. `tools/release.ps1` turns a release build into the same zip and installer the releases use (the installer when [Inno Setup 6](https://jrsoftware.org/isinfo.php) is installed).

## How it works

Nutch is a single Win32 process. The island is a tree of `Windows.UI.Composition` visuals with a live acrylic backdrop; text and icons are drawn with Direct2D and DirectWrite only when they change. Each data source (media, audio, Wi-Fi, Bluetooth, power, notifications and so on) listens to Windows events rather than polling, and anything that does need sampling, like CPU graphs, runs only while it is on screen. Resource budgets are part of the definition of done: under 25 MB private memory and under 0.1% CPU when idle.

More in [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md), the design system in [`docs/DESIGN.md`](docs/DESIGN.md), and the reasoning behind each choice in [`docs/DECISIONS.md`](docs/DECISIONS.md). [`docs/blueprint.html`](docs/blueprint.html) is an animated preview you can open in a browser.

## Known limits

- Do not disturb, default audio device switching and tray hosting rely on undocumented Windows interfaces. A Windows update can break them; they then switch off quietly and say why in the log (`%LOCALAPPDATA%\nutch\logs\nutch.log`).
- Tray icons are hosted by a small hook DLL loaded into Explorer. Set `widgets.tray.hook: false` to open Windows' own overflow instead.
- Wi-Fi lists need location access to be allowed in Windows privacy settings.

## Contributing

Bug reports, ideas and pull requests are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md) first, and [SECURITY.md](SECURITY.md) for reporting vulnerabilities.

## License

Nutch is released under the [MIT license](LICENSE).
