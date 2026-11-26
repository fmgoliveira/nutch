//! The loop of a polled provider: one thread that samples while it is wanted
//! and sleeps on its channel while it is not.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::Duration;

use nutch_core::provider::{Demand, Result};

pub(crate) enum Signal {
    Demand(Demand),
    /// Sample now.
    Now,
    Stop,
}

/// What the loop drives. Built and dropped on the polling thread.
pub(crate) trait Source {
    /// Reads and sends. Returns how long until the next reading, or `None`
    /// when the receiver is gone.
    fn sample(&mut self) -> Option<Duration>;

    /// Nobody is looking: release what costs memory.
    fn rest(&mut self) {}

    /// Nobody is looking, but the history keeps filling, slowly; or somebody
    /// is looking again.
    fn background(&mut self, _slow: bool) {}

    /// [`Signal::Now`] asked for a fresh reading.
    fn force(&mut self) {}
}

/// The provider's end of the loop.
pub(crate) struct Poller {
    pub signals: Sender<Signal>,
    receiver: Option<Receiver<Signal>>,
}

impl Default for Poller {
    fn default() -> Self {
        let (signals, receiver) = channel();
        Poller {
            signals,
            receiver: Some(receiver),
        }
    }
}

impl Poller {
    pub fn start<S: Source>(
        &mut self,
        name: &'static str,
        source: impl FnOnce() -> Result<S> + Send + 'static,
    ) -> Result<()> {
        let receiver = self.receiver.take().ok_or("already started")?;
        thread::Builder::new()
            .name(name.into())
            .spawn(move || match source() {
                Ok(source) => run(source, &receiver),
                Err(err) => log::warn!("{name}: {err}"),
            })?;
        Ok(())
    }

    pub fn demand(&self, demand: Demand) {
        // The thread may have ended already.
        let _ = self.signals.send(Signal::Demand(demand));
    }

    pub fn stop(&self) {
        let _ = self.signals.send(Signal::Stop);
    }
}

fn run(mut source: impl Source, receiver: &Receiver<Signal>) {
    let mut wanted = false;
    loop {
        let signal = if wanted {
            let Some(wait) = source.sample() else { break };
            match receiver.recv_timeout(wait) {
                Ok(signal) => signal,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        } else {
            match receiver.recv() {
                Ok(signal) => signal,
                Err(_) => break,
            }
        };
        match signal {
            Signal::Demand(demand) => {
                wanted = demand != Demand::None;
                if wanted {
                    source.background(demand == Demand::Background);
                } else {
                    source.rest();
                }
            }
            Signal::Now => source.force(),
            Signal::Stop => break,
        }
    }
}
