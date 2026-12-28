//! The notification area of other applications (D33). A hook of our own
//! (`nutch_trayhook.dll`) in Explorer copies their messages to a hidden window
//! on this provider's thread; applications already running are asked to add
//! their icons again.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::mpsc::{self, Sender};
use std::thread;

use nutch_core::msg::Msg;
use nutch_core::provider::{Demand, Provider, ProviderConfig, Result};
use nutch_core::store::Pixels;
use nutch_core::tray::{Area, CONTEXT_MENU, Icon, SELECT, click, parse};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
    DeleteDC, DeleteObject, SelectObject,
};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::System::Threading::{
    GetCurrentThreadId, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, CreateWindowExW, DI_MASK, DI_NORMAL, DefWindowProcW, DestroyWindow,
    DispatchMessageW, DrawIconEx, FindWindowExW, GetCursorPos, GetMessageW,
    GetWindowThreadProcessId, HHOOK, HICON, HOOKPROC, HWND_BROADCAST, IsWindow, KillTimer, MSG,
    PostThreadMessageW, RegisterClassW, RegisterWindowMessageW, SendNotifyMessageW, SetTimer,
    SetWindowsHookExW, UnhookWindowsHookEx, WH_CALLWNDPROC, WM_COPYDATA, WM_LBUTTONDBLCLK,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_NULL, WM_QUIT, WM_RBUTTONDOWN,
    WM_RBUTTONUP, WM_TIMER, WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{HSTRING, PCSTR, PCWSTR, PWSTR, w};

/// The mark the hook puts on its copies.
const MARK: usize = 0x4E54_5259;
/// Icons that animate are passed on no faster than this.
const SETTLE_MS: u32 = 150;
const TIMER: usize = 1;

/// What a click on an icon is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Left,
    Double,
    Right,
    Middle,
}

/// The process that owns the window of `icon`.
pub fn process_of(icon: &Icon) -> u32 {
    let mut process = 0;
    // SAFETY: valid out pointer.
    unsafe { GetWindowThreadProcessId(HWND(icon.window as usize as *mut _), Some(&mut process)) };
    process
}

/// Tells the application of `icon` about a click, as the taskbar would.
pub fn press(icon: &Icon, press: Press) {
    if icon.callback == 0 {
        return;
    }
    let window = HWND(icon.window as usize as *mut _);
    let mut messages = match press {
        Press::Left => vec![WM_LBUTTONDOWN, WM_LBUTTONUP],
        Press::Double => vec![WM_LBUTTONDBLCLK, WM_LBUTTONUP],
        Press::Right => vec![WM_RBUTTONDOWN, WM_RBUTTONUP],
        Press::Middle => vec![WM_MBUTTONDOWN, WM_MBUTTONUP],
    };
    // Newer behavior also hears what the click meant; so does an icon that
    // never told us its behavior.
    if icon.version.is_none_or(|version| version >= 3) {
        match press {
            Press::Left => messages.push(SELECT),
            Press::Right => messages.push(CONTEXT_MENU),
            _ => {}
        }
    }
    let mut pointer = POINT::default();
    // SAFETY: valid out pointers; the messages carry numbers, not pointers,
    // and a window that has gone makes them fail harmlessly.
    unsafe {
        let _ = GetCursorPos(&mut pointer);
        let mut process = 0;
        GetWindowThreadProcessId(window, Some(&mut process));
        // So that the menu or window it opens may come to the front.
        let _ = AllowSetForegroundWindow(process);
        for (wparam, lparam) in click(icon, &messages, (pointer.x, pointer.y)) {
            if let Err(err) =
                SendNotifyMessageW(window, icon.callback, WPARAM(wparam), LPARAM(lparam))
            {
                log::debug!("tray click: {err}");
            }
        }
    }
}

/// The picture of an icon, `side` pixels square, premultiplied.
fn picture(icon: u32, side: u32) -> Option<Pixels> {
    // Icon handles are shared between processes of a session.
    let icon = HICON(icon as usize as *mut _);
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: side as i32,
            biHeight: -(side as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let length = side as usize * side as usize * 4;
    // SAFETY: the section holds `length` bytes, read only after drawing into
    // it and before it is deleted; every GDI object is released.
    unsafe {
        let dc = CreateCompatibleDC(None);
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        let old = SelectObject(dc, bitmap.into());
        let draw = |flags| {
            std::ptr::write_bytes(bits.cast::<u8>(), 0, length);
            DrawIconEx(dc, 0, 0, icon, side as i32, side as i32, 0, None, flags).is_ok()
        };
        let pixels = draw(DI_NORMAL).then(|| {
            let mut data = std::slice::from_raw_parts(bits.cast::<u8>(), length).to_vec();
            // An icon without an alpha channel says where it is solid in its
            // mask: black there.
            if data.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 0) && draw(DI_MASK) {
                let mask = std::slice::from_raw_parts(bits.cast::<u8>(), length);
                let pixels = data.as_chunks_mut::<4>().0;
                for (pixel, mask) in pixels.iter_mut().zip(mask.as_chunks::<4>().0) {
                    if mask[0] == 0 {
                        pixel[3] = 0xFF;
                    } else {
                        pixel.fill(0);
                    }
                }
            }
            Pixels {
                width: side,
                height: side,
                data,
            }
        });
        SelectObject(dc, old);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        pixels
    }
}

/// The path of the program that owns `window`.
fn program_of(window: HWND) -> Option<String> {
    let mut process = 0;
    // SAFETY: valid out pointer.
    unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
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

/// The description in a program's version information.
fn description(path: &str) -> Option<String> {
    let path = HSTRING::from(path);
    // SAFETY: the block is as large as asked for, and the pointers
    // VerQueryValueW returns point into it, with the length it says.
    unsafe {
        let size = GetFileVersionInfoSizeW(&path, None);
        if size == 0 {
            return None;
        }
        let mut block = vec![0u8; size as usize];
        GetFileVersionInfoW(&path, None, size, block.as_mut_ptr().cast()).ok()?;
        let query = |what: &str| -> Option<(*const u16, usize)> {
            let mut value = std::ptr::null_mut();
            let mut length = 0;
            let found = VerQueryValueW(
                block.as_ptr().cast(),
                &HSTRING::from(what),
                &mut value,
                &mut length,
            );
            (found.as_bool() && !value.is_null() && length > 0)
                .then_some((value.cast_const().cast::<u16>(), length as usize))
        };
        // The first language and code page the file offers; the length is in
        // bytes here, and in characters for a string.
        let (translation, length) = query(r"\VarFileInfo\Translation")?;
        if length < 4 {
            return None;
        }
        let (language, page) = (*translation, *translation.add(1));
        let key = format!(r"\StringFileInfo\{language:04x}{page:04x}\FileDescription");
        let (text, length) = query(&key)?;
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
        let text = text.trim_end_matches('\0').trim();
        (!text.is_empty()).then(|| text.to_owned())
    }
}

/// What the program of `window` calls itself, else its file name.
fn program_name(window: u32) -> String {
    let Some(path) = program_of(HWND(window as usize as *mut _)) else {
        return String::new();
    };
    description(&path).unwrap_or_else(|| {
        std::path::Path::new(&path)
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default()
    })
}

/// Explorer's taskbar thread. Other programs also own windows of that class.
fn explorer_thread() -> Option<u32> {
    let mut previous = None;
    loop {
        // SAFETY: walks the top-level windows of one class.
        let window = unsafe { FindWindowExW(None, previous, w!("Shell_TrayWnd"), None) }.ok()?;
        previous = Some(window);
        let explorers =
            program_of(window).is_some_and(|path| path.to_lowercase().ends_with(r"\explorer.exe"));
        if explorers {
            // SAFETY: a window just found.
            return Some(unsafe { GetWindowThreadProcessId(window, None) });
        }
    }
}

/// The hook while it is installed.
struct Hook {
    handle: HHOOK,
    thread: u32,
}

impl Hook {
    fn install() -> Result<Self> {
        let library = std::env::current_exe()?.with_file_name("nutch_trayhook.dll");
        if !library.is_file() {
            return Err("nutch_trayhook.dll is not next to the program".into());
        }
        let path = HSTRING::from(library.as_os_str());
        let thread = explorer_thread().ok_or("Explorer's taskbar was not found")?;
        // SAFETY: loads our own library by its full path. The function has the
        // signature of a hook procedure. The library stays loaded here so that
        // the address stays valid.
        unsafe {
            let module = LoadLibraryW(&path)?;
            let function = GetProcAddress(module, PCSTR(c"nutch_tray_hook".as_ptr().cast()))
                .ok_or("the hook is not in the library")?;
            let procedure: HOOKPROC = Some(std::mem::transmute::<
                unsafe extern "system" fn() -> isize,
                unsafe extern "system" fn(i32, WPARAM, LPARAM) -> LRESULT,
            >(function));
            let handle = SetWindowsHookExW(WH_CALLWNDPROC, procedure, Some(module.into()), thread)?;
            // Wakes the thread, which loads the library then.
            let _ = PostThreadMessageW(thread, WM_NULL, WPARAM(0), LPARAM(0));
            Ok(Self { handle, thread })
        }
    }
}

impl Drop for Hook {
    fn drop(&mut self) {
        // SAFETY: removes the hook this value installed.
        if let Err(err) = unsafe { UnhookWindowsHookEx(self.handle) } {
            log::debug!("tray unhook: {err}");
        }
    }
}

struct Host {
    tx: Sender<Msg>,
    area: Area,
    side: u32,
    /// The registered `TaskbarCreated` message.
    created: u32,
    hook: Option<Hook>,
    /// A report is on its way.
    pending: bool,
}

thread_local! {
    static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
}

impl Host {
    /// Asks the running applications to add their icons again.
    fn gather(&self) {
        // SAFETY: a registered message without parameters, to everyone.
        if let Err(err) =
            unsafe { SendNotifyMessageW(HWND_BROADCAST, self.created, WPARAM(0), LPARAM(0)) }
        {
            log::debug!("cannot ask for the tray icons: {err}");
        }
    }

    fn hook(&mut self) {
        self.hook = None;
        match Hook::install() {
            Ok(hook) => {
                self.hook = Some(hook);
                self.gather();
            }
            Err(err) => log::warn!("no tray icons: {err}"),
        }
    }

    fn report(&self) {
        // Icons of programs that ended without saying so are left out.
        let mut icons: Vec<Icon> = self
            .area
            .icons
            .iter()
            .filter(|icon| !icon.hidden && icon.image.is_some())
            .filter(|icon| {
                // SAFETY: no preconditions.
                unsafe { IsWindow(Some(HWND(icon.window as usize as *mut _))).as_bool() }
            })
            .cloned()
            .collect();
        // Some give no tooltip; their program's name stands in.
        for icon in &mut icons {
            if icon.tip.trim().is_empty() {
                icon.app = program_name(icon.window);
            }
        }
        log::debug!(
            "tray: {} of {} icons shown",
            icons.len(),
            self.area.icons.len()
        );
        // Fails only on shutdown.
        let _ = self.tx.send(Msg::Tray(Arc::new(icons)));
    }

    fn receive(&mut self, data: &[u8]) -> bool {
        let Some(update) = parse(data) else {
            return false;
        };
        let image = update
            .icon
            .and_then(|icon| picture(icon, self.side))
            .map(Arc::new);
        self.area.apply(&update, image)
    }
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let handled = HOST.with(|host| {
        let Ok(mut host) = host.try_borrow_mut() else {
            return None;
        };
        let host = host.as_mut()?;
        if message == WM_COPYDATA {
            // SAFETY: the sender passes a structure valid for this call.
            let data = unsafe { (lparam.0 as *const COPYDATASTRUCT).as_ref() }?;
            if data.dwData != MARK || data.lpData.is_null() {
                return None;
            }
            // SAFETY: as long as the structure says, copied by the system.
            let bytes = unsafe {
                std::slice::from_raw_parts(data.lpData.cast::<u8>(), data.cbData as usize)
            };
            if host.receive(bytes) && !host.pending {
                host.pending = true;
                // SAFETY: a timer on our own window.
                if unsafe { SetTimer(Some(window), TIMER, SETTLE_MS, None) } == 0 {
                    host.pending = false;
                }
            }
            return Some(LRESULT(1));
        }
        if message == WM_TIMER && wparam.0 == TIMER {
            // SAFETY: this countdown fires once.
            let _ = unsafe { KillTimer(Some(window), TIMER) };
            host.pending = false;
            host.report();
            return Some(LRESULT(0));
        }
        // Explorer started again: its new thread needs the hook. Our own call
        // for icons arrives here too, with the same thread.
        if message == host.created {
            let now = explorer_thread();
            if now.is_some() && now != host.hook.as_ref().map(|hook| hook.thread) {
                host.area = Area::default();
                host.hook();
            }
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

fn run(tx: Sender<Msg>, side: u32, ready: &Sender<u32>) -> Result<()> {
    // SAFETY: a class and a hidden window of our own, destroyed before the
    // thread ends.
    let window = unsafe {
        // So that the caller can end the loop.
        let _ = ready.send(GetCurrentThreadId());
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance.into(),
            lpszClassName: w!("NutchTrayHost"),
            ..Default::default()
        };
        // Fails when a restarted provider registered it before, which is fine.
        RegisterClassW(&class);
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("NutchTrayHost"),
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
    let created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    HOST.with_borrow_mut(|host| {
        *host = Some(Host {
            tx,
            area: Area::default(),
            side,
            created,
            hook: None,
            pending: false,
        });
        if let Some(host) = host {
            host.hook();
            host.report();
        }
    });
    let mut message = MSG::default();
    // SAFETY: the usual loop of this thread's messages.
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        unsafe { DispatchMessageW(&message) };
    }
    // Unhooks.
    HOST.with_borrow_mut(|host| *host = None);
    // SAFETY: our own window.
    let _ = unsafe { DestroyWindow(window) };
    Ok(())
}

pub struct TrayProvider {
    side: u32,
    thread: Option<(u32, thread::JoinHandle<()>)>,
}

impl TrayProvider {
    /// `side` is the size the icons are shown at, in pixels.
    pub fn new(side: u32) -> Self {
        Self { side, thread: None }
    }
}

impl Provider for TrayProvider {
    fn id(&self) -> &'static str {
        "tray"
    }

    fn start(&mut self, tx: Sender<Msg>, _: &ProviderConfig) -> Result<()> {
        let side = self.side;
        let (ready, started) = mpsc::channel();
        let handle = thread::Builder::new().name("tray".into()).spawn(move || {
            if let Err(err) = run(tx, side, &ready) {
                log::warn!("tray: {err}");
            }
        })?;
        self.thread = Some((started.recv()?, handle));
        Ok(())
    }

    fn set_demand(&mut self, _: Demand) {}

    fn stop(&mut self) {
        if let Some((id, handle)) = self.thread.take() {
            // SAFETY: ends that thread's message loop.
            if unsafe { PostThreadMessageW(id, WM_QUIT, WPARAM(0), LPARAM(0)) }.is_ok() {
                // The window must be gone before another can take its place.
                let _ = handle.join();
            }
        }
    }
}
