# Changelog

All notable changes to Nutch are listed here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and versions follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Fixed

- A message that reaches both the PC and the linked phone, such as one on WhatsApp, is listed once in the Inbox and pops up once. The switch is "Hide duplicates" on the settings app's Phone page (`widgets.phone.hide_duplicates`, on by default).

## [1.1.3] - 2027-01-01

### Added

- A "Check now" button for Nutch's own updates in Settings, and a link to it from About. The island says what it found.

### Fixed

- A menu opened from a tray icon now closes when the pointer leaves both it and the island, or when the island closes. The menu of a program running as administrator stays.
- Less memory held after the island has been open: Nutch lets go of its drawing caches when the island closes. After opening the pages once and taking a screenshot, private memory settled at 21 MB instead of 28 MB in one measurement of each.

## [1.1.2] - 2026-12-29

### Fixed

- A menu opened by right-clicking a tray icon no longer ends up behind the island.

## [1.1.1] - 2026-12-28

### Fixed

- "Nutch only" Do not disturb, picked with a right click on the bell or the card, stays after a restart. A later change of `behavior.dnd_popups` still wins.
- The island no longer stays behind Wyndow's scratchpad, or behind another focused always-on-top window that does not reach it, and opens in front of one that only reaches the opened island.

## [1.1.0] - 2026-12-28

**Not tried yet:** Caffeine coming back on after a restart, and the update from 1.0.0 to this version, have not been run on a real PC. Installing over an older version and uninstalling have not either. If one of them goes wrong, please [open an issue](https://github.com/fmgoliveira/nutch/issues). 1.0.0 and older cannot read the new `widgets.controls.caffeine_screen` setting. If your config lists `widgets.controls.toggles`, add `caffeine` to it to get the switch.

### Added

- Caffeine, a switch in Controls that keeps the PC (and, unless `widgets.controls.caffeine_screen` is off, the screen) awake until you switch it off, also across restarts.

### Fixed

- Right and left clicks on tray icons of apps that started before Nutch and take the current click behavior (Wyndow is one) now do something.

## [1.0.0] - 2026-12-26

**Not tried yet:** installing this version over an older one, its update to a newer version, and uninstalling have not been run on a real PC. If one of them goes wrong, please [open an issue](https://github.com/fmgoliveira/nutch/issues). Your settings are in `%USERPROFILE%\.config\nutch\config.yaml`; a copy of that file is worth having first, as 0.7.1 and older cannot read the new settings.

### Added

- A `hyperglass` theme: calm dark glass with vivid colors, one thin lit edge, a slight bend and flat cards (D48). Accents and the album color work as in the other themes. Buttons, sliders, switches, the calendar, popups, menus and the closed island's widgets react to the pointer: light spreads from it, pressed controls swell and spring back, and a held slider thumb becomes a clear, stretching lens. Its strength is in the `color.glass.lens`, `rim`, `touch`, `ceiling` and `gamma` tokens.
- A Timer view (`widgets.timer`, D54): a timer set to the second or from presets, and a focus mode that turns Do not disturb on for 25 minutes and offers a 5 minute break. The time left stands beside the clock. One switch removes all of it.
- The volume of each app under the output devices (`widgets.controls.app_volumes`, D49).
- The brightness slider sets external monitors too, over DDC/CI: each island its own, or all of them together (`widgets.controls.brightness_monitor`, D50).
- Claude usage says when a limit will run out, if that is before it resets (`widgets.claude.forecast`, D51).
- Login codes: a notification with a one-time code comes as a popup, and a click copies the code (activity `login.code`, D52).
- A new screenshot comes out of the island: drag it anywhere, or click to put it on the shelf (`widgets.screenshots`, D53).
- Nutch updates itself: it looks for a new version on GitHub once a day and installs it while you are away, or with a click in the Inbox (`widgets.updates.nutch`, D57). Copies that did not come from the installer are only told.

### Changed

- The settings app's Widgets page is a list that opens a page per widget or view, in place of one long page.
- One setting that cannot be used, such as one from another version, no longer costs the whole config at the start: it is ignored, a popup names it, and the rest works as set.
- Uninstalling takes Nutch's hooks out of Claude Code's settings, and the installer's uninstaller offers to stop trusting Nutch's certificate.
- The sliders of the Call view show their thumb on hover, as those of Controls do, and every slider's thumb grows in and out instead of popping up.
- Opening the Bluetooth device list no longer leaves 3 MB behind: the list is read without Windows Search's libraries.

### Fixed

- What is in the island stands still while its width settles, instead of trembling by a pixel.
- In an empty Inbox, "Click to allow them" (or "it") takes the click.
- The settings app no longer replaces a config it could not read with the defaults. Its pages are locked until the file is right; settings this version cannot use can be removed with a click, which keeps a copy as `config.yaml.bak`.
- A crash says in the log where it happened, and the island starts again if it had run for a minute.

## [0.7.1] - 2026-12-23

### Changed

- Nutch's memory no longer climbs with use: the Windows Update check, the GPU readings and the shell's app icons run in helper processes that end with their answer, and the connected Bluetooth devices are found without Windows Search's libraries.

### Fixed

- The Never list of the privacy dots (`widgets.privacy.ignore`) also takes an app's name as the dots show it, such as `NVIDIA Container`, not only its executable.

## [0.7.0] - 2026-12-23

### Added

- Phone linking, to replace Microsoft Phone Link (D47). Pair a phone that has the free KDE Connect app on the new Phone page in Settings, and it links by itself from then on:
  - its notifications in the Inbox and as popups, with replies and buttons, dismissed on both ends;
  - low battery warnings (`phone.low`, at 20% by default);
  - the clipboard, both ways;
  - files, both ways: `Ctrl` + drag onto the island sends to the phone, a plain drag still goes to the shelf, and `widgets.phone.drag` changes or swaps the keys. Received files land on the shelf;
  - a Phone view with battery, signal, music, the newest notifications, text messages to read and answer, ring, send clipboard, send files and join hotspot;
  - who is calling, with a button to silence the phone;
  - experimental: an iPhone's notifications over Bluetooth, without an app on it (`widgets.phone.iphone`, off by default). Not yet tried with a real iPhone;
  - optional closed-island icons `phone_battery` and `phone_badge` (Settings, Layout).
  Every part has its own switch, and nothing runs until a phone is paired. Calls cannot be taken on the PC: Windows refuses that to apps like Nutch.
- Privacy dots (`widgets.privacy`, D46): a green dot on the closed island while an app uses the camera and an amber one for the microphone, with a popup naming the app (`privacy.started`). Resting on the dots says what each means and which apps are behind it; during a call the call timer stands for its microphone.

## [0.6.1] - 2026-12-04

### Added

- `widgets.workspaces.mark_occupied` (also in Settings, Widgets > Workspaces): draws the workspaces that hold windows brighter than the empty ones, as dots in secondary ink or as names at full secondary ink against half for the empty ones (off by default).

## [0.6.0] - 2026-12-01

### Added

- Native [Wyndow](https://github.com/fmgoliveira/wyndow) workspaces over its named pipe: `widgets.workspaces.wm: wyndow`, and `auto` picks it before its GlazeWM stand-in.
- Popups for Wyndow, each with its own switch: binding mode, tiling direction, tree/scroll layout, pause and resume, config problems, and (off by default) scratchpads. The tiling direction and layout ones need a Wyndow newer than 0.1.0.
- `workspace.changed` now pops up when a monitor switches workspace, with any window manager (still off by default).

## [0.5.0] - 2026-11-30

### Added

- An `oled` theme: pure black, solid, without the hairline edge, so the island blends into a black screen frame (D43).
- `appearance.shadow` (also in Settings, under Look): shows or hides the island's drop shadow.
- A per-user installer, `nutch-<version>-setup.exe`, without administrator rights (D44).
- Without its package identity, the Inbox says "Notifications are off. Click to allow them."; the click registers it (one administrator prompt) and restarts Nutch.
- When Windows refuses location, the weather says "Allow location" and opens Windows' location settings.
- `behavior.dnd_popups`: Do not disturb in a "Nutch only" flavour that holds Windows' banners back but still pops notifications up in the island. A right click on the Inbox bell or the DND card flips between full and Nutch only.

### Fixed

- "Update all" with a few dozen packages opened nothing (the command line passed its 32767 character limit). The script goes to a file, and the launcher falls back from Windows Terminal to a console to `cmd start`.

## [0.4.0] - 2026-11-30

### Added

- An Apps view (`apps`) listing the open app windows as the taskbar would, so that windows the window manager leaves untiled are not lost track of. Every island lists every window: its own monitor by komorebi workspace (or in one row), one row per other monitor, untiled windows apart. A click brings a window up, a middle click closes it, a right click opens a Minimize / Close menu. Off unless a profile lists it; each part has a switch under `widgets.apps` (D42).

## [0.3.1] - 2026-11-30

### Fixed

- `behavior.keep_open_on_shrink`: scrolling on from a small view to another one (of the same height or a little taller) no longer closes the island. The held bottom edge now stays until the island grows back to it, not only until the next view.

## [0.3.0] - 2026-11-29

### Added

- `widgets.call.slot` (`left | center | right`, also in Settings): the compact slot the call chip joins.
- `widgets.language.auto_labels` and `widgets.language.labels` (see Fixed).
- `behavior.keep_open_on_shrink` (see Fixed).

### Changed

- During a call the clock stays on the closed island: the call chip sits after it instead of taking the centre slot.
- Claude usage: when Claude Code's token is 30 s past expiry and Claude Code has not renewed it, Nutch renews it the way Claude Code does and writes the new tokens back into its credentials file (only if the file did not change meanwhile), so the widget no longer goes stale while Claude Code isn't running. The stale dot now means the renewal was refused; sign in to Claude Code again.

### Fixed

- Claude usage: a limit whose reset time has passed reads 0 % until the next answer, instead of its old figure.
- The keyboard layout widget and popup tell apart layouts of one language: English (United Kingdom) with a UK and with a US-International keyboard showed "GB" for both and now show "UK" and "INTL" (`widgets.language.auto_labels`, on by default). `widgets.language.labels` sets the label of any keyboard by hand, and the log line names each layout's keyboard.
- The open island no longer closes when it gets shorter under a still pointer, as when scrolling from a tall view to a smaller one or when a notification goes: it keeps catching the pointer where its old bottom edge was until the pointer moves off (`behavior.keep_open_on_shrink`, on by default).

## [0.2.0] - 2026-11-29

### Added

- GPU temperature and fan speed for AMD and other non-NVIDIA cards, from the same kernel readings Task Manager uses. The fan shows as a percent of its top speed where the driver gives one, plain RPM otherwise.
- `widgets.stats.gpus` orders the System view's GPU tiles by parts of adapter names; unset, the order stays Intel, then NVIDIA, then the rest.
- Komorebi workspaces: the dots, click and scroll switching follow Komorebi as well as GlazeWM (`widgets.workspaces.wm: auto | glazewm | komorebi`).
- `widgets.workspaces.wheel_monitor`: with Komorebi, the wheel switches the focused monitor (the default, as Komorebi's own cycling) or the island's.
- `widgets.workspaces.wrap`: whether the wheel goes on from the last workspace to the first (on by default, as before).
- `widgets.workspaces.show: dots | names`: the workspaces as dots (the default) or by name; unnamed Komorebi workspaces go by their number.
- `widgets.workspaces.hide_empty_workspaces`: leaves out workspaces without windows, keeping the displayed and focused ones (off by default).

## [0.1.3] - 2026-11-29

### Fixed

- Scrolling the GlazeWM workspace dots stays on the island's own monitor, wrapping at its first and last workspace, instead of jumping to a workspace on another monitor.

## [0.1.2] - 2026-11-28

### Changed

- The battery on the closed island is green above the low thresholds (`widgets.battery.green`, on by default, also in Settings).

### Fixed

- The bolt in the battery ring shows whenever the laptop is plugged in, also when a charge limit holds the battery below full.

## [0.1.1] - 2026-11-28

### Fixed

- The island no longer drops behind other windows until relaunched: it takes the front back when you switch apps, after the taskbar restarts, after unlocking and when the screen wakes.
- Clicks on tray icons of Qt apps (and others that re-add their icon) reach them again, so their menus open.

## [0.1.0] - 2026-11-28

The first public version.

### Island

- One glass island per monitor, a floating pill or an attached notch, 0 to 32 px below the top edge, with springs that run in the Windows compositor.
- Opens on hover, click or `Win+Alt+Space`; the wheel or a sideways touchpad swipe changes views, and on the closed island switches GlazeWM workspaces.
- Getting out of the way: clicks beside it pass through, Alt over it makes it see-through, drags pass across it, `Win+Alt+N` stashes it, pushing the top edge pulls it out, and it hides in fullscreen apps.
- Per-app rules: hide, or shrink to a 120 × 4 px strip that shows media progress.
- Themes: glass, milky and graphite; the album colour tints the glass and the accent while music plays; reduced motion and a motion scale.
- Monitor profiles choose the widgets and views per monitor.

### Closed island and popups

- Workspaces, media with equalizer bars, clock, active window, Claude usage ring, Wi-Fi, Bluetooth, keyboard layout, battery ring, CPU and RAM rings, notification and update badges.
- Popups for volume, brightness, mic mute, Caps Lock and Num Lock, track changes, Bluetooth devices, charging, low battery, layout switches, Claude thresholds, notifications and new updates.

### Views

- **Home:** media with art, seek, shuffle, repeat and "pause the other players"; weather from Open-Meteo with automatic location and an hourly forecast; a calendar that grows from a date card.
- **System:** CPU, memory, GPUs (NVIDIA temperature through a helper process), network and disks with live history; each tile grows into full details.
- **Controls:** Wi-Fi (join, password, disconnect, forget), Bluetooth (pair with PIN, connect, remove), Ethernet details, Do not disturb, mic mute, volume, brightness and mic sliders with default device switching, the system tray, keyboard layouts, power mode and power actions.
- **Inbox:** Windows' notification centre grouped by app with pictures, Do not disturb and "Clear all"; winget, Scoop and Windows Update checks with "Update all".
- **Call:** detected calls in Teams, Discord, WhatsApp and browsers show a timer and a mute tile, with input and output pickers.
- **Shelf:** drop files on the island to park them and drag them out later.
- **Claude:** Claude Code sessions fed by its hooks, with "needs you" and "done" popups.

### Extending

- Script widgets: any executable that prints JSON.
- A loopback hook endpoint for other tools to push values and popups.

### Settings and install

- A settings app styled like the island, covering every option; the YAML config and the app reload each other live, and a JSON schema is written next to the config.
- `install.ps1` installs per user, registers the sparse package for notifications, adds Nutch to Installed apps and the Start menu, and starts it with Windows; `uninstall.ps1` removes it.
- Tray icon and right-click menu in Nutch's own glass.

[Unreleased]: https://github.com/fmgoliveira/nutch/compare/v1.1.3...HEAD
[1.1.3]: https://github.com/fmgoliveira/nutch/compare/v1.1.2...v1.1.3
[1.1.2]: https://github.com/fmgoliveira/nutch/compare/v1.1.1...v1.1.2
[1.1.1]: https://github.com/fmgoliveira/nutch/compare/v1.1.0...v1.1.1
[1.1.0]: https://github.com/fmgoliveira/nutch/compare/v1.0.0...v1.1.0
[1.0.0]: https://github.com/fmgoliveira/nutch/compare/v0.7.1...v1.0.0
[0.7.1]: https://github.com/fmgoliveira/nutch/compare/v0.7.0...v0.7.1
[0.7.0]: https://github.com/fmgoliveira/nutch/compare/v0.6.1...v0.7.0
[0.6.1]: https://github.com/fmgoliveira/nutch/compare/v0.6.0...v0.6.1
[0.6.0]: https://github.com/fmgoliveira/nutch/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/fmgoliveira/nutch/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/fmgoliveira/nutch/compare/v0.3.1...v0.4.0
[0.3.1]: https://github.com/fmgoliveira/nutch/compare/v0.3.0...v0.3.1
[0.3.0]: https://github.com/fmgoliveira/nutch/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/fmgoliveira/nutch/compare/v0.1.3...v0.2.0
[0.1.3]: https://github.com/fmgoliveira/nutch/compare/v0.1.2...v0.1.3
[0.1.2]: https://github.com/fmgoliveira/nutch/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/fmgoliveira/nutch/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/fmgoliveira/nutch/releases/tag/v0.1.0
