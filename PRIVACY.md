# Privacy policy

Nutch is a free, open-source program that runs on your PC. It has no account, no server of its own and no telemetry or analytics: **the project collects nothing about you and receives nothing from your PC.** This page says what Nutch reads on your computer, what it keeps there, and the few times it talks to other services, so that you can judge it. The source code is public, and every statement below can be checked in it.

Last updated: 2027-01-02. Changes to this page are in the git history of this file.

## What Nutch reads

Nutch reads these on your PC to show them on the island. They stay on your PC, in memory, unless a section below says otherwise.

- **Notifications.** Windows' notification centre (text, app name and pictures), once you click "Allow notifications" in the Inbox (see *Certificate and administrator rights*). Nutch can also dismiss them.
- **Calls and devices in use.** Which program is using the microphone or camera, to show a privacy dot and a call timer and to mute the microphone. No audio or video is read.
- **Clipboard and screenshots.** Nutch copies a login code from a notification to the clipboard when you click it. It watches your Screenshots folder for new pictures, to offer them to drag out. It reads the clipboard only for the phone clipboard sharing described below, and for pasting into Nutch's own text boxes.
- **Files.** Only files you drop on the island, drag from it or pick in it. The file shelf keeps the list of parked files, and copies of "virtual" files (such as a picture dragged out of a browser) in `%LOCALAPPDATA%\nutch`, up to a size you set.
- **System state.** Media that is playing, volume, brightness, Wi-Fi and Bluetooth devices and state, battery, CPU, memory, GPU, disk and network use, the open windows, the keyboard layout and the window manager's workspaces. Nutch can change Wi-Fi, Bluetooth, volume, brightness and Do not disturb when you ask it to.
- **Claude Code.** The usage limits of your Claude account, and the sessions of Claude Code (their names, folders and state), through hooks that Nutch adds to Claude Code's settings. The hooks post to Nutch on your own PC.
- **Location.** Windows' location, city level, to show the weather. It needs location access for desktop apps, which Windows asks you about.

## What Nutch keeps on your PC

- Your settings: `%USERPROFILE%\.config\nutch\config.yaml`.
- Caches, the file shelf, a timer and a few small state files: `%LOCALAPPDATA%\nutch`. The caches hold the last weather and position and the latest release found on GitHub.
- A log: `%LOCALAPPDATA%\nutch\logs`, at most 1 MB per file and four files. It holds errors and what happened, not your notifications, messages or files, and never the Claude token.
- Phone pairing: this PC's key and the certificates of the phones you paired, so that they can reconnect.
- Nutch does not write notifications, phone messages or the clipboard to disk.

**Deleting it.** Remove Nutch in Settings > Apps. That removes its program, its autostart entry and its hooks in Claude Code's settings. The config and `%LOCALAPPDATA%\nutch` stay until you delete those folders. Unpairing a phone in the settings app forgets it.

## What leaves your PC, and to whom

Nutch makes these requests and no others. None carries an identifier of you, and the project does not see any of them.

| When | To | What is sent |
|---|---|---|
| Weather (on by default, every 10 minutes unless you change it) | `api.open-meteo.com` | The latitude and longitude of your position (city level, from Windows), or of the place you set |
| Naming the position | `nominatim.openstreetmap.org` | The same coordinates and your display language |
| Choosing a city in the settings | `geocoding-api.open-meteo.com` | The text you type |
| Claude usage (only when Claude Code's credentials exist) | `api.anthropic.com`, `platform.claude.com` | Claude Code's access token, to read your usage. When it has expired, its refresh token, to get a new one, as Claude Code does |
| Looking for a new Nutch (from 1.0.0, once a day; can be turned off) | `api.github.com`, `github.com` | A request for the latest release of this project, then the installer |
| Update checks | winget, Scoop, Windows Update | Nutch runs these tools on your PC to list what is out of date. What they send is theirs |

GitHub, Open-Meteo, OpenStreetMap and Anthropic receive your IP address and the request, as any website does, and have their own privacy policies. A new installer is checked against the SHA-256 GitHub publishes for it before it runs. It is not signed by a publisher that Windows knows.

## Your phone

Nutch can link with a phone through the free KDE Connect app, only after you link one in the settings. With no phone linked nothing of this runs.

- The link is on your local network, encrypted with TLS and with keys that the two of you exchange when you pair. Nothing goes through the project or any server of ours.
- What comes over depends on the switches under `widgets.phone`: notifications, clipboard (both ways, except what a password manager marks private), files, music, texts, calls and battery.
- Nutch does not keep them, apart from files you receive, which go to your downloads folder, and the pairing keys.
- An iPhone can also send notifications over Bluetooth (off by default).

## The local hook endpoint

Off by default (`hooks.enabled`). When on, Nutch listens on `127.0.0.1` only, so only programs on your own PC can reach it. Anything that can run on your PC as you can send it values, popups and Claude Code session data; turn it off if you don't use script widgets or the Claude sessions view.

## Certificate and administrator rights

Installing and updating Nutch needs no administrator rights. Reading Windows' notifications needs a package identity, which is registered once you click "Allow notifications": that asks for administrator rights one time, to trust the certificate that signs Nutch's small identity package (`nutch.cer`, in the install folder). Each release has its own self-signed certificate, whose private key is deleted right after signing. Uninstalling offers to stop trusting it, and you can do that yourself in the *Trusted People* store. A Windows tray hook (`nutch_trayhook.dll`) is loaded into Explorer to show the tray icons, unless you set `widgets.tray.hook: false`.

## Your controls

Every feature above has a switch in the settings app or `config.yaml`. The Claude widgets, phone, weather, screenshots, privacy dots, calls, hooks and self-update can each be turned off, and Nutch works without them. With the weather off, or its location set by hand, no position is read.

## Children

Nutch is a general utility and does not collect information from anyone, children included.

## Changes and contact

If this page changes, the change is in the git history and noted in the [changelog](CHANGELOG.md) when it matters. Questions and reports: [open an issue](https://github.com/fmgoliveira/nutch/issues) or use the private reporting described in [SECURITY.md](SECURITY.md) for security problems.
