//! One module per data source. Providers never touch UI objects; they send
//! [`nutch_core::msg::Msg`] values.

pub mod audio;
pub mod bluetooth;
pub mod brightness;
pub mod glazewm;
mod image;
pub mod media;
pub mod network;
pub mod power;
mod wmi;
