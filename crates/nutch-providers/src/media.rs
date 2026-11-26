//! Now playing, from `GlobalSystemMediaTransportControlsSessionManager`.
//!
//! One thread owns the session objects. Their events only wake it; it then
//! reads what it needs. Album art is read and decoded once per track.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use nutch_core::media::{Command, Media, Repeat, tint, to_pause};
use nutch_core::msg::Msg;
use nutch_core::provider::{Demand, Provider, ProviderConfig, Result};
use nutch_core::store::Pixels;
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionMediaProperties as Properties,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Media::MediaPlaybackAutoRepeatMode as RepeatMode;
use windows::Storage::Streams::DataReader;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

use crate::image;

/// 100 ns units between 1601 and 1970, the epochs of Windows and Unix time.
const WINDOWS_EPOCH_OFFSET: i64 = 116_444_736_000_000_000;
/// Album art above this size is not read.
const MAX_ART_BYTES: u64 = 8 * 1024 * 1024;

enum Signal {
    /// Another session became current.
    Session,
    /// Players came or went.
    Sessions,
    /// Some player started or stopped.
    Playback,
    /// The current one changed.
    Changed,
    Command(Command),
    Stop,
}

#[derive(Clone)]
pub struct Commands(Sender<Signal>);

impl Commands {
    pub fn run(&self, command: Command) {
        // The receiver only goes away on shutdown.
        let _ = self.0.send(Signal::Command(command));
    }
}

pub struct MediaProvider {
    signals: Sender<Signal>,
    receiver: Option<Receiver<Signal>>,
    /// The side of the compact and expanded album art, in pixels.
    art: (u32, u32),
}

impl MediaProvider {
    pub fn new(art: (u32, u32)) -> (Self, Commands) {
        let (tx, rx) = mpsc::channel();
        let provider = Self {
            signals: tx.clone(),
            receiver: Some(rx),
            art,
        };
        (provider, Commands(tx))
    }
}

impl Provider for MediaProvider {
    fn id(&self) -> &'static str {
        "media"
    }

    fn start(&mut self, tx: Sender<Msg>, cfg: &ProviderConfig) -> Result<()> {
        let pause_others = cfg.widgets.media.pause_others;
        let receiver = self.receiver.take().ok_or("already started")?;
        let signals = self.signals.clone();
        let art = self.art;
        thread::Builder::new().name("media".into()).spawn(move || {
            if let Err(err) = run(&tx, &signals, &receiver, art, pause_others) {
                log::warn!("media: {err}");
            }
        })?;
        Ok(())
    }

    /// Events are pushed whether or not they are on screen.
    fn set_demand(&mut self, _: Demand) {}

    fn stop(&mut self) {
        // The thread may have ended already.
        let _ = self.signals.send(Signal::Stop);
    }
}

/// Every player, watched so that one starting can pause the rest.
struct Players {
    sessions: Vec<(Session, i64)>,
    /// Those playing at the last look, by app.
    playing: Vec<String>,
}

impl Players {
    fn watch(&mut self, manager: &Manager, signals: &Sender<Signal>) -> Result<()> {
        self.unwatch();
        for session in manager.GetSessions()? {
            let changed = signals.clone();
            let token = session.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
                // Fails only on shutdown.
                let _ = changed.send(Signal::Playback);
                Ok(())
            }))?;
            self.sessions.push((session, token));
        }
        Ok(())
    }

    fn unwatch(&mut self) {
        for (session, token) in self.sessions.drain(..) {
            // Fails if the player is gone, which is fine.
            let _ = session.RemovePlaybackInfoChanged(token);
        }
    }

    fn now_playing(&self) -> Vec<String> {
        self.sessions
            .iter()
            .filter(|(session, _)| is_playing(session))
            .filter_map(|(session, _)| app_of(session))
            .collect()
    }

    /// Pauses the players that were playing when another one started.
    fn arbitrate(&mut self) {
        let now = self.now_playing();
        let pause = to_pause(&self.playing, &now);
        for (session, _) in &self.sessions {
            if app_of(session).is_some_and(|app| pause.contains(&app))
                && let Err(err) = session
                    .TryPauseAsync()
                    .and_then(|operation| operation.join())
            {
                log::warn!("cannot pause another player: {err}");
            }
        }
        self.playing = now.into_iter().filter(|app| !pause.contains(app)).collect();
    }
}

impl Drop for Players {
    fn drop(&mut self) {
        self.unwatch();
    }
}

fn app_of(session: &Session) -> Option<String> {
    session
        .SourceAppUserModelId()
        .ok()
        .map(|app| app.to_string())
}

fn is_playing(session: &Session) -> bool {
    session
        .GetPlaybackInfo()
        .and_then(|info| info.PlaybackStatus())
        .is_ok_and(|status| status == Status::Playing)
}

/// The current session and its event registrations, removed on drop.
struct Watched {
    session: Session,
    tokens: [i64; 3],
}

impl Watched {
    fn new(session: Session, signals: &Sender<Signal>) -> Result<Self> {
        let wake = |signals: Sender<Signal>| {
            move || {
                // Fails only on shutdown.
                let _ = signals.send(Signal::Changed);
            }
        };
        let properties = wake(signals.clone());
        let playback = wake(signals.clone());
        let timeline = wake(signals.clone());
        let tokens = [
            session.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
                properties();
                Ok(())
            }))?,
            session.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
                playback();
                Ok(())
            }))?,
            session.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| {
                timeline();
                Ok(())
            }))?,
        ];
        Ok(Self { session, tokens })
    }
}

impl Drop for Watched {
    fn drop(&mut self) {
        // Fails if the player is gone, which is fine.
        let _ = self.session.RemoveMediaPropertiesChanged(self.tokens[0]);
        let _ = self.session.RemovePlaybackInfoChanged(self.tokens[1]);
        let _ = self.session.RemoveTimelinePropertiesChanged(self.tokens[2]);
    }
}

fn run(
    tx: &Sender<Msg>,
    signals: &Sender<Signal>,
    receiver: &Receiver<Signal>,
    art: (u32, u32),
    pause_others: bool,
) -> Result<()> {
    // SAFETY: once on this thread, which only uses COM in the multithreaded
    // apartment.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let manager = Manager::RequestAsync()?.join()?;
    let changed = signals.clone();
    manager.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
        // Fails only on shutdown.
        let _ = changed.send(Signal::Session);
        Ok(())
    }))?;

    let mut players = Players {
        sessions: Vec::new(),
        playing: Vec::new(),
    };
    if pause_others {
        let changed = signals.clone();
        manager.SessionsChanged(&TypedEventHandler::new(move |_, _| {
            // Fails only on shutdown.
            let _ = changed.send(Signal::Sessions);
            Ok(())
        }))?;
        players.watch(&manager, signals)?;
        // What already plays at start-up is left alone.
        players.playing = players.now_playing();
    }
    let mut watched: Option<Watched> = None;
    let mut last: Option<Arc<Media>> = None;
    let _ = signals.send(Signal::Session);
    while let Ok(signal) = receiver.recv() {
        match signal {
            Signal::Stop => break,
            Signal::Sessions => {
                if let Err(err) = players.watch(&manager, signals) {
                    log::warn!("media players: {err}");
                }
                players.arbitrate();
                continue;
            }
            Signal::Playback => {
                players.arbitrate();
                continue;
            }
            Signal::Command(command) => {
                if let Some(watched) = &watched
                    && let Err(err) = send(&watched.session, command)
                {
                    log::warn!("media command: {err}");
                }
                continue;
            }
            Signal::Session => {
                watched = None;
                // No current session reads as an error.
                if let Ok(session) = manager.GetCurrentSession() {
                    watched = Watched::new(session, signals)
                        .inspect_err(|err| log::warn!("media session: {err}"))
                        .ok();
                }
            }
            Signal::Changed => {}
        }
        let media = watched
            .as_ref()
            .and_then(|watched| {
                read(&watched.session, last.as_deref(), art)
                    .inspect_err(|err| log::debug!("media read: {err}"))
                    .ok()
                    .flatten()
            })
            .map(Arc::new);
        if media != last {
            last = media.clone();
            if tx.send(Msg::Media(media)).is_err() {
                break;
            }
        }
    }
    Ok(())
}

fn send(session: &Session, command: Command) -> Result<()> {
    let operation = match command {
        Command::Previous => session.TrySkipPreviousAsync()?,
        Command::PlayPause => session.TryTogglePlayPauseAsync()?,
        Command::Next => session.TrySkipNextAsync()?,
        Command::Shuffle(on) => session.TryChangeShuffleActiveAsync(on)?,
        Command::Repeat(repeat) => session.TryChangeAutoRepeatModeAsync(match repeat {
            Repeat::Off => RepeatMode::None,
            Repeat::Track => RepeatMode::Track,
            Repeat::All => RepeatMode::List,
        })?,
        Command::Seek(milliseconds) => {
            let start = session.GetTimelineProperties()?.StartTime()?.Duration;
            session.TryChangePlaybackPositionAsync(start + milliseconds as i64 * 10_000)?
        }
    };
    operation.join()?;
    Ok(())
}

fn read(session: &Session, last: Option<&Media>, art: (u32, u32)) -> Result<Option<Media>> {
    let properties = session.TryGetMediaPropertiesAsync()?.join()?;
    let title = properties.Title()?.to_string();
    if title.is_empty() {
        return Ok(None);
    }
    let artist = properties.Artist()?.to_string();
    let info = session.GetPlaybackInfo()?;
    let playing = info.PlaybackStatus()? == Status::Playing;
    let controls = info.Controls()?;
    let shuffle = controls
        .IsShuffleEnabled()?
        .then(|| info.IsShuffleActive().and_then(|value| value.Value()).ok())
        .flatten();
    let repeat = controls
        .IsRepeatEnabled()?
        .then(|| info.AutoRepeatMode().and_then(|value| value.Value()).ok())
        .flatten()
        .map(|mode| match mode {
            RepeatMode::Track => Repeat::Track,
            RepeatMode::List => Repeat::All,
            _ => Repeat::Off,
        });
    let can_seek = controls.IsPlaybackPositionEnabled()?;

    let timeline = session.GetTimelineProperties()?;
    let milliseconds = |ticks: i64| (ticks.max(0) / 10_000) as u64;
    let start = timeline.StartTime()?.Duration;
    let duration_ms = milliseconds(timeline.EndTime()?.Duration - start);
    let mut position_ms = milliseconds(timeline.Position()?.Duration - start);
    // The position is as old as the last update.
    let updated = timeline.LastUpdatedTime()?.UniversalTime - WINDOWS_EPOCH_OFFSET;
    if playing && updated > 0 {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or(Duration::ZERO);
        let age = (now.as_millis() as u64).saturating_sub(updated as u64 / 10_000);
        position_ms = position_ms.saturating_add(age.min(duration_ms));
    }
    if duration_ms > 0 {
        position_ms = position_ms.min(duration_ms);
    }

    let mut media = Media {
        app: app_of(session).unwrap_or_default(),
        title,
        artist,
        playing,
        position_ms,
        duration_ms,
        read_at: Instant::now(),
        art_small: None,
        art_large: None,
        tint: None,
        shuffle,
        repeat,
        can_seek,
    };
    // The art of the track already read is kept; a track still without any is
    // tried again, since players often send it late.
    match last.filter(|last| last.same_track(&media) && last.art_small.is_some()) {
        Some(last) => {
            media.art_small = last.art_small.clone();
            media.art_large = last.art_large.clone();
            media.tint = last.tint;
        }
        None => match read_art(&properties, art) {
            Ok((small, large)) => {
                media.tint = tint(&small);
                media.art_small = Some(Arc::new(small));
                media.art_large = Some(Arc::new(large));
            }
            Err(err) => log::debug!("no album art: {err}"),
        },
    }
    Ok(Some(media))
}

fn read_art(properties: &Properties, (small, large): (u32, u32)) -> Result<(Pixels, Pixels)> {
    let stream = properties.Thumbnail()?.OpenReadAsync()?.join()?;
    let size = stream.Size()?;
    if size == 0 || size > MAX_ART_BYTES {
        return Err("unusable thumbnail size".into());
    }
    let reader = DataReader::CreateDataReader(&stream)?;
    reader.LoadAsync(size as u32)?.join()?;
    let mut encoded = vec![0u8; size as usize];
    reader.ReadBytes(&mut encoded)?;
    Ok((
        image::decode(&encoded, small)?,
        image::decode(&encoded, large)?,
    ))
}
