# Decisions

Status: **Decided** is final. **Pending** must not be implemented until resolved: ask in the issue.

| # | Topic | Status | Decision |
|---|-------|--------|----------|
| D1 | Purpose | Decided | Replace the whole YASB bar (see parity map in `ARCHITECTURE.md`). |
| D2 | Layout | Decided | A **single island**. No side pills, no full-width bar. |
| D3 | Language and rendering | Decided | Rust, `windows` crate (windows-rs), `Windows.UI.Composition` visual layer driven from Win32. Text and icons drawn with Direct2D/DirectWrite into `CompositionDrawingSurface`s only when content changes. |
| D4 | Look | Decided | Acrylic glass (live blur of what's behind), comfortable spacing, clean. References: Venu (venu.nakulsrivastava.com) and NotchPixel (notchpixel.com). The YASB slate palette is **not** used. Accent = Windows accent color. |
| D5 | Overlay | Decided | The island sits in front of other windows. It does **not** reserve screen space (no app bar). |
| D6 | Top offset | Decided | Floating island sits below the top edge, **0–32 px**, default 5 px, configurable. |
| D7 | Getting out of the way | Decided | Clicks beside the island pass through. Ghost (modifier held over island → 12% opacity, click-through), drag-through (auto ghost while dragging), stash (hotkey `Win+Alt+N`), per-app rules, fullscreen hide. |
| D8 | Opening | Decided | **Hover** opens: pointer rests on the island for `hover_delay` (default 250 ms) → expanded. Collapses `collapse_delay` (default 400 ms) after the pointer leaves, or on Esc. Click and hotkey also open. Resting on a compact control (workspaces, Wi-Fi, Bluetooth) does not start the delay, and scrolling or clicking one keeps the island closed until the pointer leaves. During the delay the island is in Peek (grows 4–6 px). |
| D9 | Expanded navigation | Decided | **Mouse scroll**, or a sideways touchpad swipe (one view per swipe), switches views. **No tab icons.** Only a small animated carousel indicator (dots, active dot stretches), like Venu. Scrolling wraps; one view per 380 ms of wheel input. The wheel direction is inverted by default (`behavior.scroll.invert`). |
| D10 | Scroll on compact island | Decided | Switches GlazeWM workspaces (as YASB `enable_scroll_switching`), with the wheel or a sideways swipe: one workspace per scroll or swipe, however long. |
| D11 | Iconography | Decided | Icons instead of text labels everywhere in the island. Text only for values (8%, 17°, 22:20). Icon font: Segoe Fluent Icons (system). |
| D12 | Settings | Decided | **Every** behavior is configurable in a settings app. Separate on-demand process (`nutch-settings`, Rust + egui/eframe). YAML file is the source of truth; both sides hot-reload. Settings shell ships in Phase 1. |
| D13 | Config format | Decided | YAML + JSON Schema generated from the Rust types (schemars). |
| D14 | Claude usage | Decided | Built-in widget, ported from YASB `claude_usage`: `GET https://api.anthropic.com/api/oauth/usage` with Claude Code's OAuth token from `~/.claude/.credentials.json` (or `CLAUDE_CONFIG_DIR`), header `anthropic-beta: oauth-2025-04-20`. Never log the token. |
| D15 | Weather | Decided | Open-Meteo (`api.open-meteo.com/v1/forecast`). Location found **automatically** like the Windows weather widget: WinRT Geolocator, coarse accuracy, consentless fallback, one request per refresh at most. Manual search (Open-Meteo geocoding) as an override. No IP geolocation. City name via D25. |
| D16 | Custom widgets | Decided | Script widgets (executable printing JSON) + a local hook endpoint (loopback) so tools like Claude Code hooks can push values/activities. |
| D17 | Island shape default | Decided | Floating pill. Attached notch shape exists as a setting. |
| D18 | Ghost modifier | Decided | Hold **Alt** while the pointer is over the island (configurable: Alt, Ctrl, Shift). Detect with `GetAsyncKeyState`; never consume or inject the key. Known caveat: some apps show their menu bar on a lone Alt release; the issue documents it, no workaround is invented. |
| D19 | Secondary monitor profile | Decided | Same widgets as YASB `secondary-bar`: workspaces, Claude usage, active window, clock, weather, media, tray, Wi-Fi, Bluetooth, language, battery, control center. No stats, notifications or updates. |
| D20 | Minimum Windows | Decided | Windows 11 23H2 or later. No Windows 10 code paths. |
| D21 | GPUs | Decided | GPU0 = Intel iGPU, GPU1 = NVIDIA RTX. Utilization and dedicated memory via PDH for both. Temperature via NVML (NVIDIA only, optional feature `nvml`, loaded in a short-lived helper process so the island never holds it). Intel temperature is not shown. |
| D22 | Notifications packaging | Decided | Sparse MSIX package (package identity for an unpackaged exe) signed with a self-signed dev certificate; a script creates and trusts the cert. |
| D23 | Config path | Decided | `%USERPROFILE%\.config\nutch\config.yaml` (override with `--config` or `NUTCH_CONFIG`). |
| D24 | License | Decided | None (private repository, all rights reserved). |
| D25 | Weather place name | Decided | Reverse-geocode with OpenStreetMap Nominatim, only when the position moves more than 5 km; cached; generic User-Agent; failure shows the last name or "Current location". |
| D26 | Undocumented Windows interfaces | Decided | Allowed where there is no public API, with the failure logged and the feature quietly absent: Do not disturb (`IQuietHoursSettings`, WNF), default audio device (`IPolicyConfig`), notification changes without the package event (WNF), power mode overlay. |
| D27 | Tray hosting | Decided | A hook DLL of our own loaded into Explorer (`docs/research/tray.md`, option A), behind `widgets.tray.hook`. |
| D28 | Controls view | Decided | Wi-Fi and Bluetooth are managed fully in the island. Their tiles, and the device lists of the sliders, grow over the view like the System tiles. |
