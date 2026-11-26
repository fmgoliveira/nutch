//! One module per data source. Providers never touch UI objects; they send
//! [`nutch_core::msg::Msg`] values.

pub mod glazewm;
mod image;
pub mod media;
