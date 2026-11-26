//! What other threads tell the UI thread.

use std::sync::Arc;

use crate::config::{Config, ConfigError};
use crate::store::WorkspaceMonitor;

#[derive(Clone, Debug)]
pub enum Msg {
    /// The config file now means something else.
    ConfigChanged(Arc<Config>),
    /// The config file cannot be used; the last valid one stays.
    ConfigError(ConfigError),
    /// GlazeWM's workspaces, or `None` when it cannot be reached.
    Workspaces(Option<Vec<WorkspaceMonitor>>),
    /// From the fake provider of debug builds.
    Debug(String),
}
