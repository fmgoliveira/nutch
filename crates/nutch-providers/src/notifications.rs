//! The notification center through `UserNotificationListener`. Changes come
//! from its `NotificationChanged` event; where Windows refuses that to a
//! desktop app, from the shell's undocumented notification state, as YASB does.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

use nutch_core::msg::Msg;
use nutch_core::notifications::{Inbox, Notification, image_path, lines};
use nutch_core::provider::{Demand, Provider, ProviderConfig, Result};
use nutch_core::store::Pixels;
use windows::Data::Xml::Dom::{IXmlNode, XmlElement};
use windows::Foundation::{Size, TypedEventHandler};
use windows::Storage::Streams::DataReader;
use windows::UI::Notifications::Management::{
    UserNotificationListener, UserNotificationListenerAccessStatus,
};
use windows::UI::Notifications::{
    KnownNotificationBindings, NotificationKinds, ToastNotificationManager, UserNotification,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::core::{HSTRING, Interface};

use crate::image;
use crate::shell_icon;
use crate::wnf::Subscription;

/// `WNF_SHEL_NOTIFICATIONS` and `WNF_SHEL_NOTIFICATION_TOTAL`.
const STATES: [u64; 2] = [0x0D83_063E_A3BC_1035, 0x0D83_063E_A3B8_D035];
/// A burst of changes is read once.
const SETTLE: Duration = Duration::from_millis(150);
/// An app's logo is refused above this many bytes.
const LARGEST_LOGO: u64 = 1 << 21;

enum Signal {
    Changed,
    Dismiss(Vec<u32>),
    Stop,
}

#[derive(Clone)]
pub struct Commands(Sender<Signal>);

impl Commands {
    /// Removes these from the notification center.
    pub fn dismiss(&self, ids: Vec<u32>) {
        // The receiver only goes away on shutdown.
        let _ = self.0.send(Signal::Dismiss(ids));
    }
}

pub struct NotificationsProvider {
    signals: Sender<Signal>,
    receiver: Option<Receiver<Signal>>,
    /// The side of an app's logo, in pixels.
    icon: u32,
}

impl NotificationsProvider {
    pub fn new(icon: u32) -> (Self, Commands) {
        let (tx, rx) = mpsc::channel();
        let provider = Self {
            signals: tx.clone(),
            receiver: Some(rx),
            icon,
        };
        (provider, Commands(tx))
    }
}

impl Provider for NotificationsProvider {
    fn id(&self) -> &'static str {
        "notifications"
    }

    fn start(&mut self, tx: Sender<Msg>, _: &ProviderConfig) -> Result<()> {
        let receiver = self.receiver.take().ok_or("already started")?;
        let signals = self.signals.clone();
        let icon = self.icon;
        thread::Builder::new()
            .name("notifications".into())
            .spawn(move || {
                if let Err(err) = run(&tx, signals, &receiver, icon) {
                    log::warn!("notifications: {err}");
                }
            })?;
        Ok(())
    }

    fn set_demand(&mut self, _: Demand) {}

    fn stop(&mut self) {
        let _ = self.signals.send(Signal::Stop);
    }
}

/// An app's logo, scaled to `side` pixels.
fn logo(notification: &UserNotification, side: u32) -> Result<Pixels> {
    let wanted = Size {
        Width: side as f32,
        Height: side as f32,
    };
    let stream = notification
        .AppInfo()?
        .DisplayInfo()?
        .GetLogo(wanted)?
        .OpenReadAsync()?
        .join()?;
    let size = stream.Size()?;
    if size == 0 || size > LARGEST_LOGO {
        return Err("unusable logo size".into());
    }
    let reader = DataReader::CreateDataReader(&stream)?;
    reader.LoadAsync(size as u32)?.join()?;
    let mut encoded = vec![0; size as usize];
    reader.ReadBytes(&mut encoded)?;
    image::decode(&encoded, side)
}

/// The text lines of the toast.
fn texts(notification: &UserNotification) -> windows::core::Result<Vec<String>> {
    let binding = notification
        .Notification()?
        .Visual()?
        .GetBinding(&KnownNotificationBindings::ToastGeneric()?)?;
    binding
        .GetTextElements()?
        .into_iter()
        .map(|element| Ok(element.Text()?.to_string()))
        .collect()
}

/// The pictures of a toast, which the listener does not carry; they are in
/// the XML the sender's own history keeps.
#[derive(Clone, Default)]
struct Pictures {
    texts: Vec<String>,
    avatar: Option<PathBuf>,
    round: bool,
    hero: Option<PathBuf>,
}

fn attribute(node: &IXmlNode, name: &str) -> String {
    node.cast::<XmlElement>()
        .and_then(|element| element.GetAttribute(&HSTRING::from(name)))
        .map(|value| value.to_string())
        .unwrap_or_default()
}

/// The pictures of the toasts an app's history holds.
fn history(app: &str, family: &str) -> Vec<Pictures> {
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let (Some(local), false) = (local, app.is_empty()) else {
        return Vec::new();
    };
    let found = (|| -> windows::core::Result<Vec<Pictures>> {
        let toasts = ToastNotificationManager::History()?.GetHistoryWithId(&HSTRING::from(app))?;
        let mut all = Vec::new();
        for toast in toasts {
            // Windows empties all but the newest few entries.
            let Ok(xml) = toast.Content() else { continue };
            let nodes = |path: &str| -> windows::core::Result<Vec<IXmlNode>> {
                let list = xml.SelectNodes(&HSTRING::from(path))?;
                (0..list.Length()?).map(|index| list.Item(index)).collect()
            };
            let mut pictures = Pictures::default();
            for node in nodes("/toast/visual/binding//text")? {
                let text = node.InnerText().map(|t| t.to_string()).unwrap_or_default();
                if attribute(&node, "placement") != "attribution" && !text.trim().is_empty() {
                    pictures.texts.push(text);
                }
            }
            for node in nodes("/toast/visual/binding//image")? {
                let path = image_path(&attribute(&node, "src"), &local, family)
                    .filter(|path| path.is_file());
                let Some(path) = path else { continue };
                if attribute(&node, "placement") == "appLogoOverride" {
                    pictures.round = attribute(&node, "hint-crop") == "circle";
                    pictures.avatar = Some(path);
                } else if pictures.hero.is_none() {
                    pictures.hero = Some(path);
                }
            }
            all.push(pictures);
        }
        Ok(all)
    })();
    found
        .inspect_err(|err| log::debug!("no toast history for {app}: {err}"))
        .unwrap_or_default()
}

/// The history entry whose text is this notification's; the history has no
/// notification ids.
fn pictures_of(history: &[Pictures], texts: &[String]) -> Pictures {
    let wanted = lines(texts);
    history
        .iter()
        .find(|entry| lines(&entry.texts) == wanted)
        .cloned()
        .unwrap_or_default()
}

fn read(
    listener: &UserNotificationListener,
    icons: &mut HashMap<String, Option<Arc<Pixels>>>,
    side: u32,
) -> windows::core::Result<Vec<Notification>> {
    let all = listener
        .GetNotificationsAsync(NotificationKinds::Toast)?
        .join()?;
    let mut list = Vec::new();
    let mut histories: HashMap<String, Vec<Pictures>> = HashMap::new();
    for notification in all {
        let Ok(id) = notification.Id() else { continue };
        // Some senders do not say who they are.
        let info = notification.AppInfo().ok();
        let app = info
            .as_ref()
            .and_then(|info| info.AppUserModelId().ok())
            .map(|id| id.to_string())
            .unwrap_or_default();
        let app_name = info
            .as_ref()
            .and_then(|info| info.DisplayInfo().ok())
            .and_then(|display| display.DisplayName().ok())
            .map(|name| name.to_string())
            .unwrap_or_default();
        let icon = icons
            .entry(app.clone())
            .or_insert_with(|| {
                logo(&notification, side)
                    // Desktop apps often have no logo here; the shell knows
                    // their icon.
                    .or_else(|_| shell_icon::of_app(&app, side))
                    .inspect_err(|err| log::debug!("no logo for {app}: {err}"))
                    .ok()
                    .map(Arc::new)
            })
            .clone();
        let texts = texts(&notification).unwrap_or_default();
        let family = info
            .as_ref()
            .and_then(|info| info.PackageFamilyName().ok())
            .map(|name| name.to_string())
            .unwrap_or_default();
        let pictures = pictures_of(
            histories
                .entry(app.clone())
                .or_insert_with(|| history(&app, &family)),
            &texts,
        );
        let (title, body) = lines(&texts);
        list.push(Notification {
            id,
            app,
            title: if title.is_empty() {
                app_name.clone()
            } else {
                title
            },
            app_name,
            body,
            created: notification
                .CreationTime()
                .map(|time| time.UniversalTime)
                .unwrap_or_default(),
            icon,
            avatar: pictures.avatar,
            round: pictures.round,
            hero: pictures.hero,
        });
    }
    Ok(list)
}

fn run(
    tx: &Sender<Msg>,
    signals: Sender<Signal>,
    receiver: &Receiver<Signal>,
    side: u32,
) -> Result<()> {
    // SAFETY: once on this thread, which only uses the multithreaded apartment.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    if windows::ApplicationModel::Package::Current().is_err() {
        log::warn!("no access to notifications: no package identity");
        tx.send(Msg::Notifications(Inbox::Unpackaged))?;
        return Ok(());
    }
    let listener = UserNotificationListener::Current()?;
    let access = listener.RequestAccessAsync()?.join()?;
    if access != UserNotificationListenerAccessStatus::Allowed {
        log::warn!("no access to notifications: {access:?}");
        tx.send(Msg::Notifications(Inbox::Denied))?;
        return Ok(());
    }

    let changed = signals.clone();
    let event = listener.NotificationChanged(&TypedEventHandler::new(move |_, _| {
        let _ = changed.send(Signal::Changed);
        Ok(())
    }));
    let mut watches = Vec::new();
    if let Err(err) = &event {
        log::info!("no NotificationChanged event ({err}); watching the shell's state");
        for state in STATES {
            let changed = signals.clone();
            match Subscription::new(state, move || {
                let _ = changed.send(Signal::Changed);
            }) {
                Ok(watch) => watches.push(watch),
                Err(err) => log::warn!("cannot watch notifications: {err}"),
            }
        }
    }

    let mut icons = HashMap::new();
    let mut last: Option<Vec<Notification>> = None;
    loop {
        match read(&listener, &mut icons, side) {
            Ok(list) => {
                if last.as_ref() != Some(&list) {
                    last = Some(list.clone());
                    let inbox = Inbox::Listed(Arc::new(list));
                    if tx.send(Msg::Notifications(inbox)).is_err() {
                        break;
                    }
                }
            }
            Err(err) => log::warn!("cannot read notifications: {err}"),
        }
        let mut next = receiver.recv().unwrap_or(Signal::Stop);
        // Take in everything a burst brings before reading again.
        loop {
            match next {
                Signal::Changed => {}
                Signal::Dismiss(ids) => {
                    for id in ids {
                        if let Err(err) = listener.RemoveNotification(id) {
                            log::debug!("cannot remove notification {id}: {err}");
                        }
                    }
                }
                Signal::Stop => {
                    if let Ok(&token) = event.as_ref() {
                        let _ = listener.RemoveNotificationChanged(token);
                    }
                    return Ok(());
                }
            }
            next = match receiver.recv_timeout(SETTLE) {
                Ok(signal) => signal,
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => Signal::Stop,
            };
        }
    }
    Ok(())
}
