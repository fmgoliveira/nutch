//! Blocking HTTPS for the weather and usage pollers, and their cache folder.

use std::path::PathBuf;
use std::time::Duration;

use nutch_core::provider::Result;

const TIMEOUT: Duration = Duration::from_secs(15);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(600);
/// Far more than any of the answers.
const LIMIT: u64 = 4 * 1024 * 1024;

/// Names the app and nothing about its user.
pub const AGENT: &str = concat!("Nutch/", env!("CARGO_PKG_VERSION"));

/// The body of a successful GET. Errors name the status or the failure, never
/// a header.
pub fn get(url: &str, headers: &[(&str, &str)]) -> Result<String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .user_agent(AGENT)
        .build()
        .into();
    let mut request = agent.get(url);
    for &(name, value) in headers {
        request = request.header(name, value);
    }
    let mut response = request.call()?;
    Ok(response
        .body_mut()
        .with_config()
        .limit(LIMIT)
        .read_to_string()?)
}

/// Writes the body of a successful GET to `out`, up to a byte past `size`, and
/// says how much came. HTTPS only, also where it is sent on.
pub fn download(url: &str, size: u64, out: &mut impl std::io::Write) -> Result<u64> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(DOWNLOAD_TIMEOUT))
        .https_only(true)
        .user_agent(AGENT)
        .build()
        .into();
    let mut response = agent.get(url).call()?;
    let mut body = std::io::Read::take(response.body_mut().as_reader(), size + 1);
    Ok(std::io::copy(&mut body, out)?)
}

/// The body of a successful POST of the JSON `body`. Errors name the status
/// or the failure, never the body.
pub fn post_json(url: &str, body: &str) -> Result<String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .user_agent(AGENT)
        .build()
        .into();
    let mut response = agent
        .post(url)
        .header("content-type", "application/json")
        .send(body)?;
    Ok(response
        .body_mut()
        .with_config()
        .limit(LIMIT)
        .read_to_string()?)
}

/// The HTTP status of the failure, if it is one.
pub fn status(err: &(dyn std::error::Error + Send + Sync + 'static)) -> Option<u16> {
    match err.downcast_ref::<ureq::Error>() {
        Some(ureq::Error::StatusCode(code)) => Some(*code),
        _ => None,
    }
}

/// Whether the failure is HTTP 429.
pub fn too_many(err: &(dyn std::error::Error + Send + Sync + 'static)) -> bool {
    matches!(
        err.downcast_ref::<ureq::Error>(),
        Some(ureq::Error::StatusCode(429))
    )
}

/// A file in `%LOCALAPPDATA%\nutch\cache`.
pub fn cache_file(name: &str) -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(base).join("nutch").join("cache").join(name))
}

pub fn read_cache<T: serde::de::DeserializeOwned>(name: &str) -> Option<T> {
    let text = std::fs::read_to_string(cache_file(name)?).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn write_cache<T: serde::Serialize>(name: &str, value: &T) {
    let Some(path) = cache_file(name) else {
        return;
    };
    if let Some(folder) = path.parent() {
        // A failure shows in the write below.
        let _ = std::fs::create_dir_all(folder);
    }
    let written = serde_json::to_string(value)
        .map_err(std::io::Error::other)
        .and_then(|text| nutch_core::config::file::write_atomic(&path, &text));
    if let Err(err) = written {
        log::debug!("cannot write the {name} cache: {err}");
    }
}

/// Seconds since 1970.
pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}
