//! What a click on content asks the application to do.

use crate::config::View;
use crate::controls::{Overlay, Power};
use crate::media::Command;

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// The widget changed what it shows and the layout may need updating.
    Redraw,
    /// Something for the window manager's workspaces.
    Workspace(crate::workspaces::Command),
    Media(Command),
    ToggleBluetooth,
    ToggleWifi,
    ToggleDnd,
    /// Flip Do not disturb between full and "Nutch only" (popups kept).
    ToggleDndPopups,
    ToggleMicMute,
    /// Keep the PC awake, or let it sleep again.
    ToggleCaffeine,
    /// Mute or unmute the call's microphones; the default one without a call.
    ToggleCallMute,
    /// Say which apps use the camera and the microphone.
    ShowPrivacy,
    /// Output volume, 0 to 100.
    Volume(u8),
    /// Microphone level, 0 to 100.
    MicVolume(u8),
    /// The brightness of the monitor of this device name, 0 to 100, or of all
    /// of them with `widgets.controls.brightness_monitor: all`.
    Brightness(String, u8),
    /// Follow the volumes of the apps, or stop.
    WatchApps(bool),
    /// The volume of the app of this key, 0 to 100.
    AppVolume(String, u8),
    AppMute(String, bool),
    Timer(crate::timer::Command),
    /// The popup that shows was clicked.
    UsePopup,
    /// The popup that shows is to go.
    ClosePopup,
    /// Make the audio device of this id the default.
    AudioDevice(String),
    PowerMode(Overlay),
    Power(Power),
    /// Switch the window in front to this keyboard layout.
    Layout(isize),
    /// Remove these from the notification center.
    Dismiss(Vec<u32>),
    /// Something for the Wi-Fi networks.
    Wifi(crate::wifi::Command),
    /// Something for the Bluetooth devices.
    Bluetooth(crate::bluetooth::Command),
    /// A click on a notification icon.
    Tray {
        key: crate::tray::Key,
        button: crate::hit::Button,
        double: bool,
    },
    /// Open Windows' own overflow of notification icons.
    TrayOverflow,
    /// Run a source's "Update all".
    UpdateAll(crate::updates::Source),
    /// Open the island on this view.
    ShowView(View),
    /// Taken care of by the view itself.
    Handled,
    RefreshClaude,
    /// Take every file off the shelf.
    ClearShelf,
    /// Take this one off.
    RemoveFromShelf(u64),
    /// Open this one with its app.
    OpenShelved(u64),
    /// Something for the linked phone.
    Phone(crate::phone::Command),
    /// Bring up the window this Claude Code session runs in.
    FocusSession(String),
    /// Bring this window forward, restoring it if minimized.
    FocusWindow(isize),
    /// Ask this window to close, as its close button would.
    CloseWindow(isize),
    /// Open the menu to close or minimize this window.
    WindowMenu(isize),
    /// Bring up the app of this application user model id.
    OpenApp(String),
    /// Open the settings app on this page.
    Settings(&'static str),
    /// Open a `ms-settings:` or other shell address.
    Open(String),
    /// Register the package identity that notifications need, and restart.
    AllowNotifications,
}
