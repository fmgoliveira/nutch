//! The latest of everything the providers reported.

use std::sync::Arc;

use crate::bluetooth::Bluetooth;
use crate::media::Media;
use crate::network::Network;
use crate::power::Battery;

/// Premultiplied BGRA pixels, row by row from the top.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

/// The volume of one endpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Level {
    pub percent: u8,
    pub muted: bool,
}

/// The default output and input; `None` where there is no device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Audio {
    pub output: Option<Level>,
    pub input: Option<Level>,
}

/// The window in front.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveWindow {
    pub title: String,
    pub exe: String,
    pub class: String,
    pub handle: isize,
    pub icon: Option<Arc<Pixels>>,
}

/// Each widget task adds its own part.
#[derive(Clone, Debug, Default)]
pub struct Store {
    /// `None` while GlazeWM cannot be reached.
    pub workspaces: Option<Vec<WorkspaceMonitor>>,
    pub audio: Audio,
    /// `None` until first read.
    pub bluetooth: Option<Bluetooth>,
    /// `None` until first read.
    pub network: Option<Network>,
    /// `None` without a battery.
    pub battery: Option<Battery>,
    /// The internal panel, 0 to 100.
    pub brightness: Option<u8>,
    /// `None` when no player has a session.
    pub media: Option<Arc<Media>>,
    /// `None` over the desktop.
    pub window: Option<ActiveWindow>,
}

/// The GlazeWM workspaces of one monitor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceMonitor {
    /// Such as `\\.\DISPLAY1`.
    pub device: String,
    pub workspaces: Vec<Workspace>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workspace {
    pub name: String,
    /// The one its monitor shows.
    pub displayed: bool,
    pub focused: bool,
}
