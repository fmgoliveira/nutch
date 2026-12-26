//! What other threads tell the UI thread.

use std::sync::Arc;

use crate::bluetooth::Bluetooth;
use crate::config::{Config, ConfigError};
use crate::media::Media;
use crate::network::Network;
use crate::power::Battery;
use crate::stats::Memory;
use crate::store::{Audio, WorkspaceMonitor};

#[derive(Clone, Debug)]
pub enum Msg {
    /// The config file now means something else.
    ConfigChanged(Arc<Config>),
    /// The config file cannot be used; the last valid one stays.
    ConfigError(ConfigError),
    /// The workspaces from one window manager (any but `Auto`), or `None`
    /// when it went away.
    Workspaces(crate::config::WindowManager, Option<Vec<WorkspaceMonitor>>),
    /// A binding mode, pause, scratchpad or config reload of Wyndow's.
    Wyndow(crate::workspaces::WyndowEvent),
    /// What is playing, or `None`.
    Media(Option<Arc<Media>>),
    /// Volumes, and whether they come from a switch of device.
    Audio(Audio, bool),
    /// The audio devices to choose from.
    Devices(crate::store::Devices),
    /// Do not disturb is on or off, or cannot be told.
    Dnd(Option<bool>),
    /// The Wi-Fi radio is on or off, or there is none.
    WifiRadio(Option<bool>),
    /// The power mode in use.
    Overlay(Option<crate::controls::Overlay>),
    /// The notification center.
    Notifications(crate::notifications::Inbox),
    /// What one source has to update.
    Updates(crate::updates::Source, Vec<crate::updates::Package>),
    /// Nutch's own update is here and checked, for when nobody is there.
    UpdateReady,
    /// A word on Nutch's own update.
    UpdateNote(String),
    /// The Wi-Fi networks, while they are being looked at.
    WifiScan(crate::wifi::Scan),
    /// The paired and nearby devices, while they are being managed.
    BluetoothManage(crate::bluetooth::Manage),
    /// The notification icons of other applications.
    Tray(std::sync::Arc<Vec<crate::tray::Icon>>),
    /// The open app windows, while the Apps view is on screen.
    Apps(Arc<crate::apps::Apps>),
    /// The internal panel's brightness, and whether it is a change.
    Brightness(u8, bool),
    /// The device name of the internal panel's monitor, if one is known, and
    /// the brightness of each external monitor that can be set.
    Monitors(Option<String>, std::collections::BTreeMap<String, u8>),
    /// The volumes of the apps, while they are followed.
    AppVolumes(Vec<crate::store::AppVolume>),
    /// A screenshot was saved here, with a small picture of it.
    Screenshot(String, Option<Arc<crate::store::Pixels>>),
    /// The battery, or `None` without one.
    Battery(Option<Battery>),
    Network(Network),
    Bluetooth(Bluetooth),
    /// CPU use in percent.
    Cpu(f32, crate::stats::Processor),
    Memory(Memory),
    /// Every adapter, in tile order.
    Gpu(Vec<crate::gpu::Sample>),
    Traffic(crate::stats::Traffic),
    Disks(Vec<crate::stats::Volume>),
    Weather(crate::weather::Weather),
    /// `None` without Claude Code's credentials.
    Claude(Option<crate::claude::Usage>),
    /// The copies of virtual files that were written, or whether they were
    /// refused for being too large (else they failed).
    ShelfSaved(Result<Vec<String>, bool>),
    /// The thumbnail of a file on the shelf, by its id.
    ShelfThumbnail(u64, std::sync::Arc<crate::store::Pixels>),
    /// The call that is on, or `None`.
    Call(Option<crate::call::Call>),
    /// A call ended after lasting this long.
    CallEnded(crate::call::Call, std::time::Duration),
    /// The apps using the camera, or the microphone.
    Privacy(crate::privacy::Sensor, Vec<crate::privacy::App>),
    /// The default audio device could not be changed.
    AudioSwitchFailed,
    /// A Claude Code hook, and the processes its caller runs under.
    ClaudeSession(crate::sessions::Hook, Vec<u32>),
    /// What a script widget said, or, without an id, only an announcement.
    Script(Option<String>, crate::script::Output),
    /// The linked phones and what they show.
    Phone(Arc<crate::phone::Phones>),
    /// Something of a phone's worth a popup.
    PhoneNews(crate::phone::News),
    /// The settings app, by its window, wants something about linking.
    PhoneOrder(isize, crate::phone_desk::Order),
    /// Files picked to go to the phone.
    PhoneFiles(Vec<String>),
    /// From the fake provider of debug builds.
    Debug(String),
}
