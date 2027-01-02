//! The linked phone on the UI thread (D47): when its link runs, what its news
//! looks like, its share of the Inbox, and the files and the network that go
//! between it and Windows.

use std::collections::BTreeSet;
use std::sync::Arc;

use nutch_core::action::Action;
use nutch_core::activity::{self, DropTo, Kind, Payload};
use nutch_core::config::{self, View};
use nutch_core::island::Event;
use nutch_core::notifications::{self, Inbox};
use nutch_core::phone::{self, CallState, Command, News, Phones};
use nutch_core::phone_desk::{Desk, Order};
use nutch_core::tokens;
use nutch_core::wifi::{self, Security};
use nutch_providers::phone::{self as provider, Link};
use windows::Win32::UI::WindowsAndMessaging::KillTimer;

use super::{App, WARNING, max_scale};
use crate::phone_desk;
use crate::pick_files;
use crate::system;
use crate::ui::pages::inbox;

const PHONE: char = '\u{E8EA}';
const CALL: char = '\u{E717}';
const PASTE: char = '\u{E77F}';
const LINK: char = '\u{E71B}';
const SENT: char = '\u{E898}';
const HOTSPOT: char = '\u{E704}';

/// One-shot controller timer that gives up on the hotspot.
pub const HOTSPOT_TIMER: usize = 12;
const LOOKING_MS: u32 = 8_000;
const JOINING_MS: u32 = 20_000;
/// One-shot controller timer that stops letting unknown phones in.
pub const PAIRING_TIMER: usize = 13;
const PAIRING_MS: u32 = 5 * 60_000;

/// One-shot controller timer that lists a phone's copy again.
pub const TWINS_TIMER: usize = 17;

/// Battery levels to warn at unless the config has others.
const LOW_AT: [u8; 1] = [20];

/// Joining the phone's hotspot.
#[derive(Default)]
enum Hotspot {
    #[default]
    Idle,
    /// Not yet among the networks in range.
    Looking,
    Joining(String),
}

/// What the UI thread keeps for the phone.
#[derive(Default)]
pub struct Linked {
    /// The link, with the settings and battery levels it was started with.
    link: Option<(Link, config::Phone, Vec<u8>)>,
    /// The user is linking a phone, so the link stays without one.
    pairing: bool,
    /// Open the Phone view once it has something to show.
    opens: bool,
    /// The Phone view was on screen when last asked.
    looking: bool,
    /// The Inbox as Windows has it, without the phone's share.
    pub windows: Option<Inbox>,
    /// The virtual files being written go on to the phone.
    pub sends_saved: bool,
    hotspot: Hotspot,
    /// The window of the settings app that follows the linking, and what it
    /// was told last.
    desk: Option<(isize, Desk)>,
}

fn is_folder(path: &str) -> bool {
    std::path::Path::new(path).is_dir()
}

/// Whether an iPhone may come over Bluetooth, without being linked.
fn has_iphone(settings: &config::Phone) -> bool {
    settings.iphone && settings.notifications
}

impl App {
    /// Starts or stops the link as the settings and pairings want it. One
    /// that runs with the same settings is left alone.
    pub(super) fn watch_phone(&mut self) {
        let settings = self.config.widgets.phone.clone();
        let wanted = settings.enabled
            && (self.phone.pairing || has_iphone(&settings) || provider::is_paired());
        if !wanted {
            return self.stop_phone();
        }
        let levels = self.config.activities.phone_low.at.clone();
        let levels = levels.unwrap_or(LOW_AT.to_vec());
        if let Some((_, with, at)) = &self.phone.link
            && *with == settings
            && *at == levels
        {
            return;
        }
        let Some(tx) = self.bus.clone() else { return };
        self.phone.link = None;
        self.phone.looking = false;
        let icon = (inbox::ICON * max_scale()).round() as u32;
        match Link::start(settings.clone(), levels.clone(), icon, tx) {
            Ok(link) => self.phone.link = Some((link, settings, levels)),
            Err(err) => log::warn!("phone: {err}"),
        }
    }

    fn stop_phone(&mut self) {
        self.phone.pairing = false;
        self.phone.opens = false;
        if self.phone.link.take().is_some() {
            self.phone.looking = false;
            self.store.phone = Arc::default();
            self.show_inbox();
        }
        self.tell_desk();
    }

    /// Does what the settings app asks, and keeps it told.
    pub(super) fn order_phone(&mut self, window: isize, order: Order) {
        match order {
            Order::Watch => {
                // Nothing said yet, so that it gets an answer in any case.
                let desk = Desk::new(&self.store.phone);
                self.phone.desk = phone_desk::tell(window, &desk).then_some((window, desk));
            }
            Order::Leave => {
                self.phone.desk = None;
                self.pairing_over();
            }
            Order::Pairing(on) => self.phone(Command::Pairing(on)),
            Order::Pair(id) => self.phone(Command::Pair(id)),
            Order::Answer(yes) => self.phone(Command::Answer(yes)),
            Order::Unpair(id) => self.phone(Command::Unpair(id)),
        }
    }

    fn tell_desk(&mut self) {
        let Some((window, told)) = &mut self.phone.desk else {
            return;
        };
        let desk = Desk::new(&self.store.phone);
        if *told == desk {
            return;
        }
        let there = phone_desk::tell(*window, &desk);
        *told = desk;
        if !there {
            // It went without a word.
            self.phone.desk = None;
            self.pairing_over();
        }
    }

    fn tell_phone(&self, command: Command) {
        if let Some((link, ..)) = &self.phone.link {
            link.run(command);
        }
    }

    pub(super) fn phone(&mut self, command: Command) {
        match command {
            Command::Hotspot => return self.join_hotspot(),
            Command::PickFiles => {
                self.broadcast(Event::Escape);
                if let Some(tx) = self.bus.clone() {
                    pick_files::ask(tx);
                }
                return;
            }
            Command::Dismiss(ids) => {
                self.tell_phone(Command::Read(None));
                return self.dismiss_notifications(ids);
            }
            Command::Pairing(true) => {
                if !self.config.widgets.phone.enabled {
                    return self.phone_card(
                        PHONE,
                        "Phone linking is off",
                        "Turn it on in Settings",
                    );
                }
                self.phone.pairing = true;
                self.watch_phone();
                self.arm(PAIRING_TIMER, PAIRING_MS);
            }
            Command::Pairing(false) => {
                self.phone.pairing = false;
                self.stop_timer(PAIRING_TIMER);
            }
            Command::Read(Some(_)) => self.phone.opens = true,
            _ => {}
        }
        self.tell_phone(command);
    }

    /// Nobody came to pair.
    pub(super) fn pairing_over(&mut self) {
        self.stop_timer(PAIRING_TIMER);
        if self.phone.pairing {
            self.phone(Command::Pairing(false));
        }
    }

    fn stop_timer(&self, id: usize) {
        // SAFETY: a timer on our own window; fails when it is not set, which
        // is fine.
        let _ = unsafe { KillTimer(Some(self.controller.hwnd()), id) };
    }

    pub(super) fn on_phone(&mut self, phones: Arc<Phones>) {
        // The link was let go before this arrived.
        if self.phone.link.is_none() {
            return;
        }
        let iphone = has_iphone(&self.config.widgets.phone);
        if !phones.is_present() && !self.phone.pairing && !iphone && !provider::is_paired() {
            return self.stop_phone();
        }
        let before = std::mem::replace(&mut self.store.phone, phones);
        // Those that were there already have been seen on the phone.
        let quiet = self.store.phone.phones.iter();
        let quiet = quiet.flat_map(|phone| &phone.notifications);
        let quiet = quiet.filter(|n| n.silent).map(|n| n.number);
        self.seen.extend(quiet);
        if before.inbox() == self.store.phone.inbox() {
            self.refresh();
        } else {
            self.show_inbox();
        }
        self.tell_desk();
        if self.phone.opens && self.store.phone.reading.is_some() {
            self.phone.opens = false;
            self.show_phone();
        }
    }

    /// Opens the island under the pointer on the Phone view, if it has it.
    fn show_phone(&mut self) {
        let island = self.island_under_pointer();
        let shown = self.with_island(island, |window, shared| {
            window.select(shared, View::Phone).then_some(())
        });
        if shown.is_some() {
            self.event(island, Event::OpenHotkey);
            self.watch_phone_view();
        }
    }

    /// Texts are only asked for while somebody can read them.
    pub(super) fn watch_phone_view(&mut self) {
        let looking = self.islands.iter().any(|w| w.showing(View::Phone));
        if looking != self.phone.looking && self.phone.link.is_some() {
            self.phone.looking = looking;
            self.tell_phone(Command::Look(looking));
        }
    }

    /// Whether popups wait: Do not disturb is on, for Nutch too.
    fn is_quiet(&self) -> bool {
        self.store.dnd == Some(true) && !self.store.dnd_popups
    }

    fn phone_card(&mut self, icon: char, title: &str, body: &str) {
        self.activity(
            Kind::PhoneInfo,
            Payload::Card {
                icon,
                title: title.to_owned(),
                body: (!body.is_empty()).then(|| body.to_owned()),
            },
        );
    }

    fn phone_name(&self) -> String {
        let phone = self.store.phone.shown();
        phone.map_or_else(|| "phone".to_owned(), |phone| phone.name.clone())
    }

    pub(super) fn on_phone_news(&mut self, news: News) {
        // The link was let go before this arrived.
        if self.phone.link.is_none() {
            return;
        }
        match news {
            News::Notification(number) => self.phone_says(number),
            News::Low { name, percent } => {
                let state = &tokens::get().color.state;
                let color = if percent <= nutch_core::power::CRITICAL {
                    state.crit
                } else {
                    state.warn
                };
                self.activity(
                    Kind::PhoneLow,
                    Payload::Status {
                        icon: PHONE,
                        text: format!("{name} {percent}%"),
                        color: Some(color),
                    },
                );
            }
            News::Call(call) => {
                if self.is_quiet() {
                    return;
                }
                let body = match call.state {
                    CallState::Missed => "Missed call",
                    _ => "Calling your phone",
                };
                self.activity(
                    Kind::PhoneCall,
                    Payload::Card {
                        icon: CALL,
                        title: call.who,
                        body: Some(body.to_owned()),
                    },
                );
            }
            // The settings app, which let the phone in, asks.
            News::PairAsked { .. } => {}
            News::Paired(name) => {
                self.phone.pairing = false;
                self.stop_timer(PAIRING_TIMER);
                self.phone_card(PHONE, &format!("{name} is linked"), "");
            }
            News::Received(path) => {
                let name = std::path::Path::new(&path).file_name();
                let name = name.map(|name| name.to_string_lossy().into_owned());
                let icon = self.park(vec![(path, false)]);
                self.activity(
                    Kind::PhoneInfo,
                    Payload::Toast {
                        icon,
                        title: name.unwrap_or_default(),
                        body: format!("From {}, on the shelf", self.phone_name()),
                    },
                );
            }
            News::Sent(name) => {
                let to = format!("Sent to {}", self.phone_name());
                self.phone_card(SENT, &name, &to);
            }
            News::Failed { name, sending } => {
                let body = if sending {
                    "Could not be sent"
                } else {
                    "Did not arrive"
                };
                self.phone_card(WARNING, &name, body);
            }
            News::Ping(text) => {
                let name = self.phone_name();
                self.phone_card(PHONE, &name, &text);
            }
            News::Copied => self.phone_card(PASTE, "Copied from your phone", ""),
            News::Link(address) => {
                self.phone_card(LINK, "Opened from your phone", &address);
                system::open(&address);
            }
            News::Broken => {
                self.phone_card(WARNING, "Phone linking could not start", "The log says why");
                self.stop_phone();
            }
        }
    }

    fn phone_says(&mut self, number: u32) {
        let watched = [View::Inbox, View::Phone];
        let watched =
            |w: &crate::island_window::IslandWindow| watched.iter().any(|v| w.showing(*v));
        if self.is_quiet() {
            return;
        }
        if self.islands.iter().any(watched) {
            self.twins.tell(number);
            return;
        }
        // The PC has said it already (D58).
        if self.twins.twin_told(number) {
            return;
        }
        let phones = self.store.phone.clone();
        // It can be gone again by now.
        let Some((_, said)) = phones.numbered(number) else {
            return;
        };
        let title = if said.title.is_empty() {
            &said.app
        } else {
            &said.title
        };
        let body = notifications::flat(&said.text);
        if self.offer_code(title, &body, &said.app) {
            self.twins.tell(number);
            return;
        }
        if activity::rules(Kind::PhoneNotification, &self.config).is_some() {
            self.twins.tell(number);
        }
        self.activity(
            Kind::PhoneNotification,
            Payload::Toast {
                icon: phones.icon(said),
                title: title.clone(),
                body,
            },
        );
    }

    /// Lists what Windows and the phone have to say in one Inbox.
    pub(super) fn show_inbox(&mut self) {
        let ours = self.phone.windows.as_ref();
        let ours = ours.map(|inbox| inbox.without(&self.dismissed));
        // What the PC tells of too is listed once (D58).
        let hidden = if self.config.widgets.phone.hide_duplicates && self.phone.link.is_some() {
            let now = self.now_ms();
            let pc = self.phone.windows.as_ref().map(Inbox::list);
            let (hidden, again) = self.twins.see(pc, &self.store.phone, now);
            if let Some(again) = again {
                self.arm(TWINS_TIMER, again.saturating_sub(now) as u32);
            }
            hidden
        } else {
            self.twins.clear();
            BTreeSet::new()
        };
        let mut theirs = self.store.phone.inbox();
        theirs.retain(|n| !hidden.contains(&n.id));
        self.store.notifications = notifications::with_phone(ours, theirs);
        // Read in the phone's entry is read. Those resent as seen already do
        // not count: nobody looked.
        for (pc, number) in self.twins.pairs() {
            let said = self.store.phone.numbered(number);
            if self.seen.contains(&number) && said.is_some_and(|(_, n)| !n.silent) {
                self.seen.insert(pc);
            }
            // Nor does the phone's copy light the bell when it comes back.
            if self.seen.contains(&pc) {
                self.seen.insert(number);
            }
        }
        let inbox = self.store.notifications.as_ref();
        self.store.unread =
            inbox.is_some_and(|inbox| notifications::unread(inbox.list(), &self.seen));
        self.refresh();
        self.mark_read();
    }

    /// The PC's copy of a hidden one has been gone long enough.
    pub(super) fn twins_timeout(&mut self) {
        self.stop_timer(TWINS_TIMER);
        self.show_inbox();
    }

    /// Takes notifications off the Inbox at once, and asks Windows and the
    /// phone to remove theirs. Windows takes seconds over a long list.
    pub(super) fn dismiss_notifications(&mut self, ids: Vec<u32>) {
        let (phones, ours): (Vec<u32>, Vec<u32>) =
            ids.into_iter().partition(|id| *id >= phone::FIRST_NUMBER);
        if !phones.is_empty() {
            // The phone's list comes back without them.
            self.tell_phone(Command::Dismiss(phones));
        }
        if let Some(commands) = self
            .commands
            .notifications
            .as_ref()
            .filter(|_| !ours.is_empty())
        {
            self.dismissed.extend(&ours);
            self.twins.dismiss(&ours);
            commands.dismiss(ours);
            self.show_inbox();
        }
    }

    /// Where a drag with these keys down would go.
    pub(super) fn destination(&self, ctrl: bool, shift: bool) -> DropTo {
        let settings = &self.config.widgets.phone;
        let phones = &self.store.phone;
        let Some(phone) = phones.shown().filter(|_| settings.files) else {
            return DropTo::Shelf;
        };
        if !settings.drag.is_for_phone(ctrl, shift) {
            DropTo::Shelf
        } else if phone.connected {
            DropTo::Phone(phone.name.clone())
        } else {
            DropTo::Away(phone.name.clone())
        }
    }

    /// Sends files to the phone. Folders cannot go, so the shelf has them.
    pub(super) fn send_to_phone(&mut self, paths: Vec<String>) {
        let (folders, files): (Vec<_>, Vec<_>) =
            paths.into_iter().partition(|path| is_folder(path));
        if !files.is_empty() {
            self.tell_phone(Command::Files(files));
        }
        if !folders.is_empty() {
            self.park(folders.into_iter().map(|path| (path, false)).collect());
            self.phone_card(WARNING, "Folders cannot be sent", "They are on the shelf");
        }
    }

    fn join_hotspot(&mut self) {
        let Some(network) = &self.commands.network else {
            // Without the Wi-Fi of the island, Windows' own list.
            return self.act(Action::Open("ms-availablenetworks:".to_owned()));
        };
        network.wifi(wifi::Command::Scan);
        self.phone.hotspot = Hotspot::Looking;
        self.arm(HOTSPOT_TIMER, LOOKING_MS);
        self.phone_card(HOTSPOT, "Looking for the hotspot", "");
    }

    /// Whether the list of networks is needed though nobody looks at it.
    pub(super) fn is_joining(&self) -> bool {
        !matches!(self.phone.hotspot, Hotspot::Idle)
    }

    pub(super) fn hotspot_timeout(&mut self) {
        self.stop_timer(HOTSPOT_TIMER);
        if matches!(self.phone.hotspot, Hotspot::Looking) {
            let name = self.phone_name();
            let body = format!("Turn it on on {name} and try again");
            self.phone_card(HOTSPOT, "Hotspot not found", &body);
        }
        self.end_hotspot();
    }

    fn end_hotspot(&mut self) {
        self.phone.hotspot = Hotspot::Idle;
        self.stop_timer(HOTSPOT_TIMER);
        if !self.islands.iter().any(|w| w.expanded())
            && let Some(network) = &self.commands.network
        {
            network.close();
        }
    }

    /// Goes on joining with what is in range now.
    pub(super) fn watch_hotspot(&mut self) {
        let scan = &self.store.wifi;
        match &self.phone.hotspot {
            Hotspot::Idle => {}
            Hotspot::Joining(ssid) => {
                let there = scan.networks.iter().find(|n| n.ssid == *ssid);
                let joined = there.is_some_and(|network| network.connected);
                let failed = scan.failed.as_ref() == Some(ssid);
                let title = match (joined, failed) {
                    (true, _) => format!("On {ssid}"),
                    (_, true) => format!("Could not join {ssid}"),
                    _ => return,
                };
                self.phone_card(if joined { HOTSPOT } else { WARNING }, &title, "");
                self.end_hotspot();
            }
            Hotspot::Looking => {
                if scan.denied {
                    self.phone_card(
                        WARNING,
                        "Windows hides the networks",
                        "Allow location first",
                    );
                    self.end_hotspot();
                    return self.act(Action::Open("ms-settings:privacy-location".to_owned()));
                }
                let named = &self.config.widgets.phone.hotspot;
                let found = phone::hotspot(&scan.networks, named, &self.phone_name()).cloned();
                let Some(found) = found else { return };
                if found.connected {
                    self.phone_card(HOTSPOT, &format!("Already on {}", found.ssid), "");
                    self.end_hotspot();
                } else if found.needs_password() || found.security == Security::Other {
                    // Once joined there, Windows keeps the password.
                    self.phone_card(HOTSPOT, &found.ssid, "Type its password this once");
                    self.end_hotspot();
                    self.act(Action::Open("ms-availablenetworks:".to_owned()));
                } else {
                    if let Some(network) = &self.commands.network {
                        network.wifi(wifi::Command::Connect {
                            ssid: found.ssid.clone(),
                            password: None,
                        });
                    }
                    self.phone.hotspot = Hotspot::Joining(found.ssid);
                    self.arm(HOTSPOT_TIMER, JOINING_MS);
                }
            }
        }
    }
}
