//! Debug builds only: global hotkeys that morph the islands.
//! F1 compact, F2 activity, F3 expanded, F4 notch/pill.

use nutch_core::shape::Target;
use nutch_core::tokens::{self, Spring};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MOD_NOREPEAT, RegisterHotKey, VIRTUAL_KEY, VK_F1, VK_F2, VK_F3, VK_F4,
};

pub enum Key {
    Size(Target, Spring),
    ToggleShape,
    OpenAll,
    Stash,
    Push,
}

const KEYS: [VIRTUAL_KEY; 4] = [VK_F1, VK_F2, VK_F3, VK_F4];

/// Registers the hotkeys on `window`; the hotkey id is the key's position.
pub fn register(window: HWND) {
    // On a debug stage they stay with whoever uses the PC; the pipe does it all.
    if crate::monitors::stage().is_some() {
        return;
    }
    for (id, key) in KEYS.iter().enumerate() {
        // SAFETY: registers a hotkey for our own window.
        let result =
            unsafe { RegisterHotKey(Some(window), id as i32, MOD_NOREPEAT, u32::from(key.0)) };
        if let Err(err) = result {
            log::warn!("debug hotkey F{} unavailable: {err}", id + 1);
        }
    }
}

/// `activity` is the F2 size, which the config file can change.
pub fn from_id(id: usize, activity: Target) -> Option<Key> {
    let spring = tokens::get().motion.spring.clone();
    Some(match id {
        0 => Key::Size(Target::new(360.0, 36.0), spring.collapse),
        1 => Key::Size(activity, spring.morph),
        2 => Key::Size(Target::new(640.0, 250.0), spring.expand),
        3 => Key::ToggleShape,
        4 => Key::OpenAll,
        5 => Key::Stash,
        6 => Key::Push,
        _ => return None,
    })
}
