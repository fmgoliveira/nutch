//! New screenshots, from the folder Windows saves them in (D53).

use std::sync::mpsc::Sender;

use nutch_core::msg::Msg;
use nutch_core::provider::{Demand, Provider, ProviderConfig, Result};

/// Watches the folder for new pictures.
pub struct ScreenshotsProvider {
    /// The largest side of the picture for the popup, in pixels.
    _side: u32,
}

impl ScreenshotsProvider {
    pub fn new(side: u32) -> Self {
        Self { _side: side }
    }
}

impl Provider for ScreenshotsProvider {
    fn id(&self) -> &'static str {
        "screenshots"
    }

    fn start(&mut self, _tx: Sender<Msg>, _cfg: &ProviderConfig) -> Result<()> {
        Ok(())
    }

    fn set_demand(&mut self, _: Demand) {}

    fn stop(&mut self) {}
}
