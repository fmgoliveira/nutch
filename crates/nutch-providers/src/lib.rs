//! One module per data source. Providers never touch UI objects; they send
//! [`nutch_core::msg::Msg`] values.

pub mod apps;
pub mod audio;
pub mod bluetooth;
pub mod brightness;
mod bt_link;
mod bt_manage;
mod calls;
pub mod claude;
pub mod disk;
pub mod dnd;
pub mod glazewm;
pub mod gpu;
pub mod hooks;
mod http;
pub mod image;
mod job;
pub mod komorebi;
pub mod media;
pub mod network;
pub mod notifications;
pub mod nvml;
mod policy;
mod poll;
pub mod power;
pub mod processes;
pub mod scripts;
pub mod shell_icon;
pub mod stats;
pub mod traffic;
pub mod tray;
pub mod updates;
pub mod weather;
mod wlan;
mod wmi;
mod wnf;
pub mod wyndow;
