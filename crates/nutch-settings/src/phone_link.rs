//! Talks to the island about linking a phone; see `nutch_core::phone_desk`.
//! The answers come to a hidden window with a thread of its own.

use std::cell::RefCell;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use eframe::egui::Context;
use nutch_core::phone_desk::{Desk, ISLAND, LONGEST, MARK, Order};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, FindWindowW, GetMessageW, HWND_MESSAGE,
    IsWindow, MSG, PostMessageW, PostQuitMessage, RegisterClassW, SMTO_ABORTIFHUNG,
    SendMessageTimeoutW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_COPYDATA, WNDCLASSW,
};
use windows::core::{HSTRING, PCWSTR, Result, w};

const CLASS: PCWSTR = w!("NutchSettingsPhone");
const STOP: u32 = WM_APP + 1;
const WAIT_MS: u32 = 1000;

thread_local! {
    /// Where the window of this thread passes on what it hears.
    static HEARS: RefCell<Option<(Sender<Desk>, Context)>> = const { RefCell::new(None) };
}

pub struct Talk {
    /// The island's window and ours.
    island: isize,
    window: isize,
    desks: Receiver<Desk>,
}

impl Talk {
    /// `None` when no island answers.
    pub fn start(ctx: &Context) -> Option<Self> {
        // SAFETY: an owned string.
        let island = unsafe { FindWindowW(&HSTRING::from(ISLAND), None) }.ok()?;
        let (tell, desks) = mpsc::channel();
        let (ready, made) = mpsc::channel();
        let ctx = ctx.clone();
        thread::Builder::new()
            .name("phone".into())
            .spawn(move || {
                HEARS.set(Some((tell, ctx)));
                let window = window().inspect_err(|err| log::warn!("phone: {err}"));
                let _ = ready.send(window.as_ref().ok().map(|window| window.0 as isize));
                if window.is_err() {
                    return;
                }
                let mut message = MSG::default();
                // SAFETY: the loop of this thread's own window, which goes
                // with the thread.
                unsafe {
                    while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                        DispatchMessageW(&message);
                    }
                }
            })
            .ok()?;
        let talk = Self {
            island: island.0 as isize,
            window: made.recv().ok()??,
            desks,
        };
        talk.say(&Order::Watch).then_some(talk)
    }

    /// The latest of what came in since the last call.
    pub fn heard(&self) -> Option<Desk> {
        self.desks.try_iter().last()
    }

    pub fn is_alive(&self) -> bool {
        // SAFETY: any value is allowed.
        unsafe { IsWindow(Some(HWND(self.island as *mut _))) }.as_bool()
    }

    /// `false` when the island did not take it.
    pub fn say(&self, order: &Order) -> bool {
        let Ok(bytes) = serde_json::to_vec(order) else {
            return false;
        };
        let data = COPYDATASTRUCT {
            dwData: MARK,
            cbData: bytes.len() as u32,
            lpData: bytes.as_ptr().cast_mut().cast(),
        };
        let mut answer = 0;
        // SAFETY: the structure and the bytes live through the call, which is
        // done once it returns.
        let sent = unsafe {
            SendMessageTimeoutW(
                HWND(self.island as *mut _),
                WM_COPYDATA,
                WPARAM(self.window as usize),
                LPARAM(&raw const data as isize),
                SMTO_ABORTIFHUNG,
                WAIT_MS,
                Some(&mut answer),
            )
        };
        // An older island does not know the message and answers 0.
        sent.0 != 0 && answer == 1
    }
}

impl Drop for Talk {
    fn drop(&mut self) {
        self.say(&Order::Leave);
        // SAFETY: the window lives until its thread gets this.
        let _ = unsafe {
            PostMessageW(
                Some(HWND(self.window as *mut _)),
                STOP,
                WPARAM(0),
                LPARAM(0),
            )
        };
    }
}

fn window() -> Result<HWND> {
    let class = WNDCLASSW {
        lpfnWndProc: Some(procedure),
        lpszClassName: CLASS,
        ..Default::default()
    };
    // SAFETY: a static name and the procedure below. Registering it again
    // fails, which is fine.
    unsafe {
        RegisterClassW(&class);
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            None,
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
    }
}

fn hear(bytes: &[u8]) {
    let Ok(desk) = serde_json::from_slice(bytes) else {
        return;
    };
    HEARS.with_borrow(|hears| {
        if let Some((tell, ctx)) = hears
            && tell.send(desk).is_ok()
        {
            ctx.request_repaint();
        }
    });
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_COPYDATA => {
            // SAFETY: the system copied the structure and its data for this
            // call.
            unsafe {
                if let Some(data) = (lparam.0 as *const COPYDATASTRUCT).as_ref()
                    && data.dwData == MARK
                    && !data.lpData.is_null()
                    && data.cbData as usize <= LONGEST
                {
                    let size = data.cbData as usize;
                    hear(std::slice::from_raw_parts(data.lpData.cast::<u8>(), size));
                }
            }
            LRESULT(1)
        }
        STOP => {
            // SAFETY: ends this thread's loop.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        // SAFETY: the default handling of a message for our own window.
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}
