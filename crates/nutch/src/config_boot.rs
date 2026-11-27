//! The config at start-up.

use nutch_core::config::{Config, file};
use nutch_core::tokens;

/// Loads the config, writing the default file and the schema if needed, and
/// puts its tokens in use. A file that cannot be used means the defaults.
pub fn load() -> Config {
    let Some(path) = file::path() else {
        log::warn!("no config path; using the defaults");
        return Config::default();
    };
    if let Err(err) = file::prepare(&path) {
        log::warn!("cannot write next to {}: {err}", path.display());
    }
    let config = file::load(&path).unwrap_or_else(|err| {
        log::warn!("config error in {}: {err}", path.display());
        Config::default()
    });
    match crate::system::tokens(&config) {
        Ok(tokens) => tokens::set(tokens),
        Err(err) => log::warn!("config error: {err}"),
    }
    config
}
