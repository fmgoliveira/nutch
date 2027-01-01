//! Nutch's own updates (D57): what GitHub says the latest release is, and when
//! one may be installed without getting in the way. Pure.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::activity::Payload;

/// The newest release that is neither a draft nor a prerelease.
const LATEST: &str = "https://api.github.com/repos/fmgoliveira/nutch/releases/latest";
/// The newest releases with the prereleases among them, for a release candidate.
const EVERY: &str = "https://api.github.com/repos/fmgoliveira/nutch/releases?per_page=20";
const PAGE: &str = "https://github.com/fmgoliveira/nutch/releases/latest";
const EVERY_PAGE: &str = "https://github.com/fmgoliveira/nutch/releases";
/// Only files from here are ever downloaded.
const FILES: &str = "https://github.com/fmgoliveira/nutch/releases/download/";
/// The id winget would list Nutch under.
pub const WINGET_ID: &str = "fmgoliveira.Nutch";
/// Far more than an installer takes.
const LARGEST: u64 = 100 * 1024 * 1024;

/// `major.minor.patch`, or `major.minor.patch-rc.number` for a release
/// candidate. Digits only, so that it can stand in a path as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Version(u32, u32, u32, Stage);

/// In this order: every candidate comes before the release itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
enum Stage {
    Candidate(u32),
    Final,
}

impl Version {
    pub fn parse(text: &str) -> Option<Self> {
        let number = |part: &str| {
            let digits = !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
            digits.then(|| part.parse().ok()).flatten()
        };
        let (numbers, stage) = match text.split_once("-rc.") {
            Some((numbers, candidate)) => (numbers, Stage::Candidate(number(candidate)?)),
            None => (text, Stage::Final),
        };
        let mut parts = numbers.split('.').map(number);
        let version = Version(parts.next()??, parts.next()??, parts.next()??, stage);
        parts.next().is_none().then_some(version)
    }

    fn is_candidate(self) -> bool {
        self.3 != Stage::Final
    }

    /// Where this version asks for newer ones: a candidate also hears of the
    /// candidates after it, everyone else only of finished releases.
    pub fn source(self) -> &'static str {
        if self.is_candidate() { EVERY } else { LATEST }
    }

    /// What someone who did not use the installer is sent to.
    pub fn page(self) -> &'static str {
        if self.is_candidate() {
            EVERY_PAGE
        } else {
            PAGE
        }
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)?;
        match self.3 {
            Stage::Candidate(number) => write!(f, "-rc.{number}"),
            Stage::Final => Ok(()),
        }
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

/// The newest release in GitHub's answer to [`Version::source`] of `now`, which
/// is one release or a list. `None` is an answer that names no version.
pub fn parse_release(json: &str, now: Version) -> Option<Release> {
    let answer: Value = serde_json::from_str(json).ok()?;
    match answer.as_array() {
        Some(list) => list
            .iter()
            .filter_map(|release| read_release(release, now))
            .max_by_key(|release| release.version),
        None => read_release(&answer, now),
    }
}

fn read_release(release: &Value, now: Version) -> Option<Release> {
    let unfinished = |key| release[key].as_bool() != Some(false);
    let version = Version::parse(release["tag_name"].as_str()?.strip_prefix('v')?)?;
    let early = version.is_candidate() || unfinished("prerelease");
    if unfinished("draft") || (early && !(now.is_candidate() && version.is_candidate())) {
        return None;
    }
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

/// Posted to Nutch's controller window by the settings app to look for a new
/// version at once (`WM_APP + 13`).
pub const CHECK_MESSAGE: u32 = 0x8000 + 13;

/// What to say after a check that was asked for. `latest` is `None` when the
/// check failed; `from_setup` is whether this Nutch can replace itself.
pub fn verdict(latest: Option<&Release>, now: Version, from_setup: bool) -> String {
    match latest {
        None => "Could not check for Nutch updates".into(),
        Some(release) if release.version <= now => "Nutch is up to date".into(),
        Some(release) if release.setup.is_none() && from_setup => {
            format!("Nutch {} is not ready to install yet", release.version)
        }
        Some(release) => format!("Nutch {} is there", release.version),
    }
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

    #[test]
    fn says_what_a_check_found() {
        let version = |text| Version::parse(text).unwrap();
        let release = Release {
            version: version("1.2.0"),
            setup: None,
        };
        let say = |latest, now, from_setup| verdict(latest, version(now), from_setup);
        assert_eq!(
            say(None, "1.1.0", true),
            "Could not check for Nutch updates"
        );
        assert_eq!(say(Some(&release), "1.2.0", true), "Nutch is up to date");
        assert_eq!(say(Some(&release), "1.1.0", false), "Nutch 1.2.0 is there");
        assert_eq!(
            say(Some(&release), "1.1.0", true),
            "Nutch 1.2.0 is not ready to install yet"
        );
    }

    fn answer(tag: &str, url: &str, digest: &str) -> String {
        format!(
            "{{\"tag_name\":\"{tag}\",\"draft\":false,\"prerelease\":false,\"assets\":[\
             {{\"name\":\"nutch-0.8.0.zip\"}},\
             {{\"name\":\"nutch-0.8.0-setup.exe\",\"size\":5726998,\
             \"browser_download_url\":\"{url}\",\"digest\":\"{digest}\"}}]}}"
        )
    }

    const NOW: Version = Version(0, 7, 1, Stage::Final);
    const URL: &str =
        "https://github.com/fmgoliveira/nutch/releases/download/v0.8.0/nutch-0.8.0-setup.exe";

    #[test]
    fn versions_are_compared_by_number() {
        let v = |text| Version::parse(text);
        assert!(v("0.10.0") > v("0.9.9"));
        assert!(v("1.0.0") > v("0.99.0"));
        for bad in [
            "1.0",
            "1.0.0-rc1",
            "1.0.0-rc.",
            "1.0.0-rc.1.2",
            "1.0.0-beta.1",
            "1.0.0.0",
            "1..0",
            "+1.0.0",
            "../x",
            "",
        ] {
            assert_eq!(v(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_candidate_comes_before_its_release() {
        let v = |text| Version::parse(text).unwrap();
        assert!(v("0.7.1") < v("1.0.0-rc.1"));
        assert!(v("1.0.0-rc.1") < v("1.0.0-rc.2"));
        assert!(v("1.0.0-rc.9") < v("1.0.0-rc.10"));
        assert!(v("1.0.0-rc.10") < v("1.0.0"));
        assert!(v("1.0.0") < v("1.0.1-rc.1"));
        assert_eq!(v("1.0.0-rc.1").to_string(), "1.0.0-rc.1");
        assert_eq!(v("1.0.0-rc.1").source(), EVERY);
        assert_eq!(v("1.0.0").source(), LATEST);
    }

    #[test]
    fn only_a_candidate_is_offered_candidates() {
        let entry = |version: &str, prerelease: bool, draft: bool| {
            let name = format!("nutch-{version}-setup.exe");
            serde_json::json!({
                "tag_name": format!("v{version}"),
                "prerelease": prerelease,
                "draft": draft,
                "assets": [{
                    "name": name,
                    "size": 5726998,
                    "browser_download_url": format!("{FILES}v{version}/{name}"),
                    "digest": format!("sha256:{}", "ab".repeat(32)),
                }],
            })
        };
        let newest = |list: &[Value], now: &str| {
            let json = Value::from(list.to_vec()).to_string();
            parse_release(&json, Version::parse(now).unwrap())
                .map(|release| (release.version.to_string(), release.setup.is_some()))
        };
        let old = entry("0.7.1", false, false);
        let first = entry("1.0.0-rc.1", true, false);
        let second = entry("1.0.0-rc.2", true, false);
        let done = entry("1.0.0", false, false);
        let is = |version: &str| Some((version.to_owned(), true));

        let early = [second.clone(), first.clone(), old.clone()];
        assert_eq!(newest(&early, "1.0.0-rc.1"), is("1.0.0-rc.2"));
        assert_eq!(newest(&early, "0.7.1"), is("0.7.1"));
        // The order of the list does not matter.
        let all = [second, done, first.clone(), old];
        assert_eq!(newest(&all, "1.0.0-rc.1"), is("1.0.0"));
        assert_eq!(newest(&all, "1.0.0"), is("1.0.0"));

        let hidden = [entry("1.0.0", false, true), entry("1.0.0", true, false)];
        assert_eq!(newest(&hidden, "1.0.0-rc.1"), None);
        // Marked as finished by mistake.
        let slip = entry("1.0.0-rc.1", false, false).to_string();
        assert_eq!(parse_release(&slip, Version::parse("0.8.0").unwrap()), None);
    }

    #[test]
    fn reads_a_release() {
        let digest = format!("sha256:{}", "AB".repeat(32));
        let release = parse_release(&answer("v0.8.0", URL, &digest), NOW).unwrap();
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
            assert_eq!(parse_release(&json, NOW).unwrap().setup, None, "{json}");
        }
        assert_eq!(parse_release(&answer("nightly", URL, &digest), NOW), None);
        assert_eq!(parse_release("{}", NOW), None);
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
