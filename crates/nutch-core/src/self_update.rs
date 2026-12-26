//! Nutch's own updates (D57): what GitHub says the latest release is, and when
//! one may be installed without getting in the way. Pure.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::activity::Payload;

/// The newest release that is neither a draft nor a prerelease.
pub const LATEST: &str = "https://api.github.com/repos/fmgoliveira/nutch/releases/latest";
/// What someone who did not use the installer is sent to.
pub const PAGE: &str = "https://github.com/fmgoliveira/nutch/releases/latest";
/// Only files from here are ever downloaded.
const FILES: &str = "https://github.com/fmgoliveira/nutch/releases/download/";
/// The id winget would list Nutch under.
pub const WINGET_ID: &str = "fmgoliveira.Nutch";
/// Far more than an installer takes.
const LARGEST: u64 = 100 * 1024 * 1024;

/// `major.minor.patch`, digits only, so that it can stand in a path as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Version(u32, u32, u32);

impl Version {
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('.').map(|part| {
            let digits = !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
            digits.then(|| part.parse().ok()).flatten()
        });
        let version = Version(parts.next()??, parts.next()??, parts.next()??);
        parts.next().is_none().then_some(version)
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// The installer of a release.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Setup {
    pub url: String,
    pub size: u64,
    /// The SHA-256 GitHub worked out when it was uploaded, in small hex.
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    pub version: Version,
    /// `None` when there is no installer that can be checked.
    pub setup: Option<Setup>,
}

/// Reads GitHub's answer. `None` is an answer that names no version.
pub fn parse_release(json: &str) -> Option<Release> {
    let release: Value = serde_json::from_str(json).ok()?;
    let unfinished = |key| release[key].as_bool() != Some(false);
    if unfinished("draft") || unfinished("prerelease") {
        return None;
    }
    let version = Version::parse(release["tag_name"].as_str()?.strip_prefix('v')?)?;
    let name = format!("nutch-{version}-setup.exe");
    let setup = release["assets"]
        .as_array()
        .and_then(|assets| assets.iter().find(|asset| asset["name"] == name.as_str()))
        .and_then(|asset| {
            let url = asset["browser_download_url"].as_str()?;
            let sha256 = asset["digest"].as_str()?.strip_prefix("sha256:")?;
            let size = asset["size"].as_u64()?;
            let sound = url == format!("{FILES}v{version}/{name}")
                && sha256.len() == 64
                && sha256.bytes().all(|b| b.is_ascii_hexdigit())
                && (1..=LARGEST).contains(&size);
            sound.then(|| Setup {
                url: url.to_owned(),
                size,
                sha256: sha256.to_ascii_lowercase(),
            })
        });
    Some(Release { version, setup })
}

/// What an update by itself must not interrupt.
#[derive(Clone, Copy, Debug, Default)]
pub struct Moment {
    /// The session is locked.
    pub locked: bool,
    /// Milliseconds since the last key or pointer move.
    pub idle_ms: u64,
    pub call: bool,
    /// A fullscreen app or a presentation, as Windows says.
    pub fullscreen: bool,
    /// A timer or a focus session is under way.
    pub timer: bool,
    /// Files are coming, going, or on a shelf that is not kept.
    pub files: bool,
}

/// How long nobody must have touched the PC.
pub const IDLE_MS: u64 = 5 * 60 * 1000;

pub fn may_install(now: &Moment) -> bool {
    let away = now.locked || now.idle_ms >= IDLE_MS;
    away && !(now.call || now.fullscreen || now.timer || now.files)
}

/// What the installer was started for, kept until Nutch starts again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attempt {
    pub version: Version,
    /// It did not work out, so it is not tried again unasked.
    pub failed: bool,
}

/// The words for the popup, in the shape of the daily word on updates.
pub fn note(text: String) -> Payload {
    Payload::Status {
        icon: '\u{E896}',
        text,
        color: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(tag: &str, url: &str, digest: &str) -> String {
        format!(
            "{{\"tag_name\":\"{tag}\",\"draft\":false,\"prerelease\":false,\"assets\":[\
             {{\"name\":\"nutch-0.8.0.zip\"}},\
             {{\"name\":\"nutch-0.8.0-setup.exe\",\"size\":5726998,\
             \"browser_download_url\":\"{url}\",\"digest\":\"{digest}\"}}]}}"
        )
    }

    const URL: &str =
        "https://github.com/fmgoliveira/nutch/releases/download/v0.8.0/nutch-0.8.0-setup.exe";

    #[test]
    fn versions_are_compared_by_number() {
        let v = |text| Version::parse(text);
        assert!(v("0.10.0") > v("0.9.9"));
        assert!(v("1.0.0") > v("0.99.0"));
        for bad in ["1.0", "1.0.0-rc1", "1.0.0.0", "1..0", "+1.0.0", "../x", ""] {
            assert_eq!(v(bad), None, "{bad}");
        }
    }

    #[test]
    fn reads_a_release() {
        let digest = format!("sha256:{}", "AB".repeat(32));
        let release = parse_release(&answer("v0.8.0", URL, &digest)).unwrap();
        assert_eq!(release.version.to_string(), "0.8.0");
        assert_eq!(release.setup.unwrap().sha256, "ab".repeat(32));
    }

    #[test]
    fn an_installer_that_cannot_be_checked_is_not_offered() {
        let digest = format!("sha256:{}", "ab".repeat(32));
        let elsewhere = "https://example.com/nutch-0.8.0-setup.exe";
        for json in [
            answer("v0.8.0", URL, ""),
            answer("v0.8.0", URL, "sha256:ab"),
            answer("v0.8.0", elsewhere, &digest),
            answer("v0.9.0", URL, &digest),
        ] {
            assert_eq!(parse_release(&json).unwrap().setup, None, "{json}");
        }
        assert_eq!(parse_release(&answer("nightly", URL, &digest)), None);
        assert_eq!(parse_release("{}"), None);
    }

    #[test]
    fn it_waits_until_nobody_is_there() {
        let away = Moment {
            idle_ms: IDLE_MS,
            ..Moment::default()
        };
        assert!(may_install(&away));
        assert!(!may_install(&Moment::default()));
        assert!(may_install(&Moment {
            locked: true,
            ..Moment::default()
        }));
        for busy in [
            Moment { call: true, ..away },
            Moment {
                fullscreen: true,
                ..away
            },
            Moment {
                timer: true,
                ..away
            },
            Moment {
                files: true,
                ..away
            },
        ] {
            assert!(!may_install(&busy), "{busy:?}");
        }
    }
}
