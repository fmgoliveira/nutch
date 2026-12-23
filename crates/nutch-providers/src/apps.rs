//! The open app windows for the Apps view, as the taskbar would list them.
//!
//! Runs only while the view is on screen. The windows are listed once when it
//! comes up, then listed again shortly after the shell hook (a window created,
//! closed, activated, renamed or moved to another monitor) or a window event
//! (shown, hidden, cloaked, uncloaked, minimized, restored) says something
//! changed. Nothing is asked on a timer.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

use nutch_core::apps::{Apps, Facts, OpenWindow, is_app, premultiplied};
use nutch_core::msg::Msg;
use nutch_core::provider::{Demand, Provider, ProviderConfig, Result};
use nutch_core::store::Pixels;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MONITORINFOEXW, MonitorFromWindow,
};
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    GetCurrentProcessId, GetCurrentThreadId, OpenProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::{IVirtualDesktopManager, VirtualDesktopManager};
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, CreateWindowExW, DefWindowProcW, DeregisterShellHookWindow, DestroyWindow,
    DispatchMessageW, EVENT_OBJECT_CLOAKED, EVENT_OBJECT_HIDE, EVENT_OBJECT_SHOW,
    EVENT_OBJECT_UNCLOAKED, EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART, EnumWindows,
    GA_ROOT, GW_OWNER, GWL_EXSTYLE, GetAncestor, GetClassNameW, GetForegroundWindow, GetMessageW,
    GetPropW, GetWindow, GetWindowLongPtrW, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
    IsWindowVisible, KillTimer, MSG, OBJID_WINDOW, PM_NOREMOVE, PeekMessageW, PostThreadMessageW,
    RegisterClassW, RegisterShellHookWindow, RegisterWindowMessageW, SetTimer,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_QUIT, WM_TIMER, WM_USER, WNDCLASSW,
    WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{BOOL, GUID, PCWSTR, PWSTR, w};

use crate::icon_helper::Shell;

/// Events often come in bursts; the list is made once they settle.
const SETTLE_MS: u32 = 60;
const TIMER: usize = 1;

/// Icons by app id or executable path. Kept by the provider, so that a new
/// visit to the view does not extract them again; only the icons of windows
/// still open are kept.
type Icons = HashMap<String, Option<Arc<Pixels>>>;

/// The thread's state, reached from the window procedure and the event hook.
struct Host {
    tx: Sender<Msg>,
    window: HWND,
    side: u32,
    /// The windows in the order first seen, so that they keep their places.
    order: Vec<isize>,
    icons: Arc<Mutex<Icons>>,
    desktops: Option<IVirtualDesktopManager>,
    last: Option<Arc<Apps>>,
    pending: bool,
    /// The provider's count of starts and stops, and the value it had when
    /// this thread started: once they differ, the thread is on its way out
    /// and reports nothing more.
    generation: Arc<AtomicU64>,
    mine: u64,
}

/// The registered `SHELLHOOK` message; the same number in every thread.
static SHELL: AtomicU32 = AtomicU32::new(0);

thread_local! {
    static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
    /// Something changed while a listing was under way.
    static MISSED: Cell<bool> = const { Cell::new(false) };
}

/// A window's text, as long as `buffer` allows.
fn text(read: impl FnOnce(&mut [u16]) -> i32) -> String {
    let mut buffer = [0u16; 256];
    let length = read(&mut buffer).clamp(0, buffer.len() as i32) as usize;
    String::from_utf16_lossy(&buffer[..length])
}

/// The full path of the executable that owns `window`.
fn path_of(process: u32) -> Option<String> {
    let mut name = [0u16; 512];
    let mut length = name.len() as u32;
    // SAFETY: a buffer with its length; the handle is closed.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
        let found = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(name.as_mut_ptr()),
            &mut length,
        );
        let _ = CloseHandle(handle);
        found.ok()?;
    }
    Some(String::from_utf16_lossy(&name[..length as usize]))
}

/// The application user model id the shell keeps for `window`, if any:
/// packaged apps and programs that set one, which the taskbar groups by.
fn app_id(window: HWND) -> Option<String> {
    // SAFETY: the value is cleared and the string freed after their copies.
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(window).ok()?;
        let mut value = store.GetValue(&PKEY_AppUserModel_ID).ok()?;
        let text = PropVariantToStringAlloc(&value).ok();
        let _ = PropVariantClear(&mut value);
        let text = text?;
        let id = text.to_string().ok();
        CoTaskMemFree(Some(text.0.cast()));
        id.filter(|id| !id.is_empty())
    }
}

/// The device name of the monitor most of `window` is on.
fn device_of(window: HWND) -> String {
    let mut info = MONITORINFOEXW {
        monitorInfo: MONITORINFO {
            cbSize: size_of::<MONITORINFOEXW>() as u32,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: a structure of the size it says.
    let found = unsafe {
        let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(monitor, (&raw mut info).cast()).as_bool()
    };
    if !found {
        return String::new();
    }
    let length = info.szDevice.iter().position(|&c| c == 0).unwrap_or(32);
    String::from_utf16_lossy(&info.szDevice[..length])
}

fn cloaked(window: HWND) -> bool {
    let mut cloaked = 0u32;
    // SAFETY: a value of the size given.
    let _ = unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        )
    };
    cloaked != 0
}

/// One window found while listing.
struct Found {
    window: HWND,
    title: String,
    process: u32,
    path: String,
}

impl Host {
    /// What the filter needs of `window`, or `None` for windows the cheap
    /// checks already rule out.
    fn found(&self, window: HWND, own: u32, paths: &mut HashMap<u32, String>) -> Option<Found> {
        // SAFETY: each call accepts any window handle.
        unsafe {
            if !IsWindowVisible(window).as_bool() {
                return None;
            }
            let ex = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32;
            if ex & WS_EX_TOOLWINDOW.0 != 0 {
                return None;
            }
            let title = text(|buffer| GetWindowTextW(window, buffer));
            if title.trim().is_empty() {
                return None;
            }
            let mut process = 0;
            GetWindowThreadProcessId(window, Some(&mut process));
            if process == own {
                return None;
            }
            let path = paths
                .entry(process)
                .or_insert_with(|| path_of(process).unwrap_or_default())
                .clone();
            let name = path.rsplit('\\').next().unwrap_or_default().to_owned();
            let cloaked = cloaked(window);
            let on_no_desktop = cloaked
                && name.eq_ignore_ascii_case("ApplicationFrameHost.exe")
                && self.desktops.as_ref().is_some_and(|desktops| {
                    match desktops.GetWindowDesktopId(window) {
                        Ok(id) => id == GUID::zeroed(),
                        Err(_) => true,
                    }
                });
            let facts = Facts {
                top_level: GetAncestor(window, GA_ROOT) == window,
                visible: true,
                title: title.clone(),
                has_owner: GetWindow(window, GW_OWNER).is_ok_and(|owner| !owner.is_invalid()),
                app_window: ex & WS_EX_APPWINDOW.0 != 0,
                tool_window: false,
                no_activate: ex & WS_EX_NOACTIVATE.0 != 0,
                deleted: !GetPropW(window, w!("ITaskList_Deleted")).is_invalid(),
                cloaked,
                on_no_desktop,
                class: text(|buffer| GetClassNameW(window, buffer)),
                process: name,
            };
            is_app(&facts).then_some(Found {
                window,
                title,
                process,
                path,
            })
        }
    }

    /// The icon of a window, from the cache or made now. `used` collects the
    /// keys of the icons still needed.
    fn icon(
        &mut self,
        found: &Found,
        used: &mut HashSet<String>,
        shell: &mut Shell,
    ) -> Option<Arc<Pixels>> {
        let id = app_id(found.window);
        let key = id.clone().unwrap_or_else(|| found.path.clone());
        if key.is_empty() {
            return None;
        }
        used.insert(key.clone());
        let cached = self
            .icons
            .lock()
            .ok()
            .and_then(|icons| icons.get(&key).cloned());
        if let Some(icon) = cached {
            return icon;
        }
        // Made without holding the lock.
        let side = self.side;
        let made = match &id {
            Some(id) => shell
                .of_app(id, side)
                .or_else(|_| shell.of_path(&found.path, side)),
            None => shell.of_path(&found.path, side),
        };
        if let Err(err) = &made {
            log::debug!("apps: no icon for process {}: {err}", found.process);
        }
        let icon = made.ok().map(|pixels| Arc::new(premultiplied(pixels)));
        if let Ok(mut icons) = self.icons.lock() {
            icons.insert(key, icon.clone());
        }
        icon
    }

    /// Lists the windows again and reports them if anything changed.
    fn refresh(&mut self) {
        let mut handles: Vec<HWND> = Vec::new();
        // SAFETY: the callback only uses the context during this call.
        let _ = unsafe { EnumWindows(Some(collect), LPARAM(&raw mut handles as isize)) };
        // SAFETY: no preconditions.
        let own = unsafe { GetCurrentProcessId() };
        let mut paths = HashMap::new();
        let found: Vec<Found> = handles
            .into_iter()
            .filter_map(|window| self.found(window, own, &mut paths))
            .collect();
        // Known windows keep their places; new ones come last, the ones
        // further back first (the list comes front to back).
        self.order
            .retain(|handle| found.iter().any(|f| f.window.0 as isize == *handle));
        for f in found.iter().rev() {
            let handle = f.window.0 as isize;
            if !self.order.contains(&handle) {
                self.order.push(handle);
            }
        }
        let mut windows = Vec::with_capacity(found.len());
        let mut used = HashSet::new();
        let mut shell = Shell::default();
        for &handle in &self.order.clone() {
            let Some(f) = found.iter().find(|f| f.window.0 as isize == handle) else {
                continue;
            };
            windows.push(OpenWindow {
                handle,
                title: f.title.clone(),
                device: device_of(f.window),
                // SAFETY: any window handle is accepted.
                minimized: unsafe { IsIconic(f.window) }.as_bool(),
                icon: self.icon(f, &mut used, &mut shell),
            });
        }
        // SAFETY: no preconditions.
        let front = unsafe { GetForegroundWindow() }.0 as isize;
        let apps = Apps {
            active: windows.iter().any(|w| w.handle == front).then_some(front),
            windows,
        };
        // Icons of windows that closed are let go.
        if let Ok(mut icons) = self.icons.lock() {
            icons.retain(|key, _| used.contains(key));
        }
        let current = self.generation.load(Ordering::SeqCst) == self.mine;
        if current && self.last.as_deref() != Some(&apps) {
            let apps = Arc::new(apps);
            self.last = Some(apps.clone());
            // Fails only on shutdown.
            let _ = self.tx.send(Msg::Apps(apps));
        }
        // What happened meanwhile is looked at again.
        if MISSED.replace(false) {
            self.soon();
        }
    }

    /// Lists again once events stop coming.
    fn soon(&mut self) {
        if self.pending {
            return;
        }
        // SAFETY: a timer on our own window.
        self.pending = unsafe { SetTimer(Some(self.window), TIMER, SETTLE_MS, None) } != 0;
        if !self.pending {
            self.refresh();
        }
    }
}

unsafe extern "system" fn collect(window: HWND, context: LPARAM) -> BOOL {
    // SAFETY: the context is the list `refresh` is waiting on.
    let windows = unsafe { &mut *(context.0 as *mut Vec<HWND>) };
    windows.push(window);
    true.into()
}

unsafe extern "system" fn event(
    _hook: HWINEVENTHOOK,
    _event: u32,
    window: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    // Only whole top-level windows matter.
    if object != OBJID_WINDOW.0 || child != CHILDID_SELF as i32 || window.is_invalid() {
        return;
    }
    // SAFETY: any window handle is accepted.
    if unsafe { GetAncestor(window, GA_ROOT) } != window {
        return;
    }
    HOST.with(|host| match host.try_borrow_mut() {
        Ok(mut host) => {
            if let Some(host) = host.as_mut() {
                host.soon();
            }
        }
        // A listing is under way; it looks again when done.
        Err(_) => MISSED.set(true),
    });
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let shell = SHELL.load(Ordering::Relaxed);
    let handled = HOST.with(|host| {
        let Ok(mut host) = host.try_borrow_mut() else {
            // A listing is under way; it looks again when done.
            if message == shell {
                MISSED.set(true);
            }
            return None;
        };
        let host = host.as_mut()?;
        if message == shell {
            host.soon();
            return Some(LRESULT(0));
        }
        if message == WM_TIMER && wparam.0 == TIMER {
            // SAFETY: this countdown fires once.
            let _ = unsafe { KillTimer(Some(window), TIMER) };
            host.pending = false;
            host.refresh();
            return Some(LRESULT(0));
        }
        None
    });
    match handled {
        Some(result) => result,
        // SAFETY: the default handling of a message for our own window.
        None => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

/// The window events that can change the list, in ranges.
const EVENTS: [(u32, u32); 3] = [
    (EVENT_OBJECT_SHOW, EVENT_OBJECT_HIDE),
    (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
    (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
];

/// What a listing thread starts with.
struct Start {
    tx: Sender<Msg>,
    side: u32,
    icons: Arc<Mutex<Icons>>,
    generation: Arc<AtomicU64>,
    mine: u64,
}

fn run(start: Start, ready: &Sender<u32>) -> Result<()> {
    // SAFETY: a single-threaded apartment for the shell's icons, left at the
    // end of this function.
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
    // The thread's message queue exists from here on, so that a quit posted
    // as soon as the caller has the id is not lost.
    let mut message = MSG::default();
    // SAFETY: a valid out pointer; nothing is taken off the queue.
    let _ = unsafe { PeekMessageW(&mut message, None, WM_USER, WM_USER, PM_NOREMOVE) };
    // SAFETY: no preconditions.
    let _ = ready.send(unsafe { GetCurrentThreadId() });
    // SAFETY: a class and a hidden window of our own, destroyed before the
    // thread ends.
    let window = unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance.into(),
            lpszClassName: w!("NutchAppsHost"),
            ..Default::default()
        };
        // Fails when a restarted provider registered it before, which is fine.
        RegisterClassW(&class);
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("NutchAppsHost"),
            PCWSTR::null(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )?
    };
    // SAFETY: a static name.
    let shell = unsafe { RegisterWindowMessageW(w!("SHELLHOOK")) };
    SHELL.store(shell, Ordering::Relaxed);
    // SAFETY: our own window.
    if !unsafe { RegisterShellHookWindow(window) }.as_bool() {
        log::warn!("apps: no shell hook; the list only updates on reopening");
    }
    let hooks: Vec<HWINEVENTHOOK> = EVENTS
        .iter()
        .filter_map(|&(first, last)| {
            // SAFETY: the callback lives as long as the program; the hook is
            // removed before the thread ends.
            let hook = unsafe {
                SetWinEventHook(
                    first,
                    last,
                    None,
                    Some(event),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                )
            };
            if hook.is_invalid() {
                log::warn!("apps: SetWinEventHook {first:#x} failed");
                return None;
            }
            Some(hook)
        })
        .collect();
    // SAFETY: an in-process COM object; without it, preloaded packaged apps
    // may show.
    let desktops = unsafe { CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_ALL) }.ok();
    HOST.with_borrow_mut(|host| {
        *host = Some(Host {
            tx: start.tx,
            window,
            side: start.side,
            order: Vec::new(),
            icons: start.icons,
            desktops,
            last: None,
            pending: false,
            generation: start.generation,
            mine: start.mine,
        });
        if let Some(host) = host {
            host.refresh();
        }
    });
    // SAFETY: the usual loop of this thread's messages.
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        unsafe { DispatchMessageW(&message) };
    }
    for hook in hooks {
        // SAFETY: removes a hook made above.
        let _ = unsafe { UnhookWinEvent(hook) };
    }
    HOST.with_borrow_mut(|host| *host = None);
    // SAFETY: our own window, and the apartment entered above.
    unsafe {
        let _ = DeregisterShellHookWindow(window);
        let _ = DestroyWindow(window);
        if com {
            CoUninitialize();
        }
    }
    Ok(())
}

/// A listing thread.
struct Worker {
    id: u32,
    handle: thread::JoinHandle<()>,
}

impl Worker {
    /// Asks the thread to end; it cleans up by itself.
    fn quit(&self) {
        // SAFETY: ends that thread's message loop, whose queue exists before
        // its id is known.
        if let Err(err) = unsafe { PostThreadMessageW(self.id, WM_QUIT, WPARAM(0), LPARAM(0)) } {
            log::debug!("apps: cannot end the thread yet: {err}");
        }
    }
}

/// Follows the open windows while its demand is [`Demand::Visible`].
///
/// Leaving the view never waits for the thread: it is asked to end and joined
/// later, when the view opens again or the provider stops.
pub struct AppsProvider {
    side: u32,
    tx: Option<Sender<Msg>>,
    icons: Arc<Mutex<Icons>>,
    generation: Arc<AtomicU64>,
    thread: Option<Worker>,
    /// Threads asked to end, not yet joined.
    ending: Vec<Worker>,
}

impl AppsProvider {
    /// `side` is the size the icons are shown at, in pixels.
    pub fn new(side: u32) -> Self {
        Self {
            side,
            tx: None,
            icons: Arc::default(),
            generation: Arc::default(),
            thread: None,
            ending: Vec::new(),
        }
    }

    /// Joins the threads that have ended; asks the others again.
    fn reap(&mut self) {
        for worker in std::mem::take(&mut self.ending) {
            if worker.handle.is_finished() {
                let _ = worker.handle.join();
            } else {
                worker.quit();
                self.ending.push(worker);
            }
        }
    }

    fn begin(&mut self) {
        self.reap();
        let (Some(tx), None) = (self.tx.clone(), &self.thread) else {
            return;
        };
        let start = Start {
            tx,
            side: self.side,
            icons: self.icons.clone(),
            generation: self.generation.clone(),
            mine: self.generation.fetch_add(1, Ordering::SeqCst) + 1,
        };
        let (ready, started) = mpsc::channel();
        let spawned = thread::Builder::new().name("apps".into()).spawn(move || {
            if let Err(err) = run(start, &ready) {
                log::warn!("apps: {err}");
            }
        });
        let handle = match spawned {
            Ok(handle) => handle,
            Err(err) => return log::warn!("apps: {err}"),
        };
        match started.recv() {
            Ok(id) => self.thread = Some(Worker { id, handle }),
            // It ended before it could say; nothing is left to stop.
            Err(err) => log::warn!("apps: {err}"),
        }
    }

    fn end(&mut self) {
        let Some(worker) = self.thread.take() else {
            return;
        };
        // From now on the thread reports nothing; the pictures are let go
        // while nobody looks.
        self.generation.fetch_add(1, Ordering::SeqCst);
        if let Some(tx) = &self.tx {
            let _ = tx.send(Msg::Apps(Arc::new(Apps::default())));
        }
        worker.quit();
        self.ending.push(worker);
    }
}

impl Provider for AppsProvider {
    fn id(&self) -> &'static str {
        "apps"
    }

    fn start(&mut self, tx: Sender<Msg>, _: &ProviderConfig) -> Result<()> {
        self.tx = Some(tx);
        Ok(())
    }

    fn set_demand(&mut self, demand: Demand) {
        match demand {
            Demand::Visible => self.begin(),
            Demand::None | Demand::Background => self.end(),
        }
    }

    fn stop(&mut self) {
        self.end();
        // On the way out, waiting is fine.
        for worker in self.ending.drain(..) {
            worker.quit();
            let _ = worker.handle.join();
        }
    }
}
