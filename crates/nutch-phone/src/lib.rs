//! The link to a phone, speaking the KDE Connect protocol with the KDE Connect
//! apps for Android and iPhone.
//!
//! Written from the protocol's documentation
//! (<https://github.com/KDE/kdeconnect-meta/blob/master/protocol.md>) and from
//! watching the apps; none of KDE's code is in here, which is GPL.
//!
//! Every thread waits on a socket. Nothing is polled while a phone is linked.

pub mod identity;
mod link;
mod net;
pub mod packet;
pub mod pair;
pub mod plugins;
pub mod service;
pub mod store;
mod tls;
mod transfer;

pub use service::{Event, Host, Service};
