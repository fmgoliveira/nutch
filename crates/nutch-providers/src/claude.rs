//! Claude usage from the OAuth usage endpoint with Claude Code's own token
//! (D14). The token is read for each request, sent only to Anthropic and never
//! logged or kept. Once it has expired and Claude Code has not renewed it,
//! Nutch renews it as Claude Code would and writes the new tokens back into
//! Claude Code's file, only if the file did not change meanwhile.

use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::time::Duration;

use std::hash::{DefaultHasher, Hash, Hasher};

use nutch_core::claude::{Record, Usage, hold, parse};
use nutch_core::claude_token;
use nutch_core::msg::Msg;
use nutch_core::provider::{Demand, Provider, ProviderConfig, Result};
use serde::{Deserialize, Serialize};

use crate::http;
use crate::poll::{Poller, Signal, Source};

const URL: &str = "https://api.anthropic.com/api/oauth/usage";
const BETA: &str = "oauth-2025-04-20";
const CACHE: &str = "claude_usage.json";

#[derive(Clone)]
pub struct Commands(std::sync::mpsc::Sender<Signal>);

impl Commands {
    /// Fetches now, whatever the cache says.
    pub fn refresh(&self) {
        // The receiver only goes away on shutdown.
        let _ = self.0.send(Signal::Now);
    }
}

#[derive(Default)]
pub struct ClaudeProvider(Poller);

impl ClaudeProvider {
    pub fn new() -> (Self, Commands) {
        let provider = Self::default();
        let commands = Commands(provider.0.signals.clone());
        (provider, commands)
    }
}

impl Provider for ClaudeProvider {
    fn id(&self) -> &'static str {
        "claude"
    }

    fn start(&mut self, tx: Sender<Msg>, cfg: &ProviderConfig) -> Result<()> {
        let claude = &cfg.widgets.claude;
        let interval = Duration::from_millis(claude.interval.as_millis().max(10_000));
        let ttl = claude.cache_ttl.as_millis() / 1000;
        self.0.start("claude", move || {
            Ok(Poll {
                tx,
                interval,
                ttl,
                forced: false,
                refusals: 0,
                held_until: 0,
                renewal: Renewal::default(),
            })
        })
    }

    fn set_demand(&mut self, demand: Demand) {
        self.0.demand(demand);
    }

    fn stop(&mut self) {
        self.0.stop();
    }
}

fn credentials_file() -> Option<PathBuf> {
    let folder = match std::env::var_os("CLAUDE_CONFIG_DIR").filter(|v| !v.is_empty()) {
        Some(folder) => PathBuf::from(folder),
        None => PathBuf::from(std::env::var_os("USERPROFILE")?).join(".claude"),
    };
    Some(folder.join(".credentials.json"))
}

/// No `Debug`: the token must not find its way into a message.
#[derive(Deserialize)]
struct Credentials {
    #[serde(rename = "claudeAiOauth")]
    oauth: OAuth,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OAuth {
    access_token: String,
    /// Milliseconds since 1970.
    expires_at: Option<u64>,
}

fn credentials() -> Option<OAuth> {
    let text = std::fs::read_to_string(credentials_file()?).ok()?;
    // A parse error could quote the file, so it is not reported.
    serde_json::from_str::<Credentials>(&text)
        .ok()
        .map(|c| c.oauth)
}

fn fingerprint(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// When Nutch may next renew the token. Only a fingerprint of the file is
/// kept, never its text.
#[derive(Default)]
struct Renewal {
    failures: u32,
    held_until: u64,
    /// The file the service refused to renew: not tried again until it
    /// changes (Claude Code signed in again).
    refused: Option<u64>,
}

impl Renewal {
    /// Renews the token in Claude Code's file. True when the file now holds a
    /// new token.
    fn renew(&mut self, now: u64, ttl: u64) -> bool {
        let Some(path) = credentials_file() else {
            return false;
        };
        let Ok(before) = std::fs::read_to_string(&path) else {
            return false;
        };
        if now < self.held_until || self.refused == Some(fingerprint(&before)) {
            return false;
        }
        let Some(body) = claude_token::request(&before) else {
            return false;
        };
        let answer = match http::post_json(claude_token::URL, &body) {
            Ok(answer) => answer,
            Err(err) => {
                // 400 and 401 are a refresh token the service no longer takes;
                // asking again with it cannot help.
                if matches!(http::status(err.as_ref()), Some(400 | 401)) {
                    self.refused = Some(fingerprint(&before));
                    log::warn!(
                        "claude: the token cannot be renewed ({err}); sign in to Claude Code"
                    );
                } else {
                    self.failures = self.failures.saturating_add(1);
                    let wait = hold(ttl, self.failures);
                    self.held_until = now + wait;
                    log::info!("claude: cannot renew the token ({err}); trying again in {wait} s");
                }
                return false;
            }
        };
        self.failures = 0;
        self.held_until = 0;
        // Claude Code may have renewed it meanwhile; its file wins.
        if std::fs::read_to_string(&path).ok().as_deref() != Some(before.as_str()) {
            log::info!("claude: Claude Code renewed the token meanwhile");
            return true;
        }
        let Some(after) = claude_token::apply(&before, &answer, now.saturating_mul(1000)) else {
            log::warn!("claude: a token answer that cannot be read");
            return false;
        };
        match nutch_core::config::file::write_atomic(&path, &after) {
            Ok(()) => {
                log::info!("claude: renewed Claude Code's token");
                true
            }
            Err(err) => {
                log::warn!("claude: cannot save the renewed token: {err}");
                false
            }
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Cached {
    record: Record,
    fetched_at: u64,
}

struct Poll {
    tx: Sender<Msg>,
    interval: Duration,
    /// Seconds a fetched record is good for.
    ttl: u64,
    forced: bool,
    /// "Too many requests" answers in a row, and until when not to ask again.
    refusals: u32,
    held_until: u64,
    renewal: Renewal,
}

impl Poll {
    /// `None` without Claude Code's credentials.
    fn read(&mut self) -> Option<Usage> {
        let mut oauth = credentials()?;
        let now = http::unix_now();
        if claude_token::due(oauth.expires_at, now.saturating_mul(1000))
            && self.renewal.renew(now, self.ttl)
        {
            oauth = credentials()?;
            // New figures right away rather than after `cache_ttl`.
            self.forced = true;
        }
        let stale = oauth.expires_at.is_some_and(|at| at / 1000 < now);
        let cached: Option<Cached> = http::read_cache(CACHE);
        let fresh = cached
            .as_ref()
            .is_some_and(|c| now.saturating_sub(c.fetched_at) < self.ttl);
        let forced = std::mem::take(&mut self.forced);
        let mut record = cached.map(|c| c.record);
        // A forced fetch asks even while being held off.
        if !stale && (forced || (!fresh && now >= self.held_until)) {
            let bearer = format!("Bearer {}", oauth.access_token);
            let headers = [("authorization", bearer.as_str()), ("anthropic-beta", BETA)];
            let answer = http::get(URL, &headers);
            if answer.is_ok() {
                self.refusals = 0;
                self.held_until = 0;
            }
            match answer {
                Ok(body) => match parse(&body) {
                    Some(new) => {
                        http::write_cache(
                            CACHE,
                            &Cached {
                                record: new.clone(),
                                fetched_at: now,
                            },
                        );
                        record = Some(new);
                    }
                    None => log::warn!("claude: an answer that cannot be read"),
                },
                // The last figures stay. Asking on while rate limited keeps
                // it that way.
                Err(err) if http::too_many(err.as_ref()) => {
                    self.refusals = self.refusals.saturating_add(1);
                    let wait = hold(self.ttl, self.refusals);
                    self.held_until = now + wait;
                    log::info!("claude: {err}; asking again in {wait} s");
                }
                Err(err) => log::info!("claude: {err}"),
            }
        }
        // A window whose reset has passed reads 0 % until the next answer,
        // rather than its old figure with "0 m" left.
        let record = record.map(|r| r.as_of(now));
        Some(Usage { record, stale })
    }
}

impl Source for Poll {
    fn sample(&mut self) -> Option<Duration> {
        let usage = self.read();
        self.tx.send(Msg::Claude(usage)).ok()?;
        Some(self.interval)
    }

    fn force(&mut self) {
        self.forced = true;
    }
}
