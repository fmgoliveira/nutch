//! The contract every data source follows, and the bookkeeping of what each one
//! is currently asked to do.

use std::sync::Arc;
use std::sync::mpsc::Sender;

use crate::config::Config;
use crate::msg::Msg;

/// How much a provider should be doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Demand {
    /// Stopped.
    #[default]
    None,
    /// Slow history buffering only, if the widget keeps history.
    Background,
    /// The configured interval.
    Visible,
}

pub type ProviderConfig = Arc<Config>;
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

pub trait Provider: Send {
    fn id(&self) -> &'static str;
    /// Start pushing `Msg` into `tx`. Must not block.
    fn start(&mut self, tx: Sender<Msg>, cfg: &ProviderConfig) -> Result<()>;
    /// Visibility hint so pollers can slow down or stop. Event providers may
    /// ignore it.
    fn set_demand(&mut self, demand: Demand);
    fn stop(&mut self);
}

struct Slot {
    provider: Box<dyn Provider>,
    wanted: Demand,
    sent: Demand,
    running: bool,
}

/// Starts and stops providers and passes demand on. While paused (session
/// locked or display off) every provider is told [`Demand::None`].
#[derive(Default)]
pub struct Host {
    slots: Vec<Slot>,
    paused: bool,
}

impl Host {
    /// Starts a provider. One that fails to start is dropped.
    pub fn start(
        &mut self,
        mut provider: Box<dyn Provider>,
        tx: Sender<Msg>,
        cfg: &ProviderConfig,
    ) -> Result<()> {
        provider.start(tx, cfg)?;
        self.slots.push(Slot {
            provider,
            wanted: Demand::None,
            sent: Demand::None,
            running: true,
        });
        Ok(())
    }

    pub fn is_running(&self, id: &str) -> bool {
        self.slots
            .iter()
            .any(|slot| slot.running && slot.provider.id() == id)
    }

    pub fn set_demand(&mut self, id: &str, demand: Demand) {
        let paused = self.paused;
        for slot in &mut self.slots {
            if slot.provider.id() == id {
                slot.wanted = demand;
                send(slot, paused);
            }
        }
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
        for slot in &mut self.slots {
            send(slot, paused);
        }
    }

    pub fn paused(&self) -> bool {
        self.paused
    }

    /// Stops and drops every provider.
    pub fn stop_all(&mut self) {
        for slot in &mut self.slots {
            slot.provider.stop();
            slot.running = false;
        }
        self.slots.clear();
    }
}

fn send(slot: &mut Slot, paused: bool) {
    let demand = if paused { Demand::None } else { slot.wanted };
    if demand != slot.sent {
        slot.sent = demand;
        log::debug!("provider {}: {demand:?}", slot.provider.id());
        slot.provider.set_demand(demand);
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.stop_all();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::sync::{Arc, Mutex};

    use super::*;

    struct Fake(Arc<Mutex<Vec<String>>>);

    impl Provider for Fake {
        fn id(&self) -> &'static str {
            "fake"
        }
        fn start(&mut self, tx: Sender<Msg>, _: &ProviderConfig) -> Result<()> {
            tx.send(Msg::Debug("hello".into()))?;
            Ok(())
        }
        fn set_demand(&mut self, demand: Demand) {
            self.0.lock().unwrap().push(format!("{demand:?}"));
        }
        fn stop(&mut self) {
            self.0.lock().unwrap().push("stop".into());
        }
    }

    #[test]
    fn delivers_messages_and_pauses_demand() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let (tx, rx) = mpsc::channel();
        let mut host = Host::default();
        host.start(Box::new(Fake(log.clone())), tx, &Arc::default())
            .unwrap();
        assert!(matches!(rx.try_recv(), Ok(Msg::Debug(text)) if text == "hello"));

        host.set_demand("fake", Demand::Visible);
        host.set_demand("fake", Demand::Visible);
        host.set_paused(true);
        host.set_demand("fake", Demand::Background);
        host.set_paused(false);
        host.stop_all();
        assert_eq!(
            *log.lock().unwrap(),
            ["Visible", "None", "Background", "stop"]
        );
    }
}
