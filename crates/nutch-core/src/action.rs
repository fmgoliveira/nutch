//! What a click on content asks the application to do.

use crate::media::Command;

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// The widget changed what it shows and the layout may need updating.
    Redraw,
    /// A GlazeWM command.
    Workspace(String),
    Media(Command),
    ToggleBluetooth,
    RefreshClaude,
    /// Bring up the app of this application user model id.
    OpenApp(String),
    /// Open the settings app on this page.
    Settings(&'static str),
    /// Open a `ms-settings:` or other shell address.
    Open(String),
}
