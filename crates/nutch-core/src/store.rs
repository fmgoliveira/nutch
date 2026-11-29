//! The latest of everything the providers reported.

use std::sync::Arc;

use crate::bluetooth::Bluetooth;
use crate::media::Media;
use crate::network::Network;
use crate::power::Battery;
use crate::stats::Stats;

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

/// One audio device that can be made the default.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
}

/// The devices to choose from, and the ids of the ones in use.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Devices {
    pub outputs: Vec<Device>,
    pub inputs: Vec<Device>,
    pub output: Option<String>,
    pub input: Option<String>,
    /// Whether the default can be changed from here.
    pub switchable: bool,
}

/// One installed keyboard layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    pub handle: isize,
    /// Country code, such as `US`.
    pub code: String,
    pub name: String,
}

/// The layout in front and the installed ones, the default first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Language {
    pub current: isize,
    pub layouts: Vec<Layout>,
}

impl Language {
    pub fn layout(&self) -> Option<&Layout> {
        self.layouts.iter().find(|l| l.handle == self.current)
    }

    /// Whether the first layout of the list is in use.
    pub fn is_default(&self) -> bool {
        self.layouts
            .first()
            .is_some_and(|l| l.handle == self.current)
    }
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
    /// Empty until first read.
    pub devices: Devices,
    /// Whether Do not disturb is on; `None` where it cannot be told.
    pub dnd: Option<bool>,
    /// Whether the Wi-Fi radio is on; `None` without one.
    pub wifi_radio: Option<bool>,
    /// The power mode in use; `None` where there is none.
    pub overlay: Option<crate::controls::Overlay>,
    /// `None` until first read.
    pub language: Option<Language>,
    /// `None` until first read.
    pub notifications: Option<crate::notifications::Inbox>,
    /// A notification arrived since the Inbox was last on screen.
    pub unread: bool,
    /// What each source had to update when last asked.
    pub updates: std::collections::BTreeMap<crate::updates::Source, Vec<crate::updates::Package>>,
    /// The networks in range, as last looked for.
    pub wifi: crate::wifi::Scan,
    /// The devices as last managed.
    pub bluetooth_manage: crate::bluetooth::Manage,
    /// The notification icons of other applications.
    pub tray: std::sync::Arc<Vec<crate::tray::Icon>>,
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
    /// What the System view and the stat rings show.
    pub stats: Stats,
    /// `None` until first heard.
    pub weather: Option<crate::weather::Weather>,
    /// `None` without Claude Code's credentials.
    pub claude: Option<crate::claude::Usage>,
    /// The parked files.
    pub shelf: crate::shelf::Shelf,
    /// Their thumbnails, while the Shelf view is open.
    pub thumbnails: std::collections::BTreeMap<u64, Arc<Pixels>>,
    /// The call that is on.
    pub call: Option<crate::call::Call>,
    /// The icon of the app of the call.
    pub call_icon: Option<Arc<Pixels>>,
    /// Claude Code's sessions, as its hooks report them.
    pub sessions: crate::sessions::Sessions,
    /// The last thing each script widget said, by id.
    pub scripts: std::collections::BTreeMap<String, crate::script::Output>,
}

/// The GlazeWM workspaces of one monitor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceMonitor {
    /// Such as `\\.\DISPLAY1`.
    pub device: String,
    pub workspaces: Vec<Workspace>,
}

impl WorkspaceMonitor {
    /// The workspace a wheel tick moves to: the one after (or before) the
    /// displayed one on this monitor only, wrapping at the ends. `None` when
    /// there is nowhere else to go.
    pub fn step(&self, next: bool) -> Option<&str> {
        let count = self.workspaces.len();
        if count < 2 {
            return None;
        }
        let target = match self.workspaces.iter().position(|w| w.displayed) {
            Some(at) if next => (at + 1) % count,
            Some(at) => (at + count - 1) % count,
            None if next => 0,
            None => count - 1,
        };
        Some(&self.workspaces[target].name)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workspace {
    pub name: String,
    /// The one its monitor shows.
    pub displayed: bool,
    pub focused: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor(names: &[&str], displayed: usize) -> WorkspaceMonitor {
        WorkspaceMonitor {
            device: "DISPLAY1".into(),
            workspaces: names
                .iter()
                .enumerate()
                .map(|(i, name)| Workspace {
                    name: (*name).into(),
                    displayed: i == displayed,
                    focused: false,
                })
                .collect(),
        }
    }

    #[test]
    fn steps_within_the_monitor_and_wraps() {
        // 1 and 3 here, 2 on another monitor.
        let m = monitor(&["1", "3"], 0);
        assert_eq!(m.step(true), Some("3"));
        assert_eq!(m.step(false), Some("3"));
        let m = monitor(&["1", "3", "5"], 2);
        assert_eq!(m.step(true), Some("1"));
        assert_eq!(m.step(false), Some("3"));
    }

    #[test]
    fn nowhere_to_go_with_one_workspace() {
        assert_eq!(monitor(&["1"], 0).step(true), None);
        assert_eq!(monitor(&[], 0).step(false), None);
    }

    #[test]
    fn starts_at_an_end_when_none_is_displayed() {
        let m = monitor(&["1", "3"], 9);
        assert_eq!(m.step(true), Some("1"));
        assert_eq!(m.step(false), Some("3"));
    }
}
