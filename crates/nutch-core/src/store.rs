//! The latest of everything the providers reported.

/// Each widget task adds its own part.
#[derive(Clone, Debug, Default)]
pub struct Store {
    /// `None` while GlazeWM cannot be reached.
    pub workspaces: Option<Vec<WorkspaceMonitor>>,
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
