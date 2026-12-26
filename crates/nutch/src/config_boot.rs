//! The config at start-up.

use nutch_core::config::{Config, ConfigError, file, summary};
use nutch_core::tokens;

/// Loads the config, writing the default file and the schema if needed, and
/// puts its tokens in use. Settings that cannot be used are left out, and a file
/// nothing can be read from means the defaults; either comes back as an error to
/// show.
pub fn load() -> (Config, Option<ConfigError>) {
    let Some(path) = file::path() else {
        log::warn!("no config path; using the defaults");
        return (Config::default(), None);
    };
    if let Err(err) = file::prepare(&path) {
        log::warn!("cannot write next to {}: {err}", path.display());
    }
    let (config, error) = match file::load_usable(&path) {
        Ok((config, skipped)) => {
            for one in &skipped {
                log::warn!("config: {} was ignored: {}", one.key, one.reason);
            }
            let error = (!skipped.is_empty()).then(|| ConfigError::new(summary(&skipped)));
            (config, error)
        }
        Err(err) => {
            log::warn!(
                "config error in {}: {err}; using the defaults",
                path.display()
            );
            (Config::default(), Some(err))
        }
    };
    match crate::system::tokens(&config) {
        Ok(tokens) => tokens::set(tokens),
        Err(err) => log::warn!("config error: {err}"),
    }
    (config, error)
}
