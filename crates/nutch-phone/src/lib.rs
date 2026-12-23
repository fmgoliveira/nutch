//! The link to a phone, speaking the KDE Connect protocol with the KDE Connect
//! apps for Android and iPhone.
//!
//! Written from the protocol's documentation
//! (<https://github.com/KDE/kdeconnect-meta/blob/master/protocol.md>) and from
//! how the apps behave, looked up in their source where the documentation is
//! silent. That source is GPL, so none of it is copied here.
//!
//! Every thread waits on a socket. Nothing is polled while a phone is linked.

pub mod ancs;
pub mod identity;
mod link;
mod net;
pub mod packet;
pub mod pair;
pub mod plugins;
pub mod service;
pub mod state;
pub mod store;
mod tls;
mod transfer;

pub use service::{Event, Host, Service};
