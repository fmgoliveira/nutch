//! Carries messages from other threads to the UI thread: an `mpsc` channel,
//! drained by a thread that hands each one to the dispatcher queue.

use std::sync::Mutex;
use std::sync::mpsc::{self, Sender};

use nutch_core::msg::Msg;
use windows::System::{DispatcherQueue, DispatcherQueueHandler};
use windows::core::Result;

/// Starts forwarding to the calling thread, which must own a dispatcher queue.
/// `deliver` runs on that thread.
pub fn start(deliver: fn(Msg)) -> Result<Sender<Msg>> {
    let queue = DispatcherQueue::GetForCurrentThread()?;
    let (tx, rx) = mpsc::channel::<Msg>();
    std::thread::Builder::new()
        .name("bus".into())
        .spawn(move || {
            for msg in rx {
                // The handler is `FnMut`; the message is taken on its one call.
                let msg = Mutex::new(Some(msg));
                let handler = DispatcherQueueHandler::new(move || {
                    if let Some(msg) = msg.lock().ok().and_then(|mut slot| slot.take()) {
                        deliver(msg);
                    }
                    Ok(())
                });
                if let Err(err) = queue.TryEnqueue(&handler) {
                    log::warn!("message lost: {err}");
                }
            }
        })
        .map_err(|_| windows::core::Error::from_thread())?;
    Ok(tx)
}
