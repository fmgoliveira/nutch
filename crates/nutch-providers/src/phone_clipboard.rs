//! The clipboard's text, for the linked phone. A window that is only ever
//! sent messages hears of changes; nothing is polled.

use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use nutch_core::provider::Result;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND, LPARAM, WPARAM};
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, EmptyClipboard, GetClipboardData,
    IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW,
    RemoveClipboardFormatListener, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, GetMessageW, HWND_MESSAGE, MSG, PostMessageW,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CLIPBOARDUPDATE,
};
use windows::core::{PCWSTR, w};

const STOP: u32 = WM_APP + 1;
/// Another program can have the clipboard open for a moment.
const TRIES: u32 = 8;
const PAUSE: Duration = Duration::from_millis(25);

/// What password managers put beside a text that is not to be kept or passed
/// on: the first two by being there, the others with a zero.
const PRIVATE: [PCWSTR; 2] = [
    w!("ExcludeClipboardContentFromMonitorProcessing"),
    w!("Clipboard Viewer Ignore"),
];
const ALLOWED: [PCWSTR; 2] = [
    w!("CanIncludeInClipboardHistory"),
    w!("CanUploadToCloudClipboard"),
];

struct Window(HWND);

impl Window {
    fn new() -> windows::core::Result<Self> {
        // SAFETY: a window of a built-in class with static names, destroyed on
        // drop by the thread that made it.
        unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("Nutch clipboard"),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
            .map(Self)
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: our own window, destroyed once.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

/// The clipboard, open until dropped.
struct Open;

impl Open {
    fn by(window: &Window) -> windows::core::Result<Self> {
        let mut tries = 0;
        loop {
            // SAFETY: our own window; closed on drop.
            match unsafe { OpenClipboard(Some(window.0)) } {
                Ok(()) => return Ok(Self),
                Err(err) if tries >= TRIES => return Err(err),
                Err(_) => {
                    tries += 1;
                    thread::sleep(PAUSE);
                }
            }
        }
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: opened by this value.
        let _ = unsafe { CloseClipboard() };
    }
}

/// Runs `f` on the bytes of one format of the open clipboard.
fn with<R>(format: u32, f: impl FnOnce(&[u8]) -> R) -> Option<R> {
    // SAFETY: the memory is the clipboard's and stays while it is open; it is
    // read only while locked, within its size.
    unsafe {
        let memory = HGLOBAL(GetClipboardData(format).ok()?.0);
        let start = GlobalLock(memory).cast::<u8>();
        if start.is_null() {
            return None;
        }
        let result = f(std::slice::from_raw_parts(start, GlobalSize(memory)));
        let _ = GlobalUnlock(memory);
        Some(result)
    }
}

fn is_private() -> bool {
    let id = |name| {
        // SAFETY: a static name.
        unsafe { RegisterClipboardFormatW(name) }
    };
    // SAFETY: no preconditions.
    let there = |format| unsafe { IsClipboardFormatAvailable(format) }.is_ok();
    PRIVATE.into_iter().any(|name| there(id(name)))
        || ALLOWED.into_iter().map(id).any(|format| {
            there(format)
                && with(format, |bytes| bytes.iter().take(4).all(|b| *b == 0)) == Some(true)
        })
}

/// The text on the clipboard, unless there is none, it is longer than `most`
/// bytes or whoever put it there wants it kept to itself.
pub fn read(most: usize) -> Option<String> {
    // SAFETY: no preconditions.
    unsafe { IsClipboardFormatAvailable(u32::from(CF_UNICODETEXT.0)) }.ok()?;
    let window = Window::new().ok()?;
    let _open = Open::by(&window)
        .inspect_err(|err| log::debug!("phone: the clipboard is busy: {err}"))
        .ok()?;
    if is_private() {
        return None;
    }
    let text = with(u32::from(CF_UNICODETEXT.0), |bytes| {
        let units = bytes.as_chunks::<2>().0.iter();
        let units = units
            .map(|unit| u16::from_ne_bytes(*unit))
            .take_while(|unit| *unit != 0)
            // One past the limit is enough to see that it is over.
            .take(most + 1);
        char::decode_utf16(units)
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect::<String>()
    })?;
    // Windows ends lines with both; phones would show an empty one between.
    let text = text.replace("\r\n", "\n");
    (!text.is_empty() && text.len() <= most).then_some(text)
}

/// What a private write adds, so clipboard managers, the history, cloud sync
/// and Nutch's own phone clipboard leave the text alone. Each holds a zero.
const KEEP_OUT: [PCWSTR; 3] = [PRIVATE[0], ALLOWED[0], ALLOWED[1]];

/// Gives one format of the open and emptied clipboard a copy of `units`.
fn put(format: u32, units: &[u16]) -> Result<()> {
    // SAFETY: the block is as long as what is copied into it. The clipboard
    // owns it once set, and else it is freed here.
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, size_of_val(units))?;
        let start = GlobalLock(memory).cast::<u16>();
        if start.is_null() {
            let _ = GlobalFree(Some(memory));
            return Err("no memory for the clipboard".into());
        }
        start.copy_from_nonoverlapping(units.as_ptr(), units.len());
        let _ = GlobalUnlock(memory);
        if let Err(err) = SetClipboardData(format, Some(HANDLE(memory.0))) {
            let _ = GlobalFree(Some(memory));
            return Err(err.into());
        }
    }
    Ok(())
}

/// Puts `text` on the clipboard; `private` for what is not to be kept or passed
/// on.
pub fn write(text: &str, private: bool) -> Result<()> {
    let text = text.replace("\r\n", "\n").replace('\n', "\r\n");
    let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let window = Window::new()?;
    let _open = Open::by(&window)?;
    // SAFETY: the clipboard is open.
    unsafe { EmptyClipboard()? };
    // The marks go first: a private text is never there without them.
    if private {
        for name in KEEP_OUT {
            // SAFETY: a static name.
            put(unsafe { RegisterClipboardFormatW(name) }, &[0, 0])?;
        }
    }
    put(u32::from(CF_UNICODETEXT.0), &units)
}

/// Calls back on every change until dropped.
pub struct Watch {
    /// The handle of its window, which other threads only post to.
    window: isize,
    thread: Option<JoinHandle<()>>,
}

impl Watch {
    pub fn start(changed: impl Fn() + Send + 'static) -> Result<Self> {
        let (tell, told) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("phone-clipboard".into())
            .stack_size(128 * 1024)
            .spawn(move || {
                let window = match Window::new() {
                    Ok(window) => window,
                    Err(err) => {
                        let _ = tell.send(Err(err));
                        return;
                    }
                };
                // SAFETY: our own window; the messages are read by the thread
                // that made it.
                unsafe {
                    if let Err(err) = AddClipboardFormatListener(window.0) {
                        let _ = tell.send(Err(err));
                        return;
                    }
                    let _ = tell.send(Ok(window.0.0 as isize));
                    let mut message = MSG::default();
                    while GetMessageW(&mut message, Some(window.0), 0, 0).0 > 0 {
                        match message.message {
                            STOP => break,
                            WM_CLIPBOARDUPDATE => changed(),
                            _ => {
                                DispatchMessageW(&message);
                            }
                        }
                    }
                    let _ = RemoveClipboardFormatListener(window.0);
                }
            })?;
        let window = told.recv()??;
        Ok(Self {
            window,
            thread: Some(thread),
        })
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let window = HWND(self.window as *mut _);
        // SAFETY: the window lives until its thread gets this.
        let posted = unsafe { PostMessageW(Some(window), STOP, WPARAM(0), LPARAM(0)) };
        if let Some(thread) = self.thread.take().filter(|_| posted.is_ok()) {
            let _ = thread.join();
        }
    }
}
