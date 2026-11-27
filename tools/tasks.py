"""Task definitions for Nutch. `python tools/tasks.py` renders tasks/*.md.
Each task becomes one GitHub issue. Issue numbers equal task numbers (T01 -> #1) because issues are created in order on an empty repo.
"""
import os, json

M = {0: "Phase 0 · Spike", 1: "Phase 1 · Daily driver", 2: "Phase 2 · System", 3: "Phase 3 · Control", 4: "Phase 4 · Polish", 5: "Phase 5 · Extras"}

T = []
def t(title, phase, area, deps, context, scope, out, refs, notes, accept, ask=()):
    T.append(dict(title=title, phase=phase, area=area, deps=deps, context=context, scope=scope, out=out, refs=refs, notes=notes, accept=accept, ask=list(ask)))

BUDGET = "Idle private working set and idle CPU still within `docs/ARCHITECTURE.md#budgets`; numbers stated in the PR."

# ---------------- Phase 0 ----------------
t("Scaffold the Cargo workspace and CI", 0, "infra", [],
  "Create the workspace described in `docs/ARCHITECTURE.md#workspace-layout` so every later task has a place to land.",
  ["Workspace `Cargo.toml` with members `crates/nutch`, `crates/nutch-core`, `crates/nutch-providers`, `crates/nutch-render`, `crates/nutch-settings`.",
   "`nutch` and `nutch-settings` are binaries that start and exit cleanly (`--version`). Libraries compile empty.",
   "Release profile: `opt-level = 3`, `lto = \"fat\"`, `codegen-units = 1`, `panic = \"abort\"`, `strip = true`.",
   "`nutch` uses `#![windows_subsystem = \"windows\"]` in release, console in debug.",
   "Logging to `%LOCALAPPDATA%\\nutch\\logs\\nutch.log` (rotate at 1 MB, keep 3) with `log` + a small file logger.",
   "GitHub Actions workflow on `windows-latest`: `cargo fmt --check`, `cargo clippy --workspace -- -D warnings`, `cargo test --workspace`, `cargo build --release`; upload `nutch.exe` as an artifact.",
   "`.gitignore` for Rust; `rust-toolchain.toml` pinned to a stable version.",
   "App manifest embedded (via `embed-resource` or `winres`): per-monitor-v2 DPI awareness, `supportedOS` Windows 10/11 GUID, UTF-8 active code page."],
  ["Any window or UI code."],
  ["CLAUDE.md", "docs/ARCHITECTURE.md#workspace-layout"],
  ["Pin the `windows` crate version in the workspace `[workspace.dependencies]` and enable features per crate only.", "No tokio."],
  ["CI is green on a PR.", "`target/release/nutch.exe --version` prints the version.", "Release binary under 1 MB at this stage."])

t("Per-monitor top-most island windows with Composition", 0, "render", [1],
  "Every monitor gets one transparent top-most window hosting a Composition visual tree. This is the foundation for everything visible.",
  ["Window class and styles exactly as `docs/ARCHITECTURE.md#window-model`.",
   "UI thread with `DispatcherQueueController` (`CreateDispatcherQueueController`, `DQTYPE_THREAD_CURRENT`, `DQTAT_COM_STA`) and a Win32 message loop.",
   "`Compositor` + `ICompositorDesktopInterop::CreateDesktopWindowTarget(hwnd, true)` per window.",
   "Window sized to expanded max bounds + shadow margin (from tokens), horizontally centered at the top of the **monitor** rect (not the work area).",
   "Enumerate monitors with `EnumDisplayMonitors`; recreate windows on `WM_DISPLAYCHANGE` and on monitor add/remove; handle `WM_DPICHANGED` (scale all token px by DPI/96).",
   "Draw a placeholder: a solid rounded rectangle 360×36 r18 at offset_top 5 px, so the window is visible.",
   "Windows never take focus (`WS_EX_NOACTIVATE`) and don't appear in Alt+Tab or the taskbar."],
  ["Acrylic (T04), animation (T03), hit-testing (T05), text (T06)."],
  ["docs/ARCHITECTURE.md#window-model", "docs/design/tokens.yaml (size, island)"],
  ["Test on mixed DPI (100% + 150%) if available; otherwise state in PR that it was not tested."],
  ["One placeholder island per monitor, centered, 5 px from the top, crisp at every DPI.", "Plugging/unplugging a monitor or changing scale updates windows within 1 s without restart.", "Nothing appears in Alt+Tab or the taskbar.", BUDGET])

t("Island shape with spring morphing", 0, "render", [2],
  "The island's size and corner radius change with springs that run on the compositor. This proves the zero-CPU animation approach (D3).",
  ["`nutch-render::island::Island` owning the visual tree from `docs/ARCHITECTURE.md#island-visual-tree` (Shadow, Surface, Stroke+Highlight, Content).",
   "Clip via `CompositionGeometricClip` + `CompositionRoundedRectangleGeometry`; animate `Size` and `CornerRadius` with spring animations.",
   "API: `island.set_target(size, radius, spring: SpringToken)`; calling it mid-flight retargets smoothly.",
   "Shape variants: pill (all corners rounded) and notch (top corners square, offset 0). Notch: implement with a geometry path or by extending the rect above the screen edge and clipping; choose and document.",
   "**Calibrate springs:** for each spring in `tokens.yaml motion.spring`, pick Composition `DampingRatio`/`Period` so the motion visually matches `docs/blueprint.html`, then write the `period` values into tokens.yaml.",
   "Debug hotkeys (debug builds only): F1 compact 360×36, F2 activity 400×44, F3 expanded 640×250, F4 notch/pill toggle."],
  ["Content layers, input, acrylic."],
  ["docs/DESIGN.md#states-and-geometry", "docs/DESIGN.md#motion-map", "docs/design/tokens.yaml motion.spring", "docs/blueprint.html (live preview)"],
  ["Do not drive any visual property from a timer or per-frame callback.", "Shadow: `DropShadow` on a `LayerVisual` or a `SpriteVisual` with mask; whichever keeps the shadow following the animated clip."],
  ["Pressing F1–F3 rapidly never jumps; shapes retarget smoothly.", "Process CPU stays at ~0% during animation (Task Manager / perf counter screenshot in PR).", "tokens.yaml has calibrated `period` values.", BUDGET],
  ["If the rounded-rect clip cannot animate corner radius smoothly at this size, ask before switching to another technique."])

t("Acrylic glass surface", 0, "render", [3],
  "The look is acrylic glass (D4): live blur of what's behind, tint, noise, hairline stroke, top highlight.",
  ["`DwmSetWindowAttribute(hwnd, DWMWA_USE_HOSTBACKDROPBRUSH, TRUE)`; `Compositor.CreateHostBackdropBrush()` as the base.",
   "Effect chain for blur radius, saturation, tint (`color.glass.*`) and a small tiled noise surface; clipped by the island's animated geometry.",
   "`surface: auto | acrylic | solid` from config. `auto` falls back to `color.glass.fallback` when battery saver is on (`GUID_POWER_SAVING_STATUS`), when `HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\\EnableTransparency` is 0, or when the effect fails to build. Switching is a 220 ms cross-fade.",
   "1 px inset stroke and 1 px top highlight per tokens.",
   "Handle `CompositionGraphicsDevice.RenderingDeviceReplaced` and GPU reset."],
  ["Wallpaper-luminance-adaptive tint (later)."],
  ["docs/DECISIONS.md D4", "docs/design/tokens.yaml color.glass", "docs/blueprint.html"],
  ["Composition effect descriptions normally come from Win2D (not available in Rust). Options: implement `IGraphicsEffect`/`IGraphicsEffectSource` for `GaussianBlurEffect`/`SaturationEffect`/`CompositeEffect` yourself (CLSIDs from d2d1effects), or rely on the host backdrop's built-in blur. Try the first; report results."],
  ["Blur visibly follows content moving behind the island and follows the morphing shape with no edge artifacts.", "Battery saver on → solid fallback within 1 s.", "Screenshots of the island over a light and a dark wallpaper in the PR.", BUDGET],
  ["If neither effect approach works from Rust, stop and ask before choosing `DWMWA_SYSTEMBACKDROP_TYPE` on a shaped window or another fallback."])

t("Hit-testing that follows the island shape", 0, "render", [3],
  "Clicks beside the island must reach the app underneath (D7). Only the island's current shape catches the mouse.",
  ["Hit region = island target rounded rect (updated when a transition starts, to the target bounds).",
   "Approach: `SetWindowRgn` with a rounded region, or `WM_NCHITTEST` → `HTTRANSPARENT` outside the shape. Prove which works with `WS_EX_NOREDIRECTIONBITMAP` and document it.",
   "`set_click_through(bool)` toggling `WS_EX_TRANSPARENT` (used by Ghost later).",
   "Mouse enter/leave/move/wheel/click events for the island delivered to the UI layer (`TrackMouseEvent` for leave)."],
  ["The state machine reacting to events (T10)."],
  ["docs/ARCHITECTURE.md#window-model"],
  [],
  ["A click 1 px outside the island's edge reaches the window below; 1 px inside is captured.", "Works after a morph (hit region matches the new shape).", "Wheel events over the island are received and don't scroll the app below."])

t("Text and icon rendering into composition surfaces", 0, "render", [3],
  "Labels and icons are drawn with DirectWrite into composition surfaces only when content changes (D3, D11).",
  ["D3D11 device (BGRA support) → D2D device → `ICompositorInterop::CreateGraphicsDevice`.",
   "`TextVisual` helper: draws a string with a type token from `tokens.yaml type.scale` into a `CompositionDrawingSurface` sized to the measured layout; redraw only when text, token, DPI or color changes.",
   "`IconVisual` helper: draws a Segoe Fluent Icons glyph (by codepoint) at a size token.",
   "Tabular numerals enabled for value text.",
   "Text layout cache keyed by (text, token, dpi).",
   "Grayscale antialiasing (ClearType does not work on transparent surfaces)."],
  ["Layout of compact slots (T11)."],
  ["docs/DESIGN.md#principles", "docs/design/tokens.yaml type, icon"],
  ["Segoe Fluent Icons codepoints: https://learn.microsoft.com/windows/apps/design/style/segoe-fluent-icons-font . Keep the codepoint table in one module `icons.rs`."],
  ["Clock-like text updated once per minute causes exactly one surface redraw per minute (log counter).", "Text is crisp at 100%, 125%, 150%.", BUDGET])

t("Perf harness and Phase 0 gate", 0, "infra", [4, 5, 6],
  "Budgets are a feature. This task makes them measurable and decides whether the stack passes Phase 0.",
  ["`tools/perf.ps1`: starts `nutch.exe --config <given>`, waits 30 s, samples `PrivateMemorySize64` and `\\Process(nutch)\\% Processor Time` every 1 s for N minutes (default 10), prints min/avg/max and writes CSV to `perf/`.",
   "Mode `-Animate`: triggers the debug morph hotkeys in a loop (via a debug-only named pipe command, not SendInput) and reports CPU during animation.",
   "Run on the dev machine; commit results to `perf/phase0.md`."],
  ["Optimization work beyond what is needed to pass."],
  ["docs/ARCHITECTURE.md#budgets"],
  [],
  ["`perf/phase0.md` shows idle working set < 20 MB, idle CPU < 0.1%, CPU during animation ~0%.", "If any number fails, the PR says so and the issue stays open."],
  ["If the gate fails, do not start Phase 1: report numbers and ask whether to optimize or change approach."])

# ---------------- Phase 1 ----------------
t("Config types, YAML loading, schema and hot reload", 1, "core", [1],
  "Everything is configurable (D12, D13). This defines the config contract the island and the settings app share.",
  ["All types for `docs/CONFIG.md` in `nutch-core::config` with `serde` + `schemars`, `#[serde(deny_unknown_fields)]`, defaults for every field.",
   "Duration parsing (`250ms`, `2.5s`, `10m`, `4h`).",
   "Path resolution per D23; first-run writes `docs/examples/config.yaml` (embed with `include_str!`).",
   "`nutch --print-schema`; schema written next to the config on start.",
   "Hot reload: `notify` watcher, 200 ms debounce, emit `Msg::ConfigChanged(Arc<Config>)` only on semantic change.",
   "Errors: keep last valid config, log, and emit `Msg::ConfigError { line, col, message }`.",
   "Token overrides: `appearance.tokens` merged over embedded `tokens.yaml`."],
  ["Applying config to the UI (each feature task does its part)."],
  ["docs/CONFIG.md", "docs/DECISIONS.md D12, D13, D23", "docs/design/tokens.yaml"],
  ["Use `serde_yaml_ng`."],
  ["Unit tests: `{}` parses to defaults; example file parses; unknown key errors with line/col; durations parse.", "Editing and saving the file emits exactly one `ConfigChanged`.", "Schema validates the example file (test with `jsonschema` crate in dev-dependencies or a CI step)."])

t("State store, provider contract and activity scheduler", 1, "core", [8],
  "Shared plumbing so every widget follows the same event-driven pattern.",
  ["`Msg` enum, `Provider` trait and `Demand` exactly as `docs/ARCHITECTURE.md#provider-contract-nutch-core`.",
   "Provider host on the UI side: start/stop providers per config, forward `Msg` from an `mpsc` channel via `DispatcherQueue.TryEnqueue`, compute and send `Demand` from visible widgets.",
   "Session lock/display-off pausing (`WTSRegisterSessionNotification`, `GUID_CONSOLE_DISPLAY_STATE`) → all providers `Demand::None`, restore after.",
   "`Scheduler`: priority queue of activities with kind, priority, duration, payload; preemption and resume of remaining time; per-kind enable/duration/priority from `activities:` config.",
   "Pure, unit-tested; no Windows UI types in `nutch-core`."],
  ["Concrete providers."],
  ["docs/ARCHITECTURE.md#threads-and-data-flow", "docs/CONFIG.md activities"],
  [],
  ["Unit tests: preemption, resume, expiry, disabled kinds, equal-priority ordering (newest wins).", "A fake provider in debug builds proves Msg delivery and demand changes."])

t("Island state machine and input wiring", 1, "core", [5, 9],
  "Implements every interaction rule: hover-to-open, collapse delay, wheel routing, Esc, hotkeys, edge reveal (D8, D9, D10).",
  ["Pure state machine in `nutch-core::island` covering every row of `docs/ARCHITECTURE.md#island-state-machine-nutch-core` (Ghost/Stash rows are implemented in T17 but the states exist here).",
   "Timers for `hover_delay` and `collapse_delay` from config.",
   "Wheel: compact → `Effect::Workspace(Next|Prev)`; expanded → `Effect::Page(Next|Prev)` with `wheel_throttle_ms`. Positive delta = next.",
   "`RegisterHotKey` for `open_hotkey`; Esc handled with a low-cost approach while expanded only (e.g. a temporary `RegisterHotKey(VK_ESCAPE)` registered on expand and unregistered on collapse, because the window never has focus).",
   "Click outside while expanded → collapse (via a low-level mouse hook installed only while expanded, removed on collapse).",
   "Effects drive `Island::set_target` with the size/spring tokens from `docs/DESIGN.md#motion-map`."],
  ["Content of views."],
  ["docs/ARCHITECTURE.md#island-state-machine-nutch-core", "docs/DECISIONS.md D8–D10", "docs/DESIGN.md#motion-map", "docs/blueprint.html"],
  [],
  ["Unit tests for every transition row.", "Manual: hover 250 ms opens; leaving and re-entering within 400 ms keeps it open; Esc closes; scroll in compact emits workspace effects; scroll in expanded pages.", "No hooks or hotkeys remain registered while compact (verify by logging)."])

t("Content layers, compact slots and cross-fades", 1, "render", [6, 10],
  "Compact, Activity and Expanded each have their own content layer with the cross-fade spec.",
  ["Layer containers per `docs/ARCHITECTURE.md#island-visual-tree`.",
   "Compact slot layout (left/center/right) from the monitor's profile; island width = content width clamped to tokens, animated.",
   "Cross-fade per `docs/DESIGN.md#motion-map` (out fade, delayed in fade with blur and scale, tile stagger).",
   "Widget trait for compact items: `measure()`, `visual()`, `update(&State)`, `on_click`, `on_right_click`, `on_middle_click`."],
  ["Specific widgets."],
  ["docs/DESIGN.md#compact-layout", "docs/DESIGN.md#motion-map"],
  ["Blur on content during fade: use a `GaussianBlur` effect brush only during the transition, then remove it (blur costs GPU)."],
  ["Changing slot contents resizes the island with `spring.morph`.", "Cross-fade matches the blueprint preview timing.", BUDGET])

t("Expanded views pager and carousel indicator", 1, "render", [11],
  "Expanded views switch by mouse scroll with an animated carousel indicator; no tabs (D9).",
  ["View trait: `id`, `measure_height(width)`, `build()`, `on_show/on_hide` (to raise/lower provider demand).",
   "Pages laid out horizontally; `Offset.X` animated with `spring.page`; wraps around.",
   "Neighbor pages at `page_neighbor` opacity and blur while in motion; only the current page is visible at rest.",
   "Indicator per `docs/DESIGN.md#components` (Carousel indicator).",
   "Island height animates to the new view's height.",
   "Remember last view per monitor; open to it next time."],
  ["View contents (separate tasks)."],
  ["docs/DECISIONS.md D9", "docs/DESIGN.md#expanded-views", "docs/blueprint.html"],
  [],
  ["Fast scrolling never skips more than one view per 380 ms.", "Indicator dot width animation matches the blueprint.", "Hidden views have `Demand::None`."])

t("Fullscreen hide and edge reveal", 1, "providers", [10],
  "The island hides when an app is fullscreen on that monitor and can be revealed at the top edge.",
  ["Foreground/location WinEvent hooks; fullscreen = foreground window rect equals monitor rect and is not the shell/desktop (`GetShellWindow`, `Progman`, `WorkerW`).",
   "Per-monitor `Hidden` state; `app_rules` modes `strip | hide | normal`.",
   "Edge reveal: while Hidden/Stashed, detect the pointer at y = monitor top (cheapest reliable method; propose it in the PR, e.g. a 1 px tall transparent window at the edge that receives `WM_MOUSEMOVE`)."],
  ["Strip visuals (T42)."],
  ["docs/ARCHITECTURE.md#data-sources (Fullscreen)", "docs/CONFIG.md behavior"],
  [],
  ["Fullscreen video in a browser hides the island on that monitor only.", "Pointer at the top edge shows Peek; leaving hides again.", BUDGET])

t("Clock widget", 1, "widgets", [11],
  "Center slot clock, ported from YASB `clock`.",
  ["Compact: `widgets.clock.format` (strftime via `chrono`), right-click toggles `alt_format`.",
   "Redraw exactly on minute boundaries (one timer aligned to the next minute; seconds only if the format contains seconds).",
   "Handles time zone and DST changes (`WM_TIMECHANGE`, `WM_SETTINGCHANGE`)."],
  ["Calendar (T27)."],
  ["docs/CONFIG.md widgets.clock", "docs/DESIGN.md#compact-layout"],
  [],
  ["Minute flips within 50 ms of the system clock.", "One surface redraw per minute."])

t("GlazeWM workspaces", 1, "widgets", [11],
  "Workspace dots in the left slot, with scroll and click switching (D10).",
  ["Provider: WebSocket `ws://localhost:6123` with `tungstenite`; `query workspaces` on connect; `sub -e workspace_activated workspace_updated workspace_created workspace_deleted focus_changed`.",
   "Workspaces shown per monitor: only workspaces of the monitor the island is on (match GlazeWM monitor by its `hardwareId`/device name to the window's monitor).",
   "Dots per `docs/DESIGN.md#components`; click focuses (`command \"focus --workspace <name>\"`); wheel effects from T10 send `focus --next-workspace` / `--prev-workspace`.",
   "Reconnect backoff 1→30 s; hide widget when offline (`hide_if_offline`)."],
  ["App icons per workspace."],
  ["docs/ARCHITECTURE.md#data-sources", "GlazeWM IPC docs: https://github.com/glzr-io/glazewm#ipc"],
  ["Confirm the exact IPC message formats against the GlazeWM version installed (`glazewm --version`) and note it in the PR."],
  ["Switching workspaces in GlazeWM updates the dots within 50 ms.", "Killing GlazeWM hides the widget; restarting restores it.", BUDGET],
  ["If GlazeWM monitor ↔ Windows monitor mapping is ambiguous, ask."])

t("Active window", 1, "widgets", [11],
  "Ported from YASB `active_window`. Default not in compact slots; used in Home view and as an optional slot.",
  ["Provider: `SetWinEventHook(EVENT_SYSTEM_FOREGROUND)` and `EVENT_OBJECT_NAMECHANGE` filtered to the foreground hwnd (`WINEVENT_OUTOFCONTEXT`).",
   "Data: title, exe name, class name, hwnd, app icon (extracted once per exe and cached at 16 px).",
   "Compact item: icon + title, `max_length` 36 with ellipsis; right-click shows `class/exe/hwnd` alt label."],
  [],
  ["docs/ARCHITECTURE.md#data-sources"],
  [],
  ["Updates within 50 ms of focus change; no polling.", BUDGET])

t("Ghost, drag-through and stash", 1, "core", [10, 5],
  "Ways to reach what's behind the island (D7, D18).",
  ["Ghost: while the pointer is over the island and the configured modifier (default Alt) is held → `ghost_opacity` fade (`ghost_fade_ms`) and `set_click_through(true)`; exit when the modifier is released and the pointer has left. While ghosted the window gets no mouse messages: run a 60 ms `GetCursorPos`/`GetAsyncKeyState` check **only while ghosted**.",
   "Modifier detection while not ghosted: on `WM_MOUSEMOVE` over the island check `GetAsyncKeyState`; also a check when the pointer is already over the island and the key goes down (use the mouse-move path plus a short check timer only while the pointer is inside).",
   "Drag-through: detect an active drag over the island (`DragDetect`-style: left button down outside the island and pointer entering; or an OLE drop target that rejects drops and ghosts on `DragEnter`). Propose the method in the PR.",
   "Stash: `RegisterHotKey(stash_hotkey)`; slide up with `spring.morph`; second press or edge reveal returns.",
   "Document the Alt caveat from D18 in `docs/DESIGN.md`."],
  ["Per-app strip (T42)."],
  ["docs/DECISIONS.md D7, D18", "docs/blueprint.html (Ghost button)", "docs/DESIGN.md#motion-map"],
  ["Never consume, block or inject keyboard input."],
  ["Holding Alt over the island lets you click a button underneath it.", "Dragging a browser tab over the island and dropping on a window below works.", "Stash hotkey hides and restores.", "No timers run while not ghosted and pointer is outside.", BUDGET])

t("Media (SMTC): compact chip, activity and Home tile", 1, "widgets", [11, 12],
  "Ported from YASB `media`. Shows now playing, track-change activity and full controls.",
  ["Provider: `GlobalSystemMediaTransportControlsSessionManager` events (`CurrentSessionChanged`, `MediaPropertiesChanged`, `PlaybackInfoChanged`, `TimelinePropertiesChanged`).",
   "Thumbnail: read stream once per track, decode with WIC scaled to 24 px and 84 px (× DPI); free on track change.",
   "Compact chip replaces the left slot while playing (`docs/DESIGN.md#compact-layout`). Equalizer bars are Composition keyframe animations, paused when not playing.",
   "Activity `media.track_changed`.",
   "Home view media tile (`docs/DESIGN.md#expanded-views`) with prev/play-pause/next; progress bar from timeline, extrapolated with a Composition animation (no timer).",
   "Optional album-art accent tint (`appearance.media_tint`): average color of the 24 px thumbnail, clamped for contrast."],
  ["Lyrics, scrubbing by drag (later)."],
  ["docs/DESIGN.md#components (Media chip)", "docs/blueprint.html", "docs/reference/yasb-config.yaml (media, media_menu)"],
  [],
  ["Play in Spotify and a browser: chip appears; track change shows activity; controls work.", "No CPU while paused.", BUDGET])

t("Audio and brightness HUD", 1, "widgets", [11, 9],
  "Volume, mic and brightness changes show a HUD activity (replaces YASB volume/microphone widgets and the Windows flyout).",
  ["Core Audio provider: default render + capture endpoints, `IAudioEndpointVolumeCallback`, `IMMNotificationClient` for default-device changes.",
   "Brightness: WMI `WmiMonitorBrightnessEvent` subscription (internal panel only).",
   "HUD activity layout per `docs/DESIGN.md#components`; value bar uses `spring.morph` and retargets on each change; island uses `spring.pop`.",
   "Expose set_volume/set_mute/set_mic_mute/set_brightness commands for the Controls view (T35)."],
  ["Suppressing the native Windows volume flyout (ask first if wanted)."],
  ["docs/ARCHITECTURE.md#data-sources", "docs/CONFIG.md activities"],
  [],
  ["Holding volume key: one continuous HUD that retargets, no flicker.", "Mic mute toggle shows HUD.", BUDGET])

t("Battery and power", 1, "widgets", [11, 9],
  "Ported from YASB `battery`.",
  ["Provider per `docs/ARCHITECTURE.md#data-sources` (push only).",
   "Compact: percent text; charging icon; color `state.*` at YASB thresholds (critical 10, low 25).",
   "Activities: `power.plugged`, `power.low` at configured levels.",
   "Data for Controls view: watts (`Battery.AggregateBattery` report rate), time remaining (natural format), power mode."],
  ["Blinking charging icon (YASB had it; not wanted unless asked)."],
  ["docs/CONFIG.md activities"],
  [],
  ["Plug/unplug shows activity within 1 s.", "No polling timer exists.", BUDGET])

t("Wi-Fi and network", 1, "widgets", [11],
  "Ported from YASB `wifi`.",
  ["`WlanOpenHandle` + `WlanRegisterNotification` (ACM, MSM); SSID and signal via `WlanQueryInterface` on events; ethernet via `NetworkInformation.NetworkStatusChanged`.",
   "Compact icon with 5 signal levels (Segoe Fluent Icons Wi-Fi glyphs), ethernet icon when wired.",
   "Middle-click opens `ms-settings:network`.",
   "Data for Controls view: SSID, strength, IP."],
  ["Network list/connect UI (later)."],
  ["docs/ARCHITECTURE.md#data-sources"],
  ["Do not request location permission (YASB `get_exact_wifi_strength: false`)."],
  ["Toggling Wi-Fi updates the icon within 1 s with no polling.", BUDGET])

t("Bluetooth", 1, "widgets", [11, 9],
  "Ported from YASB `bluetooth`.",
  ["`DeviceWatcher` for connected Classic and LE devices; radio state via `Radio` + `StateChanged`.",
   "Compact icon (off / on / connected) + count; aliases from `widgets.bluetooth.aliases` map device names to icons.",
   "Activity `bluetooth.connected` with device name and battery (if exposed via the `System.Devices.BatteryLifePercent`-style property; omit if unavailable).",
   "Left-click toggles radio (replaces YASB's `bttoggle.ps1`); middle-click opens `ms-settings:bluetooth`."],
  [],
  ["docs/ARCHITECTURE.md#data-sources", "docs/CONFIG.md widgets.bluetooth"],
  [],
  ["Connecting earbuds shows the activity.", "Radio toggle works.", BUDGET],
  ["If device battery isn't readable through public APIs for your devices, ask before adding vendor-specific code."])

t("Keyboard language", 1, "widgets", [11],
  "Ported from YASB `language`.",
  ["Read the foreground thread's layout on foreground change and after input-language changes (no 1 s polling like YASB).",
   "Compact: country code, shown only when not the first layout in `GetKeyboardLayoutList` (setting to always show).",
   "Activity `language.changed`. Data for Controls: list of layouts; click switches (`PostMessage(WM_INPUTLANGCHANGEREQUEST)` to the foreground window)."],
  [],
  ["docs/ARCHITECTURE.md#data-sources"],
  [],
  ["Win+Space switch updates within 200 ms.", "No periodic timer.", BUDGET],
  ["If no event-based way catches every switch, ask before adding a timer."])

t("Monitor profiles", 1, "core", [8, 11],
  "Primary gets `full`, others `lite` (D19); fully configurable.",
  ["Resolve `monitors:` → profile per window (primary, `*`, explicit device names).",
   "Hot reload re-lays slots and views per monitor.",
   "Default profiles exactly as `docs/CONFIG.md`."],
  [],
  ["docs/DECISIONS.md D19", "docs/CONFIG.md monitors, profiles"],
  [],
  ["Two monitors show different slot sets per config.", "Changing a profile in the file updates within 1 s."])

t("Nutch tray icon, autostart and single instance", 1, "infra", [2],
  "Entry points to settings and lifecycle control.",
  ["`Shell_NotifyIconW` tray icon with menu: Settings, Pause (hide all islands), Reload config, Open config folder, Open logs, Quit.",
   "Right-click on the island also opens a small context menu with Settings.",
   "Single instance via named mutex; a second launch signals the first to open settings.",
   "Autostart toggle (HKCU Run key) exposed to settings."],
  [],
  ["docs/DECISIONS.md D12"],
  [],
  ["Second launch does not create a second island.", "Autostart works after reboot."])

t("Settings app shell: Appearance, Behavior, Monitors", 1, "settings", [8, 24],
  "Every option must be configurable in a GUI (D12). This builds the app and its first three pages.",
  ["`nutch-settings` with eframe (glow backend), Mica/acrylic window backdrop via `DwmSetWindowAttribute(DWMWA_SYSTEMBACKDROP_TYPE)`, dark theme matching tokens.",
   "Loads the same config types from `nutch-core`; writes YAML atomically; preserves comments is **not** required but must warn once that hand comments are not kept (ask if this is unacceptable).",
   "Forms generated from the schema where possible (enum → dropdown, duration → slider + text, hotkey → capture field).",
   "Pages: Appearance (shape, offset 4–6, surface, accent, media tint, motion scale, reduced motion), Behavior (open_on, hover/collapse delay, open/stash hotkeys, ghost modifier, drag-through, fullscreen, edge reveal, app rules, scroll), Monitors (profile per detected monitor).",
   "Live apply: the island hot-reloads on save (debounced 300 ms while dragging sliders).",
   "About page: island process RAM/CPU readout."],
  ["Layout and Widgets pages (T34)."],
  ["docs/DECISIONS.md D12", "docs/CONFIG.md"],
  ["Process exits when the window closes."],
  ["Changing offset or hover delay updates the island live.", "Settings process not running after close.", "< 60 MB while open."],
  ["Comment preservation in YAML: if Francisco keeps hand comments, a different writer is needed. Ask before building one."])

# ---------------- Phase 2 ----------------
t("Calendar tile in Home view", 2, "widgets", [12, 14],
  "Ported from YASB clock calendar.",
  ["Month grid tile in Home view when no media is playing (`docs/DESIGN.md#expanded-views`); today highlighted with accent; wheel over the tile is page navigation (no month scrolling); click arrows change month.",
   "Week starts per system locale (`GetLocaleInfoEx(LOCALE_IFIRSTDAYOFWEEK)`)."],
  ["Calendar events (no account integration)."],
  ["docs/DESIGN.md#expanded-views"],
  [],
  ["Locale-correct first day of week.", BUDGET])

t("CPU and RAM stats with System view", 2, "widgets", [12, 9],
  "Ported from YASB `cpu` and `memory`; introduces the System view and sparkline component.",
  ["Sampler thread honoring `Demand` (2 s CPU / 5 s RAM while visible; 5 s background history; stopped when no consumer).",
   "Sparkline component per `docs/DESIGN.md#components`.",
   "System view layout per `docs/DESIGN.md#expanded-views`.",
   "Optional compact ring for CPU/RAM.",
   "Threshold colors from tokens."],
  [],
  ["docs/ARCHITECTURE.md#data-sources", "docs/DESIGN.md#expanded-views"],
  [],
  ["CPU < 0.3% while System view is open; sampler thread asleep when closed and no ring is shown.", BUDGET])

t("GPU stats (Intel + NVIDIA)", 2, "widgets", [28],
  "Ported from YASB `gpu0`/`gpu1` (D21).",
  ["PDH counters `\\GPU Engine(*)\\Utilization Percentage` grouped by adapter LUID (sum 3D engines, report max across engine types per YASB parity) and `\\GPU Adapter Memory(*)\\Dedicated Usage`.",
   "Map LUIDs to adapter names via DXGI `EnumAdapters1`.",
   "NVML behind cargo feature `nvml` (default on), loaded lazily with `nvml-wrapper`; temperature and total VRAM for the RTX. If NVML is missing, omit temperature silently.",
   "Two tiles in System view (GPU 0 Intel, GPU 1 RTX) with sparklines."],
  [],
  ["docs/DECISIONS.md D21"],
  [],
  ["Running a game moves the RTX tile; idle Intel shows low usage.", "No NVML loaded when the System view has never been opened.", BUDGET],
  ["If PDH engine aggregation disagrees with Task Manager by more than 5 points, ask which method to follow."])

t("Disk and network traffic", 2, "widgets", [28],
  "Ported from YASB `disk` and `traffic`.",
  ["Disk: `GetDiskFreeSpaceExW` for `widgets.stats.disk_volumes`, every 60 s while visible; tile shows used/total per volume with bars.",
   "Traffic: `GetIfTable2` byte deltas over all up, non-loopback interfaces every 1 s while visible; tile shows down/up with sparkline."],
  [],
  ["docs/CONFIG.md widgets.stats, widgets.traffic"],
  [],
  ["Download speed matches Task Manager within 10%.", BUDGET])

t("Weather (Open-Meteo) with automatic location", 2, "widgets", [12],
  "Ported from YASB `open_meteo`, but the location is found automatically like the Windows weather widget (D15).",
  ["Location mode `widgets.weather.location: auto | {lat, lon, name}`. Default `auto`.",
   "Auto: WinRT `Windows.Devices.Geolocation.Geolocator` with `DesiredAccuracy = Default` (coarse), one `GetGeopositionAsync` per weather refresh at most (never a continuous `PositionChanged` subscription). Call `Geolocator.AllowFallbackToConsentlessPositions()` first so a coarse, city-level position works even when precise location is off, as Windows widgets do.",
   "If access is denied or no position is available: use the last known position (cached in `%LOCALAPPDATA%\\nutch\\cache\\location.json`); if none, show the 'Set location' state that opens settings. Never fall back to IP geolocation services.",
   "Place name (D25): reverse-geocode with Nominatim `https://nominatim.openstreetmap.org/reverse?format=jsonv2&lat=..&lon=..&zoom=10&accept-language=<system UI language>`; use `address.city`, else `town`, `village`, `municipality`. Generic User-Agent `Nutch/<version>` (no personal data). Only when the position moved more than 5 km from the cached one; cache name with the position. On failure keep the last name, or show \"Current location\".",
   "Manual mode: search via Open-Meteo geocoding in settings (T34) and save lat/lon/name.",
   "Forecast: `ureq` GET `https://api.open-meteo.com/v1/forecast` with the current, hourly and daily variables YASB uses (amnweb/yasb `src/core/widgets/services/open_meteo/api.py` is the reference), every `interval` (10 min), paused when locked.",
   "Home weather tile per `docs/DESIGN.md#expanded-views`; click expands an hourly row (temperature line) inside the tile.",
   "Icon mapping from WMO weather codes to Segoe Fluent Icons (day/night)."],
  ["Rain/snow particle animations (YASB had them; ask before adding).", "IP-based geolocation."],
  ["docs/DECISIONS.md D15", "docs/CONFIG.md widgets.weather"],
  ["The app needs location capability: unpackaged apps can call Geolocator, but with the sparse package (T36) add `<DeviceCapability Name=\"location\"/>` to the manifest. Verify both paths."],
  ["With location on, the tile shows the right city without any setup.", "With location off, coarse position still works or the tile falls back to the cached/manual location.", "No more than one geolocation request per 10 min; no background location tracking.", BUDGET],
  [])

t("Claude usage widget", 2, "widgets", [11, 9],
  "Ported from YASB `claude_usage` (D14).",
  ["Provider: every `interval` (60 s), with a disk cache (`%LOCALAPPDATA%\\nutch\\cache\\claude_usage.json`, TTL `cache_ttl`). GET `https://api.anthropic.com/api/oauth/usage`, headers `Authorization: Bearer <claudeAiOauth.accessToken>` and `anthropic-beta: oauth-2025-04-20`. Token from `%CLAUDE_CONFIG_DIR%` or `~/.claude/.credentials.json`.",
   "Parse `five_hour.utilization`, `seven_day.utilization`, their `resets_at`, and `limits[]` entries with `kind == \"weekly_scoped\"` (name from `scope.model.display_name`, value `percent`).",
   "Stale state when `claudeAiOauth.expiresAt` (ms epoch) has passed: show a small warning badge; never refresh the token yourself.",
   "Compact ring (`widgets.claude.ring`: five_hour | seven_day), right-click toggles. Middle-click forces refresh.",
   "System view tile: 5 h, 7 d, per-model weekly, reset times (relative).",
   "Activity `claude.threshold` when crossing configured thresholds upward."],
  [],
  ["docs/DECISIONS.md D14", "amnweb/yasb src/core/widgets/services/claude_usage/claude_api.py (reference)"],
  ["Never log the token or the Authorization header."],
  ["Values match YASB's widget side by side.", "Expired token shows stale badge.", BUDGET])

t("Script widgets and local hook endpoint", 2, "core", [11, 9],
  "Custom widgets without plugins (D16).",
  ["`scripts:` entries: `id`, `command`, `mode: interval | stream`, `interval`, `render: text | ring | icon`, optional `slot`/`view`.",
   "Protocol: each run (interval) or each line (stream) is JSON `{ \"text\"?: str, \"value\"?: 0..100, \"icon\"?: codepoint-name, \"tooltip\"?: str, \"activity\"?: { \"title\": str, \"body\"?: str, \"duration_ms\"?: int } }`. Invalid output is logged and ignored.",
   "Processes started with `CREATE_NO_WINDOW`, killed on config change/exit; only started when their slot/view is visible (interval mode).",
   "Hook endpoint (`hooks.enabled`): HTTP on `127.0.0.1:<port>` only, `POST /activity` and `POST /widget/<id>` with the same JSON. Reject non-loopback. Tiny hand-rolled HTTP/1.1 parser or `tiny_http` (ask before other crates).",
   "Document the protocol in `docs/SCRIPTS.md` with a PowerShell example and a Claude Code hook example."],
  [],
  ["docs/DECISIONS.md D16", "docs/CONFIG.md scripts, hooks"],
  [],
  ["A sample PowerShell script renders in a slot.", "`curl -X POST 127.0.0.1:18923/activity` shows an activity.", BUDGET])

t("Settings: Layout and Widgets pages", 2, "settings", [26, 31, 33],
  "Completes D12 for slots, views and per-widget options.",
  ["Layout page: per profile, drag widgets into left/center/right slots; reorder and toggle views.",
   "Widgets page: forms for each `widgets.<name>` block and `scripts:`; weather location search (Open-Meteo geocoding `https://geocoding-api.open-meteo.com/v1/search`) that saves lat/lon/name.",
   "Activities page section: enable/duration/priority per kind."],
  [],
  ["docs/CONFIG.md"],
  [],
  ["Every key in `docs/CONFIG.md` is editable somewhere in settings (checklist in PR)."])

# ---------------- Phase 3 ----------------
t("Controls view", 3, "widgets", [12, 19, 20, 21, 22],
  "Replaces YASB `control_center`, `volume`, `microphone`, `power_menu`.",
  ["Layout per `docs/DESIGN.md#expanded-views` (Controls).",
   "Toggles: Wi-Fi radio, Bluetooth radio (`Windows.Devices.Radios`), DND (Focus assist; ask which API if unclear), mic mute; configurable list.",
   "Sliders: volume, brightness, mic; source pickers listing endpoints.",
   "Power: lock (`LockWorkStation`), sleep (`SetSuspendState`), restart/shutdown (`ExitWindowsEx` with privilege) with an in-island confirm step (second click within 3 s).",
   "Power mode selector (`PowerSetActiveOverlayScheme`)."],
  ["Theme toggle, screenshot, touch keyboard actions from YASB (ask if wanted)."],
  ["docs/DESIGN.md#expanded-views", "docs/CONFIG.md widgets.controls"],
  [],
  ["All toggles and sliders reflect external changes within 1 s.", BUDGET],
  ["There is no documented public API to toggle Focus/DND on Windows 11. Ask before using an undocumented one."])

t("Notifications: package identity, Inbox view and toast activity", 3, "widgets", [12, 9],
  "Replaces YASB `notifications` (D22).",
  ["Sparse MSIX package giving the unpackaged exe identity (`AppxManifest.xml` with `uap10:AllowExternalContent`, `Add-AppxPackage -ExternalLocation`), self-signed cert script `tools/dev-cert.ps1`.",
   "`UserNotificationListener.RequestAccessAsync`; `NotificationChanged` event (requires identity) → list.",
   "Inbox view: grouped by app, newest first; click activates the app; dismiss removes (`RemoveNotification`).",
   "Activity `notification` with app icon, title, one-line body.",
   "Compact badge dot when unread exist."],
  [],
  ["docs/DECISIONS.md D22", "docs/DESIGN.md#components"],
  [],
  ["A Discord/Teams toast appears as an activity and in Inbox.", "Works after reboot with the dev cert.", BUDGET])

t("Update check (winget, scoop, Windows Update)", 3, "widgets", [12],
  "Ported from YASB `update_check`.",
  ["Background runs at configured intervals: `winget upgrade --include-unknown` parsed (or `winget` COM API if simpler, ask), `scoop status`, Windows Update COM search `IsInstalled=0 and Type='Software'`.",
   "Exclusions per config. Inbox section with counts and an 'Update all' button per source that opens a terminal running the update command.",
   "Badge in compact when count > 0; daily activity summary."],
  [],
  ["docs/CONFIG.md widgets.updates"],
  [],
  ["Counts match running the commands manually.", "Processes are not running between checks.", BUDGET])

t("Research: hosting system tray icons", 3, "research", [12],
  "There is no public API to host other apps' tray icons. This research issue decides the approach before T39.",
  ["Study YASB's `use_hook` systray implementation (amnweb/yasb `src/core/widgets/services/systray` or equivalent) and document how it intercepts `Shell_TrayWnd` messages.",
   "Evaluate: (a) the same hook approach in Rust, (b) a button that opens the native overflow (`Shell_TrayWnd` notify-area chevron), (c) other known approaches.",
   "Write `docs/research/tray.md` with recommendation, risks, Windows-update fragility, and CPU/RAM impact."],
  ["Implementation."],
  ["docs/ARCHITECTURE.md#known-risks"],
  [],
  ["`docs/research/tray.md` merged with a clear recommendation."],
  ["The decision goes to Francisco: post the recommendation as a QUESTION comment and wait."])

t("Tray view", 3, "widgets", [38],
  "Implements the approach chosen in T38.",
  ["Per `docs/research/tray.md` decision.", "Tray view grid per `docs/DESIGN.md#expanded-views`; left/right/middle click forwarding."],
  [],
  ["docs/research/tray.md"],
  [],
  ["All tray apps that appear in Windows' tray appear in the view and respond to clicks.", BUDGET])

t("Packaging, installer and auto-start", 3, "infra", [25, 36],
  "Make Nutch installable on a clean Windows 11 machine.",
  ["Release workflow building `nutch.exe`, `nutch-settings.exe`, sparse package, cert script, zipped; installer script `tools/install.ps1` (copy to `%LOCALAPPDATA%\\Programs\\nutch`, register sparse package, autostart).",
   "Uninstall script."],
  ["Store/winget publishing."],
  ["docs/DECISIONS.md D22"],
  [],
  ["Fresh VM install works end to end from the release zip."])

# ---------------- Phase 4 ----------------
t("Themes: milky glass and graphite", 4, "render", [4, 26],
  "Extra themes next to the default glass.",
  ["Theme = token override set: `glass` (default), `milky` (light glass, dark ink), `graphite` (solid). Selectable in settings.",
   "Milky requires ink token swap; ensure contrast ≥ 4.5:1 for secondary ink."],
  [],
  ["docs/design/tokens.yaml", "docs/blueprint.html (Color section)"],
  [],
  ["Switching theme is live and animated (220 ms cross-fade)."],
  ["Exact milky/graphite values are not specified. Propose values in the issue and wait for approval before merging."])

t("Per-app strip mode", 4, "render", [13],
  "NotchPixel-style slim strip for listed apps (e.g. games).",
  ["`app_rules` mode `strip`: island shrinks to a 4 px tall pill showing only a progress/accent line; hover still expands."],
  [],
  ["docs/CONFIG.md behavior.app_rules"],
  [],
  ["Listed exe in foreground shows the strip; others normal."],
  ["Strip visual content (what the line shows) is not specified. Ask."])

t("Reduced motion and motion scale", 4, "render", [3, 11],
  "Accessibility and preference.",
  ["`appearance.reduced_motion` auto reads `SPI_GETCLIENTAREAANIMATION`; replaces springs with fades per tokens.",
   "`motion_scale` multiplies spring response and durations."],
  [],
  ["docs/DESIGN.md#motion-map", "docs/design/tokens.yaml motion"],
  [],
  ["Turning off Windows animations switches Nutch to fades live."])

# ---------------- Phase 5 ----------------
t("File shelf: catch zone and drop target", 5, "core", [10, 17],
  "Park files on the island for a moment (D26). This task makes the island take file drops; T45 shows and returns them.",
  ["During a drag seen by `DragWatch` (`EVENT_SYSTEM_CAPTURESTART`, not move/size), grow the `NutchHit` region to the catch zone: the island shape inflated by `widgets.shelf.radius` px. Back to the island shape when the drag ends.",
   "`OleInitialize` on the UI thread and `RegisterDragDrop` on each `NutchHit` window with our `IDropTarget`.",
   "`DragEnter` with `CF_HDROP`, or with `CFSTR_FILEDESCRIPTORW` + `CFSTR_FILECONTENTS` (virtual files: an image from a browser, a mail attachment): island state `DropTarget`, shown as the drop prompt (`docs/DESIGN.md#file-shelf`). Without either: set the region back to the island shape at once and return `DROPEFFECT_NONE`, so the app below gets the drop; drag-through ghosting goes on as today.",
   "Virtual files are written on a worker thread (read `FILECONTENTS` as `IStream` or `HGLOBAL`) to `%LOCALAPPDATA%\\nutch\\shelf\\<id>\\<file name>`; they are the shelf's own copies and are deleted when they leave the shelf. Over `max_saved_mb` (default 1024) in total, the drop is refused with a popup. The prompt shows while the copy runs; a failed copy shows a popup and adds nothing.",
   "Drop: add the paths (references for real files) to the shelf store, de-duplicated, capped at `max_items`; `shelf.added` popup; back to the previous state.",
   "Shelf store in `nutch-core` (pure, unit-tested): add, remove, clear, prune missing. With `persist: true` it is saved to `%LOCALAPPDATA%\\nutch\\shelf.json` (atomic write) and loaded on start.",
   "State machine rows for `DropTarget` per `docs/ARCHITECTURE.md#island-state-machine`, with unit tests.",
   "Config `widgets.shelf` and activity `shelf.added`: schema, settings app (Widgets page card), `docs/CONFIG.md`."],
  ["The shelf view, the compact glyph and dragging out (T45).", "Dropped text and links (not files)."],
  ["docs/DECISIONS.md D7, D26", "docs/DESIGN.md#file-shelf", "docs/ARCHITECTURE.md#island-state-machine", "crates/nutch/src/gestures.rs"],
  ["The hit window is shown at 1/255 opacity; check that OLE treats it as a drop target. If it does not, ask before changing the window model."],
  ["A file dragged from Explorer to within the radius grows the island into the prompt without expanding; leaving the zone puts it back.",
   "Dropping adds it; the popup shows the count.",
   "Dragging text from a browser over the island ghosts it as before, and dropping it on the app under the zone works.",
   "`radius: 0` reacts only over the island itself.",
   "An image dragged from Chrome and an attachment dragged from Outlook land on the shelf as files; removing them deletes the saved copies.",
   "A drop while Expanded adds to the shelf without changing page.",
   BUDGET])

t("Shelf view and drag-out", 5, "widgets", [12, 44],
  "Show the parked files and let them be dragged into any app (D26).",
  ["Compact: while the shelf holds files, a shelf glyph with the count joins the right slot (`shelf` widget). Dragging the glyph drags every file; clicking it opens the island on the Shelf view.",
   "Shelf view per `docs/DESIGN.md#file-shelf`: present only while the shelf holds files (added and removed only while the island is closed, as other pages).",
   "Tiles: `IShellItemImageFactory::GetImage` at 48 px (thumbnail, falling back to the icon), decoded only while the view is open and released on collapse.",
   "Drag out: `SHCreateDataObject` (or `IShellItemArray::BindToHandler(BHID_DataObject)`) + `SHDoDragDrop`. The returned effect decides removal per `remove_on_drag_out` (`moved` | `always` | `never`).",
   "Click opens with the default app (`ShellExecuteExW`); a remove glyph on hover; a clear tile at the end. Removing a saved virtual file deletes it.",
   "Settings rows for `remove_on_drag_out` and `persist`; `docs/CONFIG.md`."],
  [],
  ["docs/DECISIONS.md D26", "docs/DESIGN.md#file-shelf", "docs/DESIGN.md#components"],
  ["Thumbnail handlers are shell extensions and some run in-process. Measure the working set with 20 mixed files (images, PDFs, Office files) shown and then collapsed. If the budget breaks, report it and ask before switching to icons only."],
  ["Dragging a tile into an Explorer folder copies it and it stays; with Shift it moves and leaves the shelf.",
   "Dragging the compact glyph into a mail or chat app attaches every file.",
   "The view is absent while the shelf is empty and returns after the next drop once the island has closed.",
   "The shelf survives a restart with `persist: true`; files deleted meanwhile are dropped.",
   BUDGET])

t("Claude Code sessions: hook route and reducer", 5, "core", [33],
  "See what each Claude Code session is doing and when it needs you (D27). This task brings the data in; T47 shows it.",
  ["Route `POST /claude` on the hook endpoint (`docs/SCRIPTS.md`): the body is the hook's stdin JSON, unchanged. Same loopback and `Origin` rules as the other routes; `204` / `400`.",
   "Session reducer in `nutch-core` (pure, unit-tested per event): `SessionStart`, `UserPromptSubmit` → working; `PreToolUse` → working with tool and a short detail (file name, or the first 40 characters of a command); `Notification` → needs you (permission) or idle (waiting for input), by its `message`; `Stop` → idle; `SessionEnd` → removed. Unknown events and fields are ignored. Sessions with no event for `stale_after` leave.",
   "Keep only the session id, the folder name of `cwd`, state, tool, detail, the time of the last prompt and the client pid. Never log or store prompts or tool input.",
   "Client pid: `GetExtendedTcpTable` for the loopback connection of the request, kept for T47's focus.",
   "Settings app, Widgets page, Claude card: \"Connect Claude Code\" merges the hooks into `%CLAUDE_CONFIG_DIR%` or `~/.claude/settings.json` (copy to `settings.json.nutch-backup` first, keep every other key, turn on `hooks.enabled`), and \"Disconnect\" removes only Nutch's entries.",
   "Config `widgets.claude.sessions`: schema, settings, `docs/CONFIG.md`; `docs/SCRIPTS.md` documents the route and the hook command."],
  ["Agents other than Claude Code (D27)."],
  ["docs/DECISIONS.md D16, D27", "docs/SCRIPTS.md", "https://docs.claude.com/en/docs/claude-code/hooks"],
  ["Hook command: `curl -s -m 1 -X POST http://127.0.0.1:<port>/claude --data-binary @-`. Claude Code runs hooks through Git Bash on Windows, where `curl` exists."],
  ["Every hook event moves a session as the reducer tests say.",
   "Connect then Disconnect leaves `settings.json` as it was, apart from formatting.",
   "No prompt or tool input appears in the log.",
   BUDGET])

t("Claude view, compact state and popups", 5, "widgets", [12, 32, 46],
  "Show Claude Code sessions in the island (D27).",
  ["Compact: the `claude` ring sweeps (Composition keyframes, like the media bars) while any session works, and carries a `state.warn` dot while one needs you.",
   "Popups `claude.needs_you` (comes out of stash) and `claude.done`, layout per `docs/DESIGN.md#claude-view`.",
   "Claude view per `docs/DESIGN.md#claude-view`: session rows above the 5 h and 7 d bars from T32. Present while a session exists.",
   "Click on a row: raise the window of the first ancestor of the session's client pid that has a visible top-level window, through the activation path the media tile already uses. Best effort; nothing happens when none is found.",
   "Activities and view in the schema, settings and `docs/CONFIG.md`."],
  [],
  ["docs/DECISIONS.md D27", "docs/DESIGN.md#claude-view", "docs/DESIGN.md#components"],
  [],
  ["The ring sweeps while Claude works and stops when it finishes.",
   "A permission prompt shows the dot and the popup, also while stashed.",
   "Clicking that row brings Windows Terminal (or VS Code) forward.",
   BUDGET])

t("Call detection, mute hotkey and compact chip", 5, "widgets", [11, 19],
  "Know when a call is on and mute the mic from anywhere (D28).",
  ["Capture-session watcher in the audio provider: for every active capture endpoint, `IAudioSessionManager2::RegisterSessionNotification` and `IAudioSessionEvents` on each session; endpoints come and go through the existing `IMMNotificationClient`. No polling.",
   "A session counts when its process, or the first ancestor that matches (Teams and WhatsApp capture from `msedgewebview2.exe`), is in `widgets.call.apps` and not in `ignore`. Nutch's own process never counts.",
   "Call state in `nutch-core` (pure, unit-tested): starts after `start_after` of an active matching session, ends `end_after` after the last one stops.",
   "Mute: `IAudioEndpointVolume::SetMute` on the endpoints the call's sessions use, through the T19 command channel; outside changes come back through its callback.",
   "Hotkey `mute_hotkey` with `RegisterHotKey`, registered only during a call when `hotkey_scope: call`, always when `always`.",
   "Compact chip in the centre slot for the call: mic glyph and timer, live and muted looks per `docs/DESIGN.md#call-mode`. Clicking it toggles mute and keeps the island closed (D8). The timer is the only per-second redraw.",
   "Popups `call.started`, `call.ended`; mute changes reuse `audio.mic_mute`.",
   "Config `widgets.call`: schema, settings (a Call card), `docs/CONFIG.md`. Budget row \"CPU during a call\" measured with `tools/perf.ps1`."],
  ["The call view (T49).", "A mic level meter (D28).", "The call app's own mute button."],
  ["docs/DECISIONS.md D28", "docs/DESIGN.md#call-mode", "docs/ARCHITECTURE.md#data-sources", "crates/nutch-providers/src/audio.rs"],
  [],
  ["Joining a Teams, Discord and Meet (Chrome or Edge) call shows the chip within 4 s; leaving removes it within 3 s.",
   "The hotkey mutes and unmutes; the chip and stroke turn `state.crit` while muted.",
   "Muting from Windows settings shows on the chip within 1 s.",
   "A short browser voice search under 3 s does not start a call.",
   "CPU during a call stated in the PR, below 0.2%.",
   BUDGET])

t("Call view: mute tile and device pickers", 5, "widgets", [12, 48],
  "Control the call from the island (D28, D29).",
  ["Call view per `docs/DESIGN.md#call-mode`, first page while a call is on.",
   "Output and input rows: the default device's name; the chevron opens the active endpoints of that flow in place; picking one calls `IPolicyConfig::SetDefaultEndpoint` for the console, multimedia and communications roles (D29).",
   "If `IPolicyConfig` cannot be created, the rows open `ms-settings:sound` instead.",
   "Volume sliders under each row, through T19.",
   "Share the device picker with T35's source pickers (`nutch-render` component, provider command)."],
  ["Test tone, camera check, level meter."],
  ["docs/DECISIONS.md D28, D29", "docs/DESIGN.md#call-mode"],
  ["`IPolicyConfig` is undocumented: declare it with `#[windows::core::interface]` from the known GUIDs (`870AF99C-171D-4F9E-AF0D-E63DF40C2BC9` CLSID, `F8679F50-850A-41CF-9C72-430F290290C8` IID), behind its own module."],
  ["Picking an output moves the call audio within 1 s.",
   "Changing the default device in Windows shows in the rows within 1 s.",
   "The fallback opens Sound settings when the interface fails.",
   BUDGET])

t("Modern tray and island menu", 5, "infra", [25],
  "The tray icon's menu is a classic Win32 menu; it should look like Nutch (D30).",
  ["A popup menu window drawn with Composition: the island's acrylic and fallback, `radius.concentric`, rows of Fluent icon + label, hover as `tile`, `spring.pop` on open, separators as spacing.",
   "Opens at the tray icon (above it, right-aligned to the pointer) and at the pointer for the island's right-click; stays on the monitor.",
   "Keyboard: arrows, Enter, Esc, access keys; closes on click outside, focus loss or Esc.",
   "Items as T25, plus \"Clear shelf\" while the shelf holds files.",
   "The window is created on open and destroyed on close."],
  [],
  ["docs/DECISIONS.md D30", "docs/DESIGN.md#menu", "crates/nutch/src/tray.rs"],
  ["`TrackPopupMenu` needed `SetForegroundWindow` to close on click outside; the new window needs the same care with `WS_EX_NOACTIVATE` islands."],
  ["The menu matches the island's glass in light and dark taskbar themes.",
   "Every item works with the keyboard alone.",
   "No extra idle working set while the menu is closed.",
   BUDGET])

t("Album color on the accent", 5, "render", [18],
  "While music plays, the album color already washes the glass; the accent should follow it (D31).",
  ["While media is playing and `appearance.media_tint` and `appearance.media_tint_accent` are on, every accent use in the island (toggle tiles, calendar today, badges, active states, sliders where accent) takes the album color instead of the Windows accent.",
   "Readability: the album color is moved, in OKLCH, to lightness 0.62–0.80 and chroma at least 0.08, so the accent stays legible on the glass and `ink.primary` stays legible on accent fills. An album too grey (chroma below 0.03) keeps the Windows accent. Pure function in `nutch-core` with unit tests.",
   "Changes cross-fade with the glass tint (same duration and easing); pausing or stopping returns to the Windows accent the same way.",
   "Config `appearance.media_tint_accent` (default true): schema, settings Appearance page under the tint row, `docs/CONFIG.md`."],
  ["The settings app's own accent.", "The menu (T50) follows the island's accent once it exists."],
  ["docs/DECISIONS.md D4, D31", "docs/DESIGN.md#compact-layout", "crates/nutch/src/island_window.rs"],
  [],
  ["Playing a red album turns the toggles and today on the calendar to a readable red; pausing brings the Windows accent back.",
   "A black-and-white album keeps the Windows accent.",
   "Turning the option off in settings applies live.",
   BUDGET])


def render():
    os.makedirs("tasks", exist_ok=True)
    manifest = []
    for i, x in enumerate(T, 1):
        deps = ", ".join(f"#{d}" for d in x["deps"]) or "none"
        L = []
        L.append(f"**Phase:** {M[x['phase']]} · **Area:** {x['area']} · **Depends on:** {deps}\n")
        L.append("## Why\n" + x["context"] + "\n")
        L.append("## In scope\n" + "\n".join(f"- {s}" for s in x["scope"]) + "\n")
        if x["out"]:
            L.append("## Out of scope\n" + "\n".join(f"- {s}" for s in x["out"]) + "\n")
        L.append("## Read first\n" + "\n".join(f"- `{r}`" if not r.startswith(("http","amnweb","YASB","GlazeWM")) else f"- {r}" for r in x["refs"]) + "\n- `CLAUDE.md` (rules: ask, don't invent; budgets)\n")
        if x["notes"]:
            L.append("## Implementation notes\n" + "\n".join(f"- {s}" for s in x["notes"]) + "\n")
        L.append("## Acceptance criteria\n" + "\n".join(f"- [ ] {s}" for s in x["accept"]) + "\n")
        ask = x["ask"] + ["Anything that changes behavior, visuals, config keys or dependencies and isn't specified here or in `docs/`: comment `QUESTION:` on this issue, add `needs-decision`, and don't guess."]
        L.append("## Ask before deciding\n" + "\n".join(f"- {s}" for s in ask) + "\n")
        body = "\n".join(L)
        slug = f"T{i:02d}"
        open(f"tasks/{slug}.md", "w", encoding="utf-8").write(f"# {slug} · {x['title']}\n\n" + body)
        manifest.append(dict(n=i, title=x["title"], phase=x["phase"], area=x["area"], deps=x["deps"], body=body))
    json.dump(manifest, open("tasks/manifest.json", "w", encoding="utf-8"), indent=1)
    idx = ["# Tasks\n", "| # | Task | Phase | Area | Depends on |", "|---|---|---|---|---|"]
    for m in manifest:
        idx.append(f"| T{m['n']:02d} | {m['title']} | {m['phase']} | {m['area']} | {', '.join('T%02d' % d for d in m['deps']) or '—'} |")
    open("tasks/README.md", "w", encoding="utf-8").write("\n".join(idx) + "\n")
    print(len(manifest), "tasks")

if __name__ == "__main__":
    render()
