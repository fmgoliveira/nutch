# Hosting system tray icons (T38)

Windows has no public API to read or host other applications' notification area icons.
This note compares the ways around that and recommends one for the Tray view (T39).

## How tray icons reach the taskbar

`Shell_NotifyIconW` does not talk to a service. Inside the calling application, shell32
looks up the window of class `Shell_TrayWnd` and sends it `WM_COPYDATA` with `dwData == 1`.
The payload is a signature, the operation (`NIM_ADD`, `NIM_MODIFY`, `NIM_DELETE`,
`NIM_SETVERSION`) and a `NOTIFYICONDATA` whose handles are 32 bits wide. It carries all a
host needs: the owner window, the id or GUID, the callback message, the icon and the tooltip.
Whoever sees these messages can draw the icons and click them.

Clicking is the easy half and uses documented calls only: `AllowSetForegroundWindow` for the
owner's process, then `SendNotifyMessageW(owner, uCallbackMessage, ...)` with the mouse
message, plus `NIN_SELECT` or `NIN_CONTEXTMENU` for icons that set version 4.

Icons that already exist are collected by broadcasting the registered `TaskbarCreated`
message, which makes well-behaved applications add their icon again.

## What YASB does

Read from `amnweb/yasb`, `src/core/widgets/services/systray/`. Your config has
`use_hook: true`.

- **Hook (default).** A small C++ DLL is loaded into Explorer with
  `SetWindowsHookExW(WH_GETMESSAGE)` on the taskbar's thread. It subclasses the real
  `Shell_TrayWnd`, copies every tray `WM_COPYDATA` (with the icon's pixels) down a named
  pipe, and passes the message on untouched. A watchdog thread waits on a mutex held by
  YASB; when YASB exits or crashes, the DLL restores the window procedure and unloads.
  It injects again after Explorer restarts.
- **Monitor (fallback).** YASB creates its own window of class `Shell_TrayWnd` and keeps it
  above the real one with `SetWindowPos` from a **100 ms timer**, so that
  `FindWindow` returns it first. It receives the messages and forwards them to Explorer.
  YASB's own documentation says it has many compatibility problems.

YASB documents two limits that apply to both: applications that ignore `TaskbarCreated`
(NVIDIA App is the named case) are missing until they restart, and a few (Epic Games
Launcher) ignore clicks if they were running before the host.

## Options

### A. Explorer hook, in Rust

The same design as YASB's hook: a `cdylib` crate of our own (`nutch-trayhook`, only the
`windows` crate, no new dependency), loaded into Explorer, forwarding over a named pipe to a
provider thread in the island.

- **Coverage:** every icon YASB shows today, with left, right, middle and double click.
- **Cost:** event driven, no timer. Idle CPU in the island is nil apart from applications
  that animate their icon. Memory is about 4 KB of pixels per icon plus one blocked thread,
  so under 0.5 MB for 30 icons (estimate, to be measured). Explorer gains one small DLL.
- **Risks:**
  - A fault in the DLL takes Explorer down. The DLL must stay tiny, copy and forward only,
    and never block Explorer (bounded pipe writes).
  - Security software may flag an unsigned program that injects into Explorer. Defender
    already quarantined a patched measurement build of Nutch on this PC. If it flags this,
    the answer is to stop, not to work around it.
  - The message layout is undocumented. It has been stable for many Windows releases, but
    nothing promises it. A change would empty the view rather than break the island.
  - The DLL stays locked while Explorer holds it, which updates and uninstall must handle.

### A2. Our own `Shell_TrayWnd`, without injection

YASB's fallback. No DLL, but it needs the 100 ms timer (10 wake-ups a second, against the
no-polling rule), it competes with Explorer and any other tray host for the z-order, and it
sits in the path of every tray message: if it hangs, other applications' calls hang with it.
Not recommended.

### B. A button that opens Windows' own overflow

The Tray view would be a single button that opens the taskbar's hidden-icons flyout, through
UI Automation on the chevron.

- **Coverage:** opens Windows' flyout next to the taskbar, not icons inside the island. It
  does not meet T39's acceptance criteria. With the taskbar auto-hidden the flyout may need
  the taskbar to show first (not tested).
- **Cost and risk:** nothing at idle, no injection. Breaks only if the taskbar's UI
  Automation tree changes.

### C. Other approaches

- **`ITrayNotify` (undocumented COM).** Reports icons with owner window, id, tooltip and
  icon, but not the callback message, so clicks cannot be forwarded reliably. Not tested
  here.
- **`HKCU\Control Panel\NotifyIconSettings`.** Windows 11 lists known icons with their
  executable and a snapshot image. It does not say which are live and cannot be clicked.
- **UI Automation of the taskbar.** Visible icons can be invoked, but there are no icon
  images and overflow icons exist only while the flyout is open.
- **Reading the old toolbar windows** (`ToolbarWindow32`) does not work: the Windows 11
  taskbar is XAML.

## Recommendation

**A, the Explorer hook**, written in Rust, off by one switch (`widgets.tray.hook`, default
on), loaded only when some profile lists the Tray view. It is the only option that shows all
icons in the island and forwards clicks without polling. With the switch off, the view
shows the button of option B.

If an injected DLL in Explorer is not acceptable, choose B and change T39 to match.
