//! What a click on content asks the application to do.

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// The widget changed what it shows and the layout may need updating.
    Redraw,
    /// A GlazeWM command.
    Workspace(String),
    /// Open a `ms-settings:` or other shell address.
    Open(String),
}
