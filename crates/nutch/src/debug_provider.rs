//! Debug builds only: a provider that sends one message and logs its demand, to
//! show that both directions work.

use std::sync::mpsc::Sender;

use nutch_core::msg::Msg;
use nutch_core::provider::{Demand, Provider, ProviderConfig, Result};

pub struct DebugProvider;

impl Provider for DebugProvider {
    fn id(&self) -> &'static str {
        "debug"
    }

    fn start(&mut self, tx: Sender<Msg>, _: &ProviderConfig) -> Result<()> {
        std::thread::spawn(move || {
            // The receiver only goes away on shutdown.
            let _ = tx.send(Msg::Debug("provider thread says hello".into()));
        });
        Ok(())
    }

    fn set_demand(&mut self, demand: Demand) {
        log::debug!("debug provider asked for {demand:?}");
    }

    fn stop(&mut self) {}
}
