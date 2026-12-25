//! The timer and focus mode on the UI thread (D54).

use nutch_core::timer::Command;

use super::App;

/// One-shot controller timer for the end of the running timer.
pub const TIMER_END: usize = 14;

impl App {
    pub(super) fn timer_command(&mut self, _command: Command) {}

    /// The running timer may be over: its countdown fired, or the session or
    /// the display came back.
    pub(super) fn check_timer(&mut self) {}

    /// The popup of a timer that ran out was clicked.
    pub(super) fn timer_popup_used(&mut self) {}
}
