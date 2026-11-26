//! The Caps Lock, Num Lock and Insert states, read after raw input saw one of
//! them (or Shift, which can turn Caps Lock off) released.

use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VIRTUAL_KEY, VK_CAPITAL, VK_INSERT, VK_NUMLOCK, VK_SHIFT,
};

/// The keys shown, with the words on the island.
const KEYS: [(VIRTUAL_KEY, &str); 3] = [
    (VK_CAPITAL, "CAPS"),
    (VK_NUMLOCK, "NUM"),
    (VK_INSERT, "INS"),
];

/// Whether releasing `key` can have changed a lock state.
pub fn may_change(key: VIRTUAL_KEY) -> bool {
    key == VK_SHIFT || KEYS.iter().any(|(known, _)| *known == key)
}

/// Which locks were on at the last look.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Locks([bool; 3]);

impl Locks {
    pub fn read() -> Self {
        // SAFETY: no preconditions; the low bit is the toggle state.
        Locks(KEYS.map(|(key, _)| unsafe { GetKeyState(i32::from(key.0)) } & 1 != 0))
    }

    /// The first lock that differs from `before`, as its word and new state.
    pub fn changed(self, before: Locks) -> Option<(&'static str, bool)> {
        (0..KEYS.len())
            .find(|&index| self.0[index] != before.0[index])
            .map(|index| (KEYS[index].1, self.0[index]))
    }
}
