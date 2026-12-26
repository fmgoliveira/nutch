# Architecture

## Budgets

These gate every release and every runtime PR. Measure with `tools/perf.ps1` (issue "Perf harness").

| Metric | Budget | How measured |
|---|---|---|
| Idle private working set (island process) | < 25 MB (target < 20 MB) | `Get-Process nutch` → `PrivateMemorySize64` after 10 min idle, compact state, default config |
| Idle CPU | < 0.1% average | `\Process(nutch)\% Processor Time` sampled 1 s for 10 min, divided by logical cores |
| CPU while animating | No app-thread frames | Morph animations are Composition animations; no timers drive visual properties |
| CPU while System view visible | < 0.3% average | Same counter while the System view is open |
| CPU during a call | < 0.2% average | Same counter during a call, compact (the timer redraws once a second) |
| Cold start to first frame | < 150 ms | Log timestamp from `main` to first `Commit` |
| Release binary | < 6 MB | `target/release/nutch.exe` |
| Settings app | Not counted while closed. < 60 MB while open | Separate process |

## Workspace layout

```
nutch/
  Cargo.toml                (workspace)
  crates/
    nutch/                  bin: the island process (window, composition, input, scheduler)
    nutch-core/             lib: config types (serde + schemars), state store, messages, activity scheduler, pure logic. No Windows UI code; unit-testable.
    nutch-providers/        lib: one module per data source (wyndow, glazewm, komorebi, media, audio, power, network, bluetooth, language, stats, gpu, weather, claude, notifications, updates, tray, scripts, hooks)
    nutch-phone/            lib: the link to a phone: KDE Connect's protocol, pairing, files, and what they add up to. No Windows code; tested on any system.
    nutch-render/           lib: composition helpers (island visual, springs, surfaces, text/icon drawing, acrylic brush)
    nutch-settings/         bin: settings app (eframe/egui), edits the YAML
  docs/                     specs (this folder)
  tools/perf.ps1            budget measurement
```

Preferred crates (ask before adding others): `windows` (pinned version, only needed features), `serde`, `serde_yaml_ng` (serde_yaml is archived), `schemars`, `notify` (file watching, debounced), `ureq` (blocking HTTP, rustls), `tungstenite` (GlazeWM WebSocket), `log` + `simplelog` or `tracing` with a file sink, `eframe` (settings only), `nvml-wrapper` (optional, behind a feature). **No tokio** in the island process.

## Threads and data flow

```
provider threads ──typed Msg──► mpsc channel ──► DispatcherQueue.TryEnqueue ──► UI thread
                                                                   │
                                                         State store (nutch-core)
                                                                   │
                                                         Scheduler (activity queue)
                                                                   │
                                                  Composition tree updates + Commit
```

- **UI thread:** owns windows, the `Compositor`, all visuals, input. Runs a `DispatcherQueueController` created with `CreateDispatcherQueueController` (thread type `DQTYPE_THREAD_CURRENT`, apartment `DQTAT_COM_STA`) and a standard Win32 message loop.
- **Provider threads:** each provider owns at most one thread (or none, if its API calls back on its own threads). Providers never touch UI objects. They send `Msg` values.
- **No shared mutable state** across threads beyond channels.

### Provider contract (`nutch-core`)

```rust
pub trait Provider: Send {
    fn id(&self) -> &'static str;
    /// Start pushing Msg into `tx`. Must not block.
    fn start(&mut self, tx: Sender<Msg>, cfg: &ProviderConfig) -> Result<()>;
    /// Visibility hint so pollers can slow down or stop. Event providers may ignore it.
    fn set_demand(&mut self, demand: Demand); // Demand::{None, Background, Visible}
    fn stop(&mut self);
}
```

`Demand` drives polling: `None` = stopped, `Background` = slow history buffering only if the widget keeps history, `Visible` = the configured interval. The UI computes demand from which widgets are on screen.

## Window model

- One window **per monitor**, class `NutchIsland`, styles `WS_POPUP`, ex-styles `WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED` (layered only if needed for click-through; verify in the spike).
- Sized to the **maximum** island bounds (expanded size + shadow margin), centered at the top of the monitor work area **ignoring** the taskbar.
- Per-monitor DPI v2 (declared in the application manifest), handle `WM_DPICHANGED` and `WM_DISPLAYCHANGE`. Monitor add/remove recreates windows. A hidden top-level window (class `NutchController`) hears display changes and rebuilds all island windows 250 ms after the last one.
- **Hit-testing:** only the island's current shape catches the mouse. Proven in Phase 0: a window region on the island window also clips what Composition draws (shadow and shrinking morphs), and `WM_NCHITTEST` → `HTTRANSPARENT` only reaches windows of the same thread. So the island window is always click-through (`WS_EX_LAYERED | WS_EX_TRANSPARENT`) and each monitor has a second window, class `NutchHit`, shown at 1/255 opacity, that carries the `SetWindowRgn` region. The region is set to the **target** shape when a morph starts, with one exception: when the open island gets shorter under the pointer (the wheel moves to a smaller view, a notification goes), the region keeps its old bottom edge (`nutch_core::hit::held_bottom`) until the pointer leaves it, the island grows back to that edge or past it, or the island closes. It stays through later morphs that leave the island shorter than that edge, such as scrolling on to another small view, so the pointer is not left outside a shrunken island that would then close. The edge is only for a pointer that stays still or scrolls: a move or a press in the empty strip below the island lets it go, so clicks there reach the window underneath. Known trade-off: a press in the strip without moving first is spent letting go, and after letting go the island closes after `collapse_delay` unless the pointer reaches it again. `NutchHit` owns the island window, which keeps them together in the z-order.
- The wheel reaches the island because Windows scrolls the window under the pointer ("Scroll inactive windows", on by default). With that setting off, a never-focused window gets no wheel messages.
- Ghost mode toggles `WS_EX_TRANSPARENT` on the hit window.
- **Staying in front:** Windows orders always-on-top windows by who was raised last, so any topmost window shown or raised after ours covers the island for good. The hit and edge windows (the hit window brings the island window it owns) are put back at the top of the topmost band with `SetWindowPos(HWND_TOPMOST, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE)` when the foreground changes, when the taskbar is recreated, on unlock and display on, and when a hidden or stashed island comes back. No timer. When the window in front is itself topmost (a launcher, a quake terminal, a game, the lock screen) they stay below it unless they lost the flag. An island that shows nothing (hidden or stashed) is not raised, so it never covers a fullscreen app.
- Composition: `ICompositorDesktopInterop::CreateDesktopWindowTarget(hwnd, isTopmost=true)`.

## Island visual tree

```
DesktopWindowTarget.Root (ContainerVisual)
├── Shadow (SpriteVisual + DropShadow)      follows IslandRoot; mask = CompositionVisualSurface of the same rounded rect
└── IslandRoot (ContainerVisual)            Offset = centered, Size animated by spring
    ├── Surface (SpriteVisual)              solid glass.fallback
    ├── Acrylic (SpriteVisual)              cross-faded over Surface (motion.duration.base)
    │     Clip = CompositionGeometricClip(CompositionRoundedRectangleGeometry)  ← Size + CornerRadius animated
    ├── Stroke + Highlight (ShapeVisual)    1 px inset stroke, 1 px top highlight
    └── Content (ContainerVisual, same clip)
        ├── Layer.Compact
        ├── Layer.Activity
        └── Layer.Expanded
              ├── Pages (ContainerVisual, Offset.X animated)
              └── Indicator (dots)
```

- **Animated geometry:** `IslandRoot.Size`, `Offset.Y` and the clip's `CornerRadius` are driven by scalar springs (one per channel); `Offset.X` and the stroke geometry are expressions bound to them.
- **Notch shape:** the same rounded rectangle, extended above the screen edge by one radius so the window cuts off its top corners. Pill ↔ notch is therefore an ordinary spring morph. The outward flares are two small static path-geometry shapes hung on the sides, filled like the surface; they follow the body through expressions and scale up from their corner as the body rises past the screen edge.
- **Debug hotkeys** (debug builds only, global): F1 compact 360×36, F2 activity 400×44, F3 expanded 640×250, F4 notch/pill.
- **Acrylic:** `Compositor.CreateHostBackdropBrush()` (window sets `DWMWA_USE_HOSTBACKDROPBRUSH`) in one effect graph: Gaussian blur → saturation (color matrix) → composite with a flood of `glass.tint` and a tiled 128 px noise surface at `noise_opacity`. The effects are our own `IGraphicsEffect` + `IGraphicsEffectD2D1Interop` objects; this was proven to work from Rust in Phase 0. The solid `glass.fallback` shows when battery saver is on, transparency effects are off (`HKCU\...\Personalize\EnableTransparency = 0`), or the effect fails to build. On battery Windows can also stop feeding the host backdrop without saying so, and an existing window does not get it back, so the islands are made again 2.5 s after the charger is plugged or unplugged.
- **Sharp backdrop (themes with a lens, D48):** Windows blurs the host backdrop before anyone gets it, so it cannot bend crisply. `nutch-render/live.rs` takes DWM's own live picture of the screen behind the island instead, as Task View does, and gives it to the same effect graph through a `CompositionVisualSurface` that follows the island. DWM fixes the windows in that picture when asked, so it is asked again when top-level windows show, hide, minimize or come forward (`WindowWatch`, WinEvents, only while a picture is in use), and made to draw again then and when the window in front moves; a window in the background that grows by itself shows with the next change behind the island. The glass is drawn twice, soft for the middle and clear for the edge, and each ring of the lens is a scaled picture of both, so the effects do not run once per ring. DWM draws it all; no frame of the screen reaches this process, and it is let go of while the island is hidden or solid. It rests on undocumented parts of Windows: an interop `Compositor` that also is a DirectComposition device, and dwmapi.dll's exports 163 and 164. If a call fails the islands are made again on an ordinary compositor with the host backdrop, which does not keep up with new windows on the interop one. A note in `%LOCALAPPDATA%\nutch\live_glass.txt` is kept while the first calls run; found at a start, they are left alone until Nutch or dwmapi.dll has changed (`nutch/sharp.rs`). Other themes use the plain compositor and none of this.
- **Drawing device:** Direct3D 11 on the WARP rasterizer (the surfaces are tiny and static, and this keeps the GPU driver out of the process). Device removal and `RenderingDeviceReplaced` rebuild the island windows.
- **Springs:** `Compositor.CreateSpringVector2Animation()` / `CreateSpringScalarAnimation()`, with `DampingRatio` and `Period` from `tokens.yaml` (Composition's natural frequency is `1/Period` rad/s, measured in Phase 0). Starting a new animation on the same property retargets from the current value and velocity.
- **Concentric radii:** inner tiles use an `ExpressionAnimation` `outer.CornerRadius - padding`.
- **Text and icons:** `CompositionGraphicsDevice` from a D3D11/D2D device (`ICompositorInterop::CreateGraphicsDevice`), draw with `ICompositionDrawingSurfaceInterop::BeginDraw` using DirectWrite. Cache text layouts. Redraw only on content change. Grayscale antialiasing (ClearType needs an opaque surface). `display_lg`, `display_md` and `title` use the Display cut, the smaller styles the Text cut, as in the blueprint. Debug builds and `--features demo` show a placeholder clock and icon. Handle device lost (`RenderingDeviceReplaced`).

## Island state machine (`nutch-core`, pure)

States: `Hidden`, `Compact`, `Peek`, `Explain`, `DropTarget`, `Activity(kind)`, `Expanded(view_index)`, `Ghost`, `Stashed`.

| From | Event | To |
|---|---|---|
| Compact | pointer enter | Peek (start `hover_delay` timer) |
| Peek | timer fires | Expanded(last view) |
| Peek | pointer leave | Compact |
| Peek | timer fires, or a click, on the privacy dots | Explain |
| Explain | pointer leaves the dots' place / the island | Peek (start `hover_delay` timer) / Compact |
| Compact / Peek | click, open hotkey | Expanded |
| Expanded | pointer leave | (start `collapse_delay`) → Compact |
| Expanded | pointer re-enter before delay | stays Expanded |
| Expanded | Esc, click outside | Compact |
| Expanded | wheel | Expanded(next/prev, wraps) |
| Compact | wheel | stays, focuses the next or previous workspace (`nutch_core::workspaces::wheel`) of the island's monitor, or with Komorebi of the monitor `widgets.workspaces.wheel_monitor` names |
| Compact | activity arrives | Activity(kind) for its duration, then back |
| Activity | higher-priority activity | Activity(new), old one resumes if time remains |
| Compact, showing a popup to use (code, screenshot, finished timer) | pointer enter | stays; its time waits, and nothing takes its place while the pointer is on it |
| such a popup, pointer on it | it ends | Peek, which only a click opens |
| Expanded | activity arrives | stays Expanded; activity queued or dropped by its config |
| any visible | ghost modifier held while pointer over island, or drag over island | Ghost |
| Ghost | modifier released AND pointer left, or drag ended | previous |
| any | stash hotkey | Stashed; again → previous |
| Stashed | activity arrives | Activity(kind) for its duration, then Stashed |
| Stashed / Hidden | pointer hits top edge of that monitor | Peek |
| Compact / Peek / Stashed | file drag enters the catch zone | DropTarget |
| DropTarget | drag leaves the zone, or ends without a drop | previous |
| DropTarget | drop | Activity(shelf.added), then previous |
| Expanded | file drop | stays Expanded; file added |
| any | foreground fullscreen on that monitor | Hidden (unless per-app rule says Strip) |

The state machine is a pure function `(State, Event, Config) -> (State, Vec<Effect>)` with unit tests for every row above.

## Data sources

| Widget | API | Model |
|---|---|---|
| Workspaces (Wyndow) | Named pipe `\\.\pipe\wyndow`, one JSON line per message: `subscribe` to `focus_changed`, `workspace_activated`, `workspace_deactivated`, `workspace_updated`, `window_managed`, `window_unmanaged`, `layout_changed`, then `{"query":"monitors"}` after each (one at a time); `binding_mode_changed`, `paused_changed`, `scratchpad_toggled` and `config_reloaded` also pop up, as do `presel_changed` (subscribed on its own line, which an older Wyndow refuses) and a workspace whose queried `layout` changed (D45). Commands `{"command":"focus --workspace <name>"}` on a second connection | Push. Reconnect with backoff 1→30 s. With `wm: auto` it wins over the GlazeWM protocol Wyndow also serves. |
| Workspaces (GlazeWM) | GlazeWM IPC WebSocket `ws://localhost:6123`, `sub -e workspace_activated workspace_updated workspace_created workspace_deleted focus_changed`, query `query workspaces`; commands `command "focus --workspace <name>"` / `focus --next-workspace` / `--prev-workspace` | Push. Reconnect with backoff 1→30 s. Hide widget when offline. |
| Workspaces (Komorebi) | Named pipe `\\.\pipe\nutch-komorebi` subscribed with `AddSubscriberPipe`; each notification carries the whole state. Commands `FocusMonitorWorkspaceNumber` as JSON to `%LOCALAPPDATA%\komorebi\komorebi.sock` (AF_UNIX) | Push. Reconnect with backoff 1→30 s, and at once when `komorebi.sock` appears (`notify` on komorebi's folder while offline; while that folder does not exist and komorebi has never been seen, only the backoff, up to 60 s, so no busy folder is watched). One log line per outage at info. `widgets.workspaces.wm` picks the window manager. |
| Active window | `SetWinEventHook(EVENT_SYSTEM_FOREGROUND)` + `EVENT_OBJECT_NAMECHANGE` filtered to the foreground hwnd | Push |
| Fullscreen | Foreground window rect equals monitor rect and is not the desktop/shell; plus `SHQueryUserNotificationState` | Push (on foreground/location change) |
| Media | WinRT `GlobalSystemMediaTransportControlsSessionManager`: `CurrentSessionChanged`, `MediaPropertiesChanged`, `PlaybackInfoChanged`, `TimelinePropertiesChanged` | Push. Thumbnail decoded with WIC at display size only. |
| Volume / mic | Core Audio `IMMDeviceEnumerator`, `IAudioEndpointVolume::RegisterControlChangeNotify`, `IMMNotificationClient` for device changes; the default device is set with the undocumented `IPolicyConfig` | Push |
| App volumes | `IAudioSessionManager2` and `IAudioSessionEvents` of the default output, on the audio thread | Push, only while the output list is open |
| Do not disturb | Undocumented `IQuietHoursSettings`, changes on the `WNF_SHEL_QUIETHOURS_ACTIVE_PROFILE_CHANGED` state | Push |
| Radios | `Windows.Devices.Radios` `StateChanged` (Wi-Fi on the network thread, Bluetooth on its own) | Push |
| Power mode | `PowerGetEffectiveOverlayScheme` / `PowerSetActiveOverlayScheme`, reread on effective power mode notifications | Push |
| Brightness | WMI `WmiMonitorBrightnessEvent` (root\wmi) for internal panels | Push |
| External monitor brightness | DDC/CI through `dxva2` (`GetMonitorBrightness`, `SetMonitorBrightness`) on the brightness thread, tens of milliseconds a call; the internal panel's monitor from `QueryDisplayConfig` | Read when Controls opens and after a display change |
| Screenshots | `notify` on `FOLDERID_Screenshots` (or the configured folder); the thumbnail from the icon helper process | Push |
| Timer | Wall-clock end in `timer.json`; one one-shot `SetTimer` for the end, checked again on unlock, display on and clock change; `PlaySoundW` | Push |
| Battery / power | `RegisterPowerSettingNotification` (`GUID_BATTERY_PERCENTAGE_REMAINING`, `GUID_ACDC_POWER_SOURCE`, `GUID_POWER_SAVING_STATUS`), `GetSystemPowerStatus`, WinRT `Battery.AggregateBattery.ReportUpdated` for watts | Push |
| Wi-Fi | `WlanRegisterNotification` (ACM + MSM), `WlanQueryInterface` for SSID/signal | Push |
| Network status | WinRT `NetworkInformation.NetworkStatusChanged` | Push |
| Traffic | `GetIfTable2` deltas | Poll 1 s, only while visible |
| Bluetooth | `DevCreateObjectQuery` for connected endpoints, Classic and LE, with the filter of `BluetoothDevice.GetDeviceSelectorFromConnectionStatus(Connected)` (a `DeviceWatcher` parses it as text, which loads Windows Search's language libraries for ~4 MB); the same kind of query for paired and nearby devices, only while the device list is open; radio state via `Radio.GetRadiosAsync` + `StateChanged` | Push |
| Keyboard language | Foreground thread `GetKeyboardLayout(GetWindowThreadProcessId(fg))` re-read on foreground change, on `EVENT_OBJECT_FOCUS`, on the shell hook and after a modifier release seen by raw input (read-only); list via `GetKeyboardLayoutList` | Push-ish (event triggered reads) |
| CPU / RAM | `GetSystemTimes`, `GlobalMemoryStatusEx` | Poll 2 s while visible; 5 s background history buffer |
| GPU | PDH `\GPU Engine(*)\Utilization Percentage` summed per adapter LUID; `\GPU Adapter Memory(*)\Dedicated Usage`; temp via NVML when present; other adapters' temp and fan via `D3DKMTQueryAdapterInfo(KMTQAITYPE_ADAPTERPERFDATA)` on a handle from `D3DKMTOpenAdapterFromLuid`, open only while the view is. All of it in a helper process (`nutch.exe --gpu-helper`) that lives only while the view is open, since NVML never gives its ~13 MB back, nor PDH its ~5 | Poll 2 s while visible only |
| Disk | `GetDiskFreeSpaceExW` for configured volumes | Every 60 s while visible |
| Weather | Open-Meteo forecast + geocoding, `ureq` | Every 10 min; paused when locked/screen off |
| Claude usage | See D14 | Every 60 s, cache 120 s on disk; status page `https://status.claude.com/api/v2/status.json` optional |
| Notifications | `UserNotificationListener`; `NotificationChanged`, else (Windows refuses it to desktop apps) the undocumented `WNF_SHEL_NOTIFICATIONS` states, as YASB. Icons the shell draws (here and in the Apps view) come from a helper process (`nutch.exe --icon-helper`) that ends with the last one, since the shell keeps ~3 MB | Push |
| Nutch's own updates | One GET of GitHub's `releases/latest`; the installer is streamed to `%LOCALAPPDATA%\nutch\cache\setup`, checked with SHA-256 and run silently (D57) | 24 h, background thread; while one waits, whether anyone is there is looked at every 10 min and when the session locks |
| Updates | `winget upgrade` / `scoop status` parsing; Windows Update via `Microsoft.Update.Session` COM `IUpdateSearcher::Search("IsInstalled=0")`, in a helper process (`nutch.exe --windows-update-helper`) that ends with the answer, so the island never loads the agent | 4 h / 4 h / 24 h, background thread |
| Tray | A `WH_CALLWNDPROC` hook of our own on Explorer's taskbar thread copies `Shell_NotifyIcon` messages to a hidden window (D33); clicks go back through each icon's callback message | Push |
| Open apps | `EnumWindows` filtered by the taskbar's rule (`nutch_core::apps::is_app`, as YASB's taskbar widget: cloaked windows kept, preloaded packaged apps on no virtual desktop left out), monitor by `MonitorFromWindow`, icon by the window's `System.AppUserModel.ID` or executable, kept between visits for windows still open; listed again 60 ms after the shell hook (`RegisterShellHookWindow`) or a `SetWinEventHook` event (show/hide, cloak/uncloak, minimize) on a top-level window; komorebi's state gives the workspace of each tiled window | Push, only while the Apps view is on screen; leaving it asks the thread to end without waiting for it |
| File shelf | OLE `IDropTarget` on `NutchHit` (region grown to the catch zone only during a drag); drag out with `SHCreateDataObject` + `SHDoDragDrop`; tiles via `IShellItemImageFactory` | Push (drag events) |
| Phone | KDE Connect's protocol: UDP 1716 to be found, TCP 1716 to 1764 with TLS on both ends' own certificates, files over connections of their own (`nutch-phone`); `NotifyUnicastIpAddressChange` to look again when the network changes; `AddClipboardFormatListener` only while a phone is in reach. The settings app links phones through the island: JSON in `WM_COPYDATA` both ways (`nutch_core::phone_desk`) | Push. Blocking threads, no timers but TCP keep-alive while linked; nothing runs until a phone is paired |
| Claude Code sessions | Claude Code hooks → `POST /claude` on the hook endpoint; client pid via `GetExtendedTcpTable` | Push |
| Calls | `IAudioSessionManager2::RegisterSessionNotification` + `IAudioSessionEvents` per active capture endpoint; pid → exe (walking up from `msedgewebview2.exe`) | Push |
| iPhone notifications | Apple's Notification Center Service: `BluetoothLEDevice` and GATT notifications, a `DeviceWatcher` for paired devices, `GattSession.MaintainConnection` for iPhones (`nutch-providers::iphone`; the bytes are read in `nutch_phone::ancs`) | Push. One thread, only with `widgets.phone.iphone` on |
| Camera and microphone use | Camera: `MFCreateSensorActivityMonitor` (needs `MFStartup`), processes whose streaming state is on; microphone: the active capture sessions of the Calls row; pid → exe (walking up from `msedgewebview2.exe`) → package name and logo | Push |
| Default audio device | `IMMDeviceEnumerator`; switching via `IPolicyConfig` (D29) | Push + command |

All timers pause when the session is locked or the display is off (`WTSRegisterSessionNotification`, `GUID_CONSOLE_DISPLAY_STATE`).

## YASB parity map

| YASB widget | Compact | Expanded view | Activity |
|---|---|---|---|
| glazewm_workspaces | Left: dots, active dot wide | Home: (optional) workspace list | Workspace switch pulse |
| claude_usage | Right: ring (5 h); right-click toggles 7 d | System: 5 h, 7 d, per-model weekly, reset times | Thresholds (default 80, 95) |
| active_window | Optional slot | Home: title, exe, class | none |
| clock | Center | Home: calendar | none (timers later) |
| open_meteo | none by default | Home: weather tile + hourly | none |
| media | Replaces left slot while playing | Home: art, title, artist, scrubber, controls | Track change |
| systray | none | Tray view | none |
| wifi, bluetooth | Right: icons | Controls: toggles, lists | BT connect/disconnect |
| cpu, memory, gpu0, gpu1, disk, traffic | Optional ring | System view: stat tiles with sparklines | High usage (opt-in) |
| language | Right: code, only when not default | Controls: layout list | Layout switched |
| battery | Right: percent | Controls: watts, time remaining, power mode | Plug/unplug, low battery |
| notifications | Badge dot | Inbox view | Toast-style activity |
| update_check | Badge dot | Inbox: counts per source, "Update all" | Daily summary |
| control_center, volume, microphone, power_menu | none | Controls view | Volume/brightness/mic HUD |

## Known risks

- **Systray hosting** has no public API. YASB intercepts `Shell_TrayWnd` messages. Needs a research issue before implementation.
- **Notifications** need package identity (sparse MSIX) and user consent. An install by the setup program starts without the identity; the Inbox offers to register it (D44).
- **Host backdrop + custom blur from Rust** has few examples. The Phase 0 spike must prove it, or choose the fallback (system backdrop on a shaped window).
- **GPU temperature/VRAM** is vendor-specific.
