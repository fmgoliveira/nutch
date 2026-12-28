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

/// The volume of one app on the default output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppVolume {
    /// The executable, which stands for all of its sessions.
    pub key: String,
    pub name: String,
    pub level: Level,
    pub playing: bool,
}

/// One installed keyboard layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    pub handle: isize,
    /// What the widget shows: the country code, such as `US`, or a label
    /// from `layout_label`.
    pub code: String,
    /// The language's name, such as "English (United Kingdom)".
    pub name: String,
    /// The keyboard's name as Windows has it, such as "United Kingdom".
    pub keyboard: String,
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
    /// `None` while no window manager can be reached.
    pub workspaces: Option<Vec<WorkspaceMonitor>>,
    /// Which window manager the workspaces came from.
    pub workspaces_wm: Option<crate::config::WindowManager>,
    pub audio: Audio,
    /// Empty until first read.
    pub devices: Devices,
    /// Whether Do not disturb is on; `None` where it cannot be told.
    pub dnd: Option<bool>,
    /// Do not disturb keeps the popups: Windows' banners are off, Nutch's are not.
    pub dnd_popups: bool,
    /// Nutch is keeping the PC awake. Off at every start.
    pub caffeine: bool,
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
    /// The open app windows, while the Apps view is on screen.
    pub apps: Arc<crate::apps::Apps>,
    /// `None` until first read.
    pub bluetooth: Option<Bluetooth>,
    /// `None` until first read.
    pub network: Option<Network>,
    /// `None` without a battery.
    pub battery: Option<Battery>,
    /// The internal panel, 0 to 100.
    pub brightness: Option<u8>,
    /// The device name of the panel's monitor, where it is known.
    pub panel: Option<String>,
    /// The external monitors that can be set, by device name.
    pub monitors: std::collections::BTreeMap<String, u8>,
    /// The volumes of the apps, while the volume sheet is open.
    pub app_volumes: Vec<AppVolume>,
    pub timer: crate::timer::Timer,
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
    /// The linked phones.
    pub phone: Arc<crate::phone::Phones>,
    /// The apps using the camera or the microphone.
    pub privacy: Vec<crate::privacy::Use>,
    /// Claude Code's sessions, as its hooks report them.
    pub sessions: crate::sessions::Sessions,
    /// The last thing each script widget said, by id.
    pub scripts: std::collections::BTreeMap<String, crate::script::Output>,
}

impl Store {
    /// The brightness of the monitor of this device name, if it can be set.
    /// While the panel's monitor is not known, it stands for every monitor
    /// that has none of its own.
    pub fn brightness_of(&self, device: &str) -> Option<u8> {
        let panel = self.panel.as_deref().is_none_or(|panel| panel == device);
        let external = self.monitors.get(device).copied();
        external.or(self.brightness.filter(|_| panel))
    }
}

/// The workspaces of one monitor, from Wyndow, GlazeWM or Komorebi.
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
    /// It holds no windows.
    pub empty: bool,
    /// The handles of its windows, where the window manager tells them
    /// (Wyndow, komorebi); empty otherwise.
    pub windows: Vec<isize>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_monitor_has_its_own_brightness() {
        let mut store = Store {
            brightness: Some(40),
            ..Store::default()
        };
        store.monitors.insert("two".into(), 70);
        assert_eq!(store.brightness_of("two"), Some(70));
        assert_eq!(store.brightness_of("three"), Some(40));
        store.panel = Some("one".into());
        assert_eq!(store.brightness_of("one"), Some(40));
        assert_eq!(store.brightness_of("three"), None);
    }
}
