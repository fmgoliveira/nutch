# Configuration

- Path: `%USERPROFILE%\.config\nutch\config.yaml` (D23). Override: `--config <path>` or `NUTCH_CONFIG`.
- Missing file: write `docs/examples/config.yaml` there on first run.
- Format: YAML, parsed with `serde_yaml_ng` into the types in `nutch-core::config`. A key or value that cannot be used is an error with line/column, shown as an activity ("Config error: line 12 …") and logged; while Nutch runs, the last valid config stays active. At the start there is none, so each setting that cannot be used is left out, which gives it its default, the rest is kept, and the popup and the log say what was ignored. Text that is not YAML at all means the defaults. The file itself is not changed.
- The settings app changes nothing in a file with mistakes. It offers to remove the settings it cannot use, after a copy to `config.yaml.bak`; a file that is not YAML has to be put right by hand.
- Schema: `nutch --print-schema > config.schema.json` (schemars). The example file starts with `# yaml-language-server: $schema=./config.schema.json`; the island writes the schema next to the config on start.
- Hot reload: `notify` watcher on the file's directory, 200 ms debounce, reload only when the parsed value changed. The settings app writes atomically (temp file + rename).
- Every key has a default. A config containing only `{}` is valid. The built-in `full` and `lite` profiles stay available beside the ones in the file.
- `appearance.tokens` takes dotted keys of `docs/design/tokens.yaml`; an unknown key is an error.
- Durations accept `250ms`, `2.5s`, `10m`, `4h`.

## Monitor profiles

Each monitor takes the profile named for its device (`\.\DISPLAY2`), else `primary` if it is the primary monitor, else `*`. Names that no widget or view answers to are ignored. Saving the file re-lays every island.

Compact widget names: `workspaces`, `media`, `active_window`, `clock`, `wifi`, `bluetooth`, `language`, `battery`, the optional `phone_battery` and `phone_badge` (see Phone), and the optional stat rings `cpu` and `ram` (the widget's icon and a ring). CPU and memory are sampled every `widgets.stats.cpu_interval` and `ram_interval` while the System view is open or a ring is on screen. With a System view in some profile they, and the network, are otherwise sampled every 5 s so the sparklines are already full; nothing is redrawn meanwhile. Sparklines keep the last `widgets.stats.history` samples. The System view's GPU tiles are read every `widgets.stats.gpu_interval`, only while that view is open. Their order is `widgets.stats.gpus`, a list of parts of adapter names (such as `[RTX, 6700]`, case ignored): an adapter whose name holds an earlier entry comes first, and adapters that match none come after them in vendor order. With the list empty (the default), that vendor order is all: the Intel adapter first, then the NVIDIA one, then any other. The network tile reads every `widgets.traffic.interval` while open, and the disk tile (`widgets.stats.disk_volumes`, every 60 s; an empty list leaves the tile out).

The `call`, `phone`, `shelf` and `claude` views come on their own while there is a call, a linked phone, a parked file or a session, and `timer` unless `widgets.timer.enabled` is off, whether or not a profile lists them; listing one places it, and `hidden_views: [call, timer, phone, shelf, claude]` in a profile leaves it out there. The settings app's Layout page does both. On the closed island, `widgets.hidden` takes `shelf` (the glyph), `call` (the call's timer), `timer` (the time left), `privacy` (the dots) and `claude` (the ring).

## Weather

The Home view's right tile. With `widgets.weather.location: auto` Windows is asked for a coarse position, at most once per refresh and never more than every 10 minutes (D15); `{ lat, lon, name }` asks for none. Without a position the last known one is used, and with none the tile offers to open settings. The position, its name (D25) and the last forecast are cached in `%LOCALAPPDATA%\nutch\cache`. The forecast is fetched every `interval` (at least 1 minute) while the session is on, and 60 s after a failure.

## Controls view

`widgets.controls` lists, in order, what the Controls view shows; unknown names are ignored and whatever the machine does not have is left out.

- `toggles`: `wifi`, `bluetooth`, `dnd` (Do not disturb), `mic_mute` and `caffeine`. Each is a card with a round button, lit with the accent while on, and a click on the button switches it. A click elsewhere on the Wi-Fi or Bluetooth card grows it over the view (the grown header has the switch and a button to Windows settings); DND and mic mute have nothing to open, so their whole card switches; `caffeine` keeps the PC from going to sleep while on (see below); a right click on the DND card flips it between full and "Nutch only" (see the Inbox). While the connection is wired, an Ethernet card stands between Wi-Fi and Bluetooth (with `wifi` listed); there is nothing to switch, so a click anywhere grows it (network name, IP address and link speed, with a button to Windows' Ethernet settings), and a right or middle click opens those settings. A right click switches a radio, or opens the Windows settings of the others; a middle click opens settings.
- `caffeine_screen`: with Caffeine on, the screen stays on too (`true`), or only the PC stays awake. Caffeine is remembered: if it was on, it comes back on when Nutch next starts (kept in `%LOCALAPPDATA%\nutch\caffeine`, not in this file). It changes no power plan and holds only while Nutch runs. Sleeping from the power button, the lid or the Start menu still works, and a laptop with Modern Standby on battery may sleep anyway once its screen is off.
- `sliders`: `volume`, `brightness` and `mic`. Dragging, clicking or the wheel (steps of 2) sets them; the chevron of volume and mic grows the device list, and a click makes one the default.
- `app_volumes`: under the output devices, the volume of each app that plays or has played, with its icon as the mute button. Followed only while that list is open.
- `brightness_monitor`: which monitors the brightness slider moves: `island` (the one its island is on) or `all`. External monitors need DDC/CI, which some have switched off in their own menu and many docks and adapters block; without it there is no slider. They are read when Controls opens, so a change made with the monitor's buttons shows the next time.
- `power`: `lock`, `sleep`, `restart` and `shutdown`. Restart and shutdown need a second click within 3 s.

**Wi-Fi** lists the networks in range: click one to join (a new secured network asks for the password in place; Enter sends, Esc gives up, Ctrl+V pastes), the cross disconnects, and the bin forgets a saved one (twice within 3 s). Company (802.1X) networks open Windows settings. Windows lists networks only with location access.

**Bluetooth** lists paired devices and, while open, what is nearby. A click pairs a nearby device, answering its PIN questions in place. Audio devices can be connected; others connect when they are switched on. The cross disconnects, the bin removes (twice within 3 s).

While a line is typed, a window of Nutch's own off the screen has the keyboard, and the island stays open.

Below them are the keyboard layouts (only with more than one), the battery and its percent and the Windows power mode.

Do not disturb and changing the default audio device use undocumented Windows interfaces, so a Windows update can break them; they then do nothing and say why in the log.

## Notifications

The Inbox view lists Windows' notification center as cards grouped by app, newest first, with the pictures the toasts keep on this PC (web pictures are not fetched). A click brings the app up; the cross on a card, or a middle click, removes that notification, and "Clear all" removes all. The bell switches Do not disturb. The wheel scrolls a long list and changes view at its ends. The `notifications_badge` compact widget is a bell with a dot, shown while something arrived since the Inbox was last on screen; clicking it opens the Inbox.

New notifications also pop up (`activities.notification`), except while an Inbox is open, and except while Do not disturb is on in its full flavour. With `behavior.dnd_popups` (or a right click on the bell or the DND card, remembered in `%LOCALAPPDATA%\nutch\dnd_popups` until that setting changes) Do not disturb is "Nutch only": Windows' banners are held back, the notifications still reach the Inbox, and Nutch pops them up as usual. The bell and the DND card show the flavour: the bell icon lit for Nutch only, the quiet icon lit for full. Windows' own banners are not otherwise touched.

Windows must allow access to notifications (Settings > Privacy & security > Notifications). `tools/dev-cert.ps1` gives a local build the package identity of D22. Windows hands the list over slowly, about 70 ms for each notification it holds, so popups trail Windows' banner by a few seconds when the notification center is full.

## Updates

`widgets.updates` has a block for Nutch itself and one per source.

`widgets.updates.nutch` (D57) asks GitHub for the latest release, once per `interval` (at least 1h, 24h by default) and not in between; the answer is kept across restarts. A release candidate is also told of later candidates; a finished version never is. `enabled: false` never asks. With `auto_install`, a new version is downloaded, checked against the SHA-256 GitHub publishes for it, and installed while nobody is there: the session is locked or nothing was touched for 5 minutes, with no call, fullscreen app, running timer or focus session, file transfer, or files on a shelf that is not kept. Nutch then restarts and says so in a popup. Without it, the Inbox shows the version and its button installs it. An update that did not work is not tried again by itself; the button still does. Only a Nutch installed with the setup program is replaced; for any other copy the button opens the download page.

The sources each have `interval` (at least 5m) and `exclude`:

- `winget`: `winget upgrade --include-unknown`; `exclude` takes ids or names.
- `scoop`: `scoop update` (refreshes the buckets, upgrades nothing) and `scoop status`; held apps are left out; `exclude` takes names.
- `windows_update`: the Windows Update agent's search for software not installed; `exclude` takes parts of titles.

A source whose command is missing stays silent. Checks run only while a profile has the Inbox view or `updates_badge`, wait while the session is locked or the screen off, and no process lives between them; the answers are cached, so a restart does not ask again early. A source is also asked again as soon as its "Update all" has run, and when the Inbox opens on updates found more than a minute ago, so that what was installed some other way goes too.

winget offers some upgrades it then refuses (another install technology, or none that applies to this system). When "Update all" meets one, it is noted in `%LOCALAPPDATA%\nutch\cache\updates_refused.txt` and no longer counted until a newer version is offered. To silence a package without trying it, add its id or name to `widgets.updates.winget.exclude` (settings: Widgets, "winget skips").

The Inbox lists the sources that have updates. "Update all" opens a terminal that stays open and upgrades the listed packages by name (so exclusions hold); for Windows Update it opens its Settings page. `updates_badge` shows while anything is pending, and once a day a popup (`activities.updates.available`) sums them up, 90 s after the first source answers.

## Tray

The tray is a card of the Controls view that grows into a grid; a `tray` view in the same profile is left out. A profile without Controls can still list it as a view of its own.

With `widgets.tray.hook` on (the default) and a profile that lists the Controls or Tray view, `nutch_trayhook.dll` (next to `nutch.exe`) is loaded into Explorer and copies the notification icons to Nutch (D33, `research/tray.md`). Left, double, right and middle clicks go to the application, and the island stays open beside what it puts up until you click elsewhere, press Esc, or come back to the island and leave it. Icons hidden by their application are left out, and a few applications only appear after they restart. Windows removes the hook when Nutch exits.

With it off, the view is one button that opens Windows' own overflow (Win+B, then Enter).

Security software may object to a library loaded into Explorer. If it does, turn the switch off; do not work around it.

## Apps

The `apps` view lists the open app windows, as the taskbar would, so that windows the window manager leaves untiled, or many windows across workspaces and monitors, are not lost track of. It is off unless a profile lists it (settings: Layout), and nothing is tracked while it is not on screen (D42).

Every island lists every window. Its own monitor's windows are split by komorebi workspace, each other monitor has one row ("Monitor 2", by the number Windows gives the display), and windows komorebi does not tile have a row of their own. Without komorebi (GlazeWM or no window manager) this monitor's windows are one "This monitor" row. The window in front is highlighted and minimized windows are dimmed; what does not fit scrolls.

A click brings the window up (restoring it if minimized; komorebi switches to its workspace), a middle click asks it to close and a right click opens a menu to minimize or close it.

| Key (`widgets.apps.`) | Default | |
|---|---|---|
| `group_by_workspace` | `true` | This monitor's windows by komorebi workspace; off, one "This monitor" row |
| `other_monitors` | `true` | A row for each other monitor; off, only this monitor's windows |
| `untiled_row` | `true` | Untiled windows in a row of their own; off, they sit with their monitor (over the workspace shown there). Only with komorebi |
| `show_minimized` | `true` | List minimized windows |
| `middle_click_closes` | `true` | A middle click closes the window |
| `right_click_menu` | `true` | A right click opens the Minimize / Close menu; off, the island's own menu |

Settings: Widgets, "Apps view".

## Claude usage

The `claude` widget is a ring of the 5-hour or 7-day usage (`widgets.claude.ring`); right-click switches, middle-click fetches now, and a dot marks figures that are stale because Claude Code's token has expired and could not be renewed. Nutch reads the token from `%CLAUDE_CONFIG_DIR%` or `~/.claude/.credentials.json`, never logs it, and sends it only to Anthropic. When the token is 30 s past expiry and Claude Code has not renewed it, Nutch renews it the way Claude Code does and writes the new tokens back into that file (only if the file did not change meanwhile); if Anthropic refuses the renewal, the dot stays until you sign in to Claude Code again. It asks every `interval`, unless the cached answer is younger than `cache_ttl`; when the service answers "too many requests" it waits `cache_ttl`, then twice as long each time, up to 15 minutes (a middle-click still asks). A limit whose reset time has passed reads 0 % until the next answer. Without a credentials file the widget and its System view tile are absent. The `claude.threshold` popup fires when the 5-hour, 7-day or a per-model limit goes up past a level of `activities.claude.threshold.at`, or of `widgets.claude.thresholds` when `at` is not set.

With `forecast`, the System view's tile and the Claude view say when a limit will run out at the pace so far, if that is before it starts over.

## Script widgets and hooks

`scripts:` is a list of `{ id, command, mode, interval, render, slot, view }`; only `id` is required (`mode` defaults to `interval`, `interval` to 30s, `render` to `text`). `hooks: { enabled, port }` opens the local endpoint. The protocol is in [`SCRIPTS.md`](SCRIPTS.md).

## Claude Code sessions

With `hooks.enabled` and `widgets.claude.sessions.enabled`, what Claude Code's hooks post to `/claude` ([`SCRIPTS.md`](SCRIPTS.md)) is shown: the `claude` ring sweeps while a session works and carries a dot while one needs you, the `claude.needs_you` and `claude.done` popups come out, and the `claude` view lists up to `max_rows` (1 to 4) sessions, those that need you first, then those at work, then the idle ones, the latest prompted first, with the minutes since the last prompt, over the 5 h and 7 d usage. A click on a row brings up the terminal or editor it runs in, where one can be found. A session silent for `stale_after` (at least 1m) leaves. The view exists only while a session is known; a profile that does not list it in `views` gets it after the others. "Connect Claude Code" in the settings app (Widgets) adds the hooks.

## Calls

With `widgets.call.enabled`, a call is on while a program of `apps` (itself or the first of its parents that is listed), and not of `ignore`, uses a microphone for `start_after`; it ends `end_after` after the last such use stops. During a call the closed island shows the microphone and the timer (`show_timer`) next to the clock, in the `slot` the chip joins (`center` by default, after the clock; `left` or `right` on the side nearest the centre; a profile that lists `call` places it itself), a click on it mutes, and so does `mute_hotkey`, which Nutch holds only during a call (`hotkey_scope: call`) or all the time (`always`; without a call it mutes the default microphone). Mute is the system mute of the microphones the call uses; the stroke of the island turns red meanwhile. When the call ends, Nutch unmutes what it muted itself. The `call` view (first while a call is on, also in a profile that does not list it) has a mute tile, and the default output and input with their volumes and the devices to switch to; where Windows cannot be asked to switch, a click opens Sound settings. Popups: `call.started`, `call.ended` (the length), and mute changes as `audio.mic_mute`.

## Privacy dots

A dot on the closed island while an app uses the camera (green) or the microphone (amber), switched by `widgets.privacy.camera` and `microphone`; with both off nothing is watched. They join the `slot` (`right` by default, on the side nearest the centre; `left` or `center`), unless a profile that lists `privacy` places them (drag them on the settings app's Layout page), and `widgets.hidden: [privacy]` leaves the dots off but keeps the popup. Resting the pointer on the dots says what each means and which apps are behind it (a left click does so at once); a middle click opens Windows' privacy page for the device.

The microphone of the call that is on has no dot, since the call timer stands for it; its camera has one, and so does any other app that listens meanwhile. `privacy.started` pops up the app's name when it takes a device, except a call app's microphone (`call.started` says that) and one that had the device less than 10 s ago. `ignore` lists the apps that are not shown, such as a noise filter that always holds the microphone: each by its name as the dots show it (`NVIDIA Container`) or by its executable (`nvcontainer.exe`), case ignored.

A program counts for the camera while it gets pictures, not while it only has it open, and for the microphone while it records from any input device. Exclusive low-level drivers (ASIO) do not go through Windows and are not seen.

## Timer and focus

`widgets.timer.enabled: false` removes the Timer view and the time beside the clock. `presets` (at most four), `focus` and `break` are lengths from `1s` to `24h`. Minutes and seconds (and hours, from one up) are set apart: with the arrows or the wheel (a minute, or five seconds, a step), or by clicking the number and typing it. Tab goes to the next part, Enter starts and Esc gives up. On the closed island, a click on the time left opens the view and a middle click pauses. It stands in the centre slot, after the clock; a profile that lists `timer` places it, and `widgets.hidden: [timer]` (or dragging Timer off the island on the Layout page) leaves the time to the view alone.

With `focus_dnd`, a focus session turns Do not disturb on in full and puts it back afterwards, unless you changed it meanwhile. At its end, a click on the popup (`timer.done`) starts the break. `sound` plays Windows' notification sound at the end. A timer goes on through sleep and restarts.

## Login codes

A notification from Windows or the linked phone that holds a one-time code comes as a popup with the code in place of its toast. A click copies it, out of the clipboard history and of the phone's clipboard. `activities: { login.code: { enabled: false } }`, or Login codes switched off on the settings app's Activities page, brings the toast back. Do not disturb holds it as any notification. Android 15 and later may hide codes from KDE Connect ("Sensitive notification content hidden").

## Screenshots

A picture that comes into the Screenshots folder (Win+Shift+S, Win+Print Screen) pops up: drag it out as a copy, or click to put it on the shelf. It needs Snipping Tool's "Automatically save original screenshots", on by default in Windows 11. `widgets.screenshots.folder` watches another folder, which must exist when Nutch starts.

The popups of codes, screenshots and timers stay while the pointer is on them; a right or middle click closes them.

## File shelf

A file drag within `widgets.shelf.radius` (0 to 100 px; 0 is only over the island) turns the island into a drop prompt; dropping parks the files. Real files are only referred to. Virtual ones (an image out of a browser, a mail attachment) are copied to `%LOCALAPPDATA%\nutch\shelf\`, at most `max_saved_mb` in all, and deleted when they leave. The shelf holds `max_items` (1 to 200); past that the oldest leave. With `persist` it is saved to `shelf.json` beside it. While it holds files, the right of the closed island shows a glyph with the count (place it with the `shelf` widget, or list it in `widgets.hidden`), and the `shelf` view exists (also in a profile that does not list it). Dragging the glyph drags every file, dragging a tile that file; `remove_on_drag_out` says whether it then leaves: `moved` (default), `always` or `never`.

```yaml
widgets:
  shelf: { radius: 60, persist: true, remove_on_drag_out: moved, max_items: 50, max_saved_mb: 1024 }   # radius 0 = only over the island
  claude:
    sessions: { enabled: true, max_rows: 4, stale_after: 30m }
  call:
    enabled: true
    apps: [ms-teams.exe, Teams.exe, Discord.exe, WhatsApp.exe, WhatsApp.Root.exe, chrome.exe, msedge.exe, firefox.exe]
    ignore: []
    start_after: 3s
    end_after: 2s
    mute_hotkey: "Ctrl+Alt+M"
    hotkey_scope: call      # call | always
    show_timer: true
    slot: center            # left | center | right: where the chip sits in the closed island
activities:
  shelf.added:      { enabled: true, duration: 1.5s, priority: 2 }
  claude.needs_you: { enabled: true, duration: 6s, priority: 4 }   # also comes out of the stash
  claude.done:      { enabled: true, duration: 2.5s, priority: 2 }
  call.started:     { enabled: true, duration: 2s, priority: 3 }
  call.ended:       { enabled: true, duration: 3s, priority: 2 }
```

The `shelf`, `claude` and `call` views exist only while the shelf holds files, a Claude Code session is known, or a call is on; a profile lists them in `views` to place them.

## Phone

Nutch links with an Android phone or an iPhone through the free KDE Connect app on it (D47). "Link" on the settings app's Phone page lets phones on the same network in for five minutes, or until the page is left. Pick the phone there, or the PC on the phone; both sides then show the same 8-character code. The page also unlinks a phone. From then on the phone links by itself whenever it is in reach. The keys and the pairings are in `%LOCALAPPDATA%\nutch`. Windows may ask once to let Nutch through the firewall (UDP 1716, TCP 1716 to 1764); allow it on private networks. The KDE Connect program for Windows answers on the same port, so close it.

With no phone linked nothing of this runs. With one, `widgets.phone` says what comes over:

- `notifications`: in the Inbox beside Windows' own, and as `phone.notification` popups, which Do not disturb holds back. A click opens one in the Phone view, with its buttons and, where the app takes one, a reply. Dismissing one here dismisses it there.
- `hide_duplicates` (on by default): a message that both the PC and the phone tell of, such as with WhatsApp open on both, is listed once, as the PC's, and pops up once. It takes the same app, chat and text within 2 minutes, or texts that differ a little (formatting signs, how the sender is named) when both arrive within 10 seconds; a count the phone puts after the chat's name does not matter. The phone's copy comes back if the PC's goes away without being dismissed in Nutch. Anything less sure stays double: a shortened text, WhatsApp Web in a browser, or a PC that gets its messages late. The Phone view still lists everything, and nothing is dismissed on the phone.
- `clipboard`: copied text goes over both ways. What a password manager marks as private does not. Newer Androids do not let an app read the clipboard in the background, so from the phone it takes a tap after copying: KDE Connect's "Send clipboard" tile in the quick settings, or sharing the text to KDE Connect.
- `files`: dropped on the island with the key of `drag.phone` held, or picked in the Phone view, they go to the phone; those from the phone go to `downloads` and onto the shelf. `drag.shelf` is the key for the shelf. The prompt says which it will be; with the phone out of reach, and for folders, it is the shelf.
- `music`: what the phone plays, with its buttons.
- `texts`: the last SMS and MMS conversations, read and answered in the Phone view, and asked for only while it is open. Android only.
- `calls`: `phone.call` says who calls, and the Phone view can silence the ringing.
- `iphone` (off by default, experimental): the KDE Connect app for iPhone cannot pass on notifications, so these come over Bluetooth instead, from an iPhone paired in Windows' own Bluetooth settings with "Share System Notifications" on for the PC. They can be read and dismissed but not replied to. A call can be declined, or answered, and is then on the iPhone. It needs `notifications` on, and no app on the phone.

`phone.low` warns at the levels of `at`. "Join hotspot" looks for the Wi-Fi network named `hotspot`, or else named like the phone, and joins it; the hotspot has to be on, and the first time Windows asks for its password. The closed island can show `phone_battery` (the level) and `phone_badge` (how many notifications); neither is in a built-in profile.

## App rules

While a listed executable is in front: `hide` hides the island on that monitor; `normal` keeps it even when the app is fullscreen; `strip` shrinks it to a 4 px pill (`size.strip`) with only a line in the accent color, which follows the playing media's progress, and keeps it even when the app is fullscreen. The strip lets the mouse through: hovering and clicking do not open it, only a push against the top edge for `behavior.reveal_delay` (needs `edge_reveal`) or the open hotkey. Popups still come out and it goes back to the strip after them.

## Top-level keys

```yaml
appearance:
  theme: glass           # glass | milky | graphite | oled | hyperglass (themes in docs/design/tokens.yaml; oled = pure black, no edges, D43; hyperglass = calm dark glass, vivid colors, a thin lit edge, D48)
  shape: pill            # pill | notch                      (D17)
  offset_top: 5          # 0..32 for pill; ignored for notch (D6)
  spacing: 12            # 0..32, space between the items of the closed island
  surface: auto          # auto | acrylic | solid   (auto = acrylic unless battery saver or transparency is off)
  shadow: true           # the drop shadow under the island and its menus; a color.glass.shadow.opacity token wins (D43)
  accent: system         # system | "#RRGGBB"
  media_tint: true       # tint accent from album art while playing
  tint_amount: 0.22      # 0..0.6, how strongly the album color washes the glass
  media_tint_accent: true  # the accent follows the album color too while playing (D31, T51)
  motion_scale: 1.0      # 0.5..2.0 multiplies spring response and durations
  reduced_motion: auto   # auto | on | off
  tokens: {}             # optional overrides of docs/design/tokens.yaml keys, e.g. { color.glass.tint_opacity: 0.5 }

behavior:
  open_on: hover         # hover | click   (click still works when hover)
  hover_delay: 250ms
  collapse_delay: 400ms
  keep_open_on_shrink: true   # stay open when the island gets shorter under a still pointer; a move or click below it lets go
  dnd_popups: false      # Do not disturb: false = full (no popups), true = "Nutch only" (Windows banners off, popups still expand the island)
  open_hotkey: "Win+Alt+Space"
  ghost:
    enabled: true
    modifier: alt        # alt | ctrl | shift   (D18)
  drag_through: true
  stash_hotkey: "Win+Alt+N"
  hide_in_fullscreen: true
  edge_reveal: true      # pointer at top edge reveals a stashed/hidden island as Peek
  reveal_delay: 450ms    # push against the top edge this long to pull out a stashed island
  app_rules:             # per-app behavior while that exe is foreground
    - exe: "eldenring.exe"
      mode: strip        # strip | hide | normal
  scroll:
    compact: workspaces  # workspaces | none
    expanded: pages      # pages | none
    invert: true         # wheel towards you goes to the next page or workspace

monitors:
  primary: full          # profile name
  "*": lite              # every other monitor
  # "\\\\.\\DISPLAY2": full   # by device name, optional

profiles:
  full:
    compact:
      left: [workspaces, media]
      center: [clock]
      right: [claude, wifi, bluetooth, language, battery, notifications_badge, updates_badge]
    views: [home, system, controls, inbox]
  lite:
    compact:
      left: [workspaces, media]
      center: [clock]
      right: [claude, wifi, bluetooth, language, battery]
    views: [home, controls]

activities:            # per activity kind: enabled, duration, priority
  media.track_changed: { enabled: true, duration: 2.5s, priority: 2 }
  audio.volume:        { enabled: true, duration: 1.2s, priority: 3 }
  audio.mic_mute:      { enabled: true, duration: 1.2s, priority: 3 }
  display.brightness:  { enabled: true, duration: 1.2s, priority: 3 }
  bluetooth.connected: { enabled: true, duration: 2.5s, priority: 2 }
  power.plugged:       { enabled: true, duration: 2.0s, priority: 2 }
  power.low:           { enabled: true, duration: 4.0s, priority: 5, at: [20, 10] }
  claude.threshold:    { enabled: true, duration: 3.0s, priority: 4, at: [80, 95] }
  notification:        { enabled: true, duration: 4.0s, priority: 4 }
  login.code:          { enabled: true, duration: 10s, priority: 4 }    # a one-time code in a notification; a click copies it
  screenshot.taken:    { enabled: true, duration: 6s, priority: 4 }
  timer.done:          { enabled: true, duration: 10s, priority: 5 }
  phone.notification:  { enabled: true, duration: 4.0s, priority: 4 }   # what the linked phone shows
  phone.low:           { enabled: true, duration: 4.0s, priority: 5, at: [20] }
  phone.call:          { enabled: true, duration: 10s, priority: 5 }
  phone.info:          { enabled: true, duration: 3.0s, priority: 2 }   # pairing, files, shared text and links
  updates.available:   { enabled: true, duration: 4.0s, priority: 1 }
  language.changed:    { enabled: true, duration: 1.2s, priority: 1 }
  keyboard.lock_keys:  { enabled: true, duration: 2.0s, priority: 3 }
  privacy.started:     { enabled: true, duration: 2s, priority: 3 }   # an app takes the camera or the microphone
  # Window manager popups follow the workspaces widget or the compact wheel.
  # With neither in use, set `enabled: true` on the ones wanted.
  workspace.changed:   { enabled: false }   # a monitor shows another workspace
  wyndow.binding_mode: { enabled: true, duration: 1.2s, priority: 3 }
  wyndow.paused:       { enabled: true, duration: 1.2s, priority: 3 }
  wyndow.tiling_direction: { enabled: true, duration: 1.2s, priority: 3 }   # where the next window goes
  wyndow.layout:       { enabled: true, duration: 1.2s, priority: 3 }   # a workspace goes scrolling or back
  wyndow.scratchpad:   { enabled: false }
  wyndow.config:       { enabled: true, duration: 4.0s, priority: 4 }   # rejected, or with warnings
  script:              { enabled: true, duration: 2.5s, priority: 2 }   # script widgets and hooks

widgets:               # per-widget options; each widget issue defines its block
  media: { pause_others: true }   # pause the other players when one starts
  clock: { format: "%H:%M", alt_format: "%A, %d %B %Y %H:%M:%S" }
  workspaces:
    wm: auto                      # auto | wyndow | glazewm | komorebi
    hide_if_offline: true
    wheel_monitor: focused        # Komorebi: focused | island (Wyndow and GlazeWM always use the island's monitor)
    wrap: true                    # the wheel goes on from the last workspace to the first
    show: dots                    # dots | names (unnamed workspaces go by their number, from 1)
    hide_empty_workspaces: false  # the displayed and focused ones stay
    mark_occupied: false          # workspaces with windows drawn brighter than empty ones
  claude: { interval: 60s, cache_ttl: 120s, ring: five_hour, thresholds: [80, 95], forecast: true }
  weather: { units: metric, interval: 10m, location: auto }  # auto | { lat, lon, name }
  stats: { cpu_interval: 2s, ram_interval: 5s, gpu_interval: 2s, history: 60, disk_volumes: [C, D, E, F], gpus: [] }
  traffic: { interval: 1s }
  updates: { nutch: { enabled: true, interval: 24h, auto_install: true }, winget: { interval: 4h, exclude: [Microsoft.Edge] }, scoop: { interval: 4h }, windows_update: { interval: 24h } }
  bluetooth: { aliases: { "DOQAUS LIFE 4": headphones, "Buds": headphones }, only_connected: true }
  privacy: { camera: true, microphone: true, ignore: [], slot: right }   # dots while an app uses either; slot: left | center | right
  hidden: []                     # widgets left off the closed island, e.g. [wifi]
  battery: { style: ring, green: true }   # ring | percent; green above the low thresholds
  language:
    always_show: false   # show the code on the first layout too
    auto_labels: true    # short keyboard names where two layouts share a country code
    # Keyboard name, as Windows has it, to its label. Without one, a layout
    # shows its country code, or with auto_labels a short form of its keyboard's
    # name where two layouts share a code (English (UK) with UK and US-International keyboards
    # show UK and INTL). The log line "keyboard layout: ..." gives the name.
    labels: {}           # e.g. { "United States-International": "INTL" }
  controls:
    toggles: [wifi, bluetooth, dnd, mic_mute, caffeine]
    sliders: [volume, brightness, mic]
    power: [lock, sleep, restart, shutdown]
    app_volumes: true             # the volume of each app under the output devices
    caffeine_screen: true         # Caffeine keeps the screen on too
    brightness_monitor: island    # island | all, the monitors the slider moves
  screenshots: { enabled: true, folder: "" }   # a popup to drag a new screenshot from; empty = Windows' Screenshots folder
  timer:                          # the Timer view and focus mode
    enabled: true
    presets: [5m, 10m, 25m]       # at most four
    focus: 25m
    break: 5m
    focus_dnd: true               # Do not disturb during a focus session
    sound: true                   # at the end
  phone:                         # the linked phone, see "Phone"
    enabled: true                # nothing runs until a phone is linked
    name: ""                     # this PC on the phone; empty = the computer's name
    notifications: true
    hide_duplicates: true        # a message that Windows shows too is listed once
    clipboard: true
    files: true
    music: true
    texts: true
    calls: true
    iphone: false                # an iPhone's notifications over Bluetooth, experimental
    downloads: ""                # where files from the phone go; empty = Downloads
    hotspot: ""                  # Wi-Fi name of the phone's hotspot; empty = the phone's name
    drag: { shelf: none, phone: ctrl }   # the key held while dropping files: none | ctrl | shift, not the same twice
  tray: { hook: true }           # false: the Tray view opens Windows' own overflow
  apps: { group_by_workspace: true, other_monitors: true, untiled_row: true, show_minimized: true, middle_click_closes: true, right_click_menu: true }

scripts: []            # script widgets, see docs/SCRIPTS.md
hooks: { enabled: false, port: 18923 }   # local hook endpoint, loopback only
```

The issue that implements a widget owns that widget's `widgets.<name>` block and must keep this file in sync.
