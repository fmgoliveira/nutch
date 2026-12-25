//! The timer and focus mode (D54). Pure.

use std::time::Duration;

/// What the time is for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Purpose {
    #[default]
    Timer,
    Focus,
    Break,
}

/// What the Timer view and the chip ask for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Start(Purpose, Duration),
    Pause,
    Resume,
    /// More time on the one that runs.
    Extend(Duration),
    Stop,
}

/// The one timer there is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Timer {}

impl Timer {
    /// Whether it runs or is paused.
    pub fn is_active(&self) -> bool {
        false
    }
}
