//! What the grown controls say: the rows of the Wi-Fi, Bluetooth and audio
//! device sheets, and what a click or a typed line on them asks for.

use std::time::Instant;

use nutch_core::action::Action;
use nutch_core::bluetooth::{self, Prompt};
use nutch_core::controls::{Slider, confirmed};
use nutch_core::hit::Button;
use nutch_core::network::{Link, speed_text};
use nutch_core::secret::Secret;
use nutch_core::wifi;

use super::sheet::{
    CONNECT, Cell, DISCONNECT, Hit, LOCKED, NO, PAIR, REMOVE, Row, Sheet, YES, grid,
};
use crate::hud;
use crate::ui::Ctx;

const WIFI: char = '\u{E701}';
const BLUETOOTH: char = '\u{E702}';
const SPEAKER: char = '\u{E7F5}';
const MICROPHONE: char = '\u{E720}';
const CHOSEN: char = '\u{E73E}';
const LOCK: char = '\u{E72E}';
const LOCATION: char = '\u{E707}';
const ADD: char = '\u{E710}';
const TRAY: char = '\u{E8A9}';
const ETHERNET: char = '\u{E839}';
const ADDRESS: char = '\u{E774}';
const SPEED: char = '\u{EC4A}';

/// The longest line taken: a Wi-Fi key in hexadecimal.
const LONGEST: usize = 64;

/// Which control is grown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Wifi,
    /// What the wired connection is.
    Ethernet,
    Bluetooth,
    /// The device list of a slider.
    Devices(Slider),
    /// Other applications' notification icons.
    Tray,
}

#[derive(Debug, PartialEq)]
enum Target {
    Network(String),
    Pin,
}

/// A line being typed.
struct Entry {
    target: Target,
    text: String,
}

/// The state of a grown control, beyond what the system reports.
pub struct Manage {
    pub kind: Kind,
    entry: Option<Entry>,
    /// A forget or remove button waiting for its second click.
    armed: Option<(String, Instant)>,
}

/// What to do after a click or a key.
pub enum Outcome {
    Nothing,
    /// Draw the sheet again.
    Redraw,
    /// Put the sheet away.
    Close,
    /// Ask this of the application, and draw again.
    Do(Action),
    /// Ask it and put the sheet away.
    DoAndClose(Action),
}

impl Manage {
    pub fn new(kind: Kind) -> Self {
        Manage {
            kind,
            entry: None,
            armed: None,
        }
    }

    /// What to tell the providers when it opens.
    pub fn opened(&self, ctx: &Ctx) -> Option<Action> {
        match self.kind {
            Kind::Wifi => Some(Action::Wifi(wifi::Command::Scan)),
            Kind::Bluetooth => Some(Action::Bluetooth(bluetooth::Command::Watch(true))),
            kind => watches_apps(ctx, kind).then_some(Action::WatchApps(true)),
        }
    }

    pub fn typing(&self) -> bool {
        self.entry.is_some()
    }

    fn armed(&self, key: &str) -> bool {
        self.armed.as_ref().is_some_and(|(armed, since)| {
            armed == key && confirmed(Some(0), since.elapsed().as_millis() as u64)
        })
    }

    pub fn sheet(&self, ctx: &Ctx) -> Sheet {
        match self.kind {
            Kind::Wifi => self.wifi(ctx),
            Kind::Ethernet => ethernet(ctx),
            Kind::Bluetooth => self.bluetooth(ctx),
            Kind::Devices(slider) => devices(ctx, slider),
            Kind::Tray => tray(ctx),
        }
    }

    fn field(&self, hide: bool, hint: &str) -> Option<Row> {
        let entry = self.entry.as_ref()?;
        let shown = if hide {
            "\u{2022}".repeat(entry.text.chars().count())
        } else {
            entry.text.clone()
        };
        Some(Row::Field {
            shown,
            hint: hint.to_owned(),
        })
    }

    fn wifi(&self, ctx: &Ctx) -> Sheet {
        let on = ctx.store.wifi_radio;
        let scan = &ctx.store.wifi;
        let mut rows = Vec::new();
        if on == Some(false) {
            rows.push(Row::Note("Wi-Fi is off".to_owned()));
        } else if scan.denied {
            rows.push(Row::Item {
                key: "location".to_owned(),
                icon: LOCATION,
                title: "Allow location access".to_owned(),
                caption: "Windows lists networks only with it".to_owned(),
                lit: false,
                buttons: Vec::new(),
            });
        } else if scan.networks.is_empty() {
            rows.push(Row::Note("Looking for networks\u{2026}".to_owned()));
        } else {
            for network in &scan.networks {
                let key = format!("n:{}", network.ssid);
                let joining = scan.joining.as_deref() == Some(network.ssid.as_str());
                let failed = scan.failed.as_deref() == Some(network.ssid.as_str());
                let forget = format!("f:{}", network.ssid);
                let caption = if self.armed(&forget) {
                    "Click the bin again to forget it"
                } else if joining {
                    "Connecting\u{2026}"
                } else if failed {
                    "Could not connect"
                } else if network.connected {
                    "Connected"
                } else if network.profile.is_some() {
                    "Saved"
                } else if network.security == wifi::Security::Other {
                    "Set up in Windows settings"
                } else if network.secured() {
                    "Secured"
                } else {
                    "Open"
                };
                let mut buttons = Vec::new();
                if network.connected {
                    buttons.push(DISCONNECT);
                }
                if network.profile.is_some() {
                    buttons.push(REMOVE);
                } else if network.secured() {
                    buttons.push(LOCKED);
                }
                rows.push(Row::Item {
                    key,
                    icon: nutch_core::network::glyph(&nutch_core::network::Network {
                        link: nutch_core::network::Link::Wifi,
                        ssid: String::new(),
                        quality: network.quality,
                        ip: String::new(),
                        name: String::new(),
                        speed: 0,
                    }),
                    title: network.ssid.clone(),
                    caption: caption.to_owned(),
                    lit: network.connected,
                    buttons,
                });
                if self.entry.as_ref().is_some_and(
                    |entry| matches!(&entry.target, Target::Network(ssid) if *ssid == network.ssid),
                ) && let Some(field) = self.field(true, "Password, then Enter")
                {
                    rows.push(field);
                }
            }
        }
        Sheet {
            view: false,
            back: true,
            icon: WIFI,
            title: "Wi-Fi".to_owned(),
            switch: on,
            refresh: on == Some(true),
            gear: true,
            rows,
        }
    }

    fn bluetooth(&self, ctx: &Ctx) -> Sheet {
        let on = ctx.store.bluetooth.as_ref().and_then(|b| b.radio_on);
        let manage = &ctx.store.bluetooth_manage;
        let mut rows = Vec::new();
        match &manage.prompt {
            Some(Prompt::Confirm { name, pin }) => rows.push(Row::Item {
                key: "prompt".to_owned(),
                icon: LOCK,
                title: pin.clone(),
                caption: format!("Does {name} show this number?"),
                lit: true,
                buttons: vec![YES, NO],
            }),
            Some(Prompt::Enter { name }) => {
                rows.push(Row::Item {
                    key: "pin".to_owned(),
                    icon: LOCK,
                    title: format!("Enter the PIN of {name}"),
                    caption: "Click, type it, then Enter".to_owned(),
                    lit: true,
                    buttons: vec![NO],
                });
                if let Some(field) = self.field(false, "PIN") {
                    rows.push(field);
                }
            }
            Some(Prompt::Show { name, pin }) => {
                rows.push(Row::Note(format!("Type {pin} on {name}, then Enter")));
            }
            None => {}
        }
        if on == Some(false) {
            rows.push(Row::Note("Bluetooth is off".to_owned()));
        } else {
            if !manage.paired.is_empty() {
                rows.push(Row::Section("Paired".to_owned()));
            }
            for device in &manage.paired {
                let busy = manage.busy.as_deref() == Some(device.id.as_str());
                let failed = manage.failed.as_deref() == Some(device.name.as_str());
                let caption = if self.armed(&format!("r:{}", device.id)) {
                    "Click the bin again to remove it".to_owned()
                } else if busy {
                    "Working\u{2026}".to_owned()
                } else if device.connected {
                    match device.battery {
                        Some(percent) => format!("Connected \u{b7} {percent}%"),
                        None => "Connected".to_owned(),
                    }
                } else if failed {
                    "Could not connect".to_owned()
                } else if device.audio {
                    "Not connected".to_owned()
                } else {
                    "Connects when it is switched on".to_owned()
                };
                let mut buttons = Vec::new();
                if device.connected {
                    buttons.push(DISCONNECT);
                } else if device.audio {
                    buttons.push(CONNECT);
                }
                buttons.push(REMOVE);
                rows.push(Row::Item {
                    key: format!("p:{}", device.id),
                    icon: bluetooth::icon(&ctx.config.widgets.bluetooth, &device.name),
                    title: device.name.clone(),
                    caption,
                    lit: device.connected,
                    buttons,
                });
            }
            rows.push(Row::Section("Nearby".to_owned()));
            for device in &manage.nearby {
                let caption = if manage.busy.as_deref() == Some(device.id.as_str()) {
                    "Pairing\u{2026}"
                } else if manage.failed.as_deref() == Some(device.name.as_str()) {
                    "Could not pair"
                } else {
                    "Click to pair"
                };
                rows.push(Row::Item {
                    key: format!("x:{}", device.id),
                    icon: ADD,
                    title: device.name.clone(),
                    caption: caption.to_owned(),
                    lit: false,
                    buttons: vec![PAIR],
                });
            }
            if manage.nearby.is_empty() {
                rows.push(Row::Note(
                    "Looking\u{2026} put the device in pairing mode".to_owned(),
                ));
            }
        }
        Sheet {
            view: false,
            back: true,
            icon: BLUETOOTH,
            title: "Bluetooth".to_owned(),
            switch: on,
            refresh: false,
            gear: true,
            rows,
        }
    }

    pub fn click(&mut self, ctx: &Ctx, hit: Hit, button: Button) -> Outcome {
        // Only tray icons answer to the other buttons.
        if let Hit::Cell(key) = hit {
            return Outcome::Do(Action::Tray {
                key,
                button,
                double: false,
            });
        }
        if button != Button::Left {
            return Outcome::Nothing;
        }
        match (hit, self.kind) {
            (Hit::Back, _) => Outcome::Close,
            (Hit::Switch, Kind::Wifi) => Outcome::Do(Action::ToggleWifi),
            (Hit::Switch, Kind::Bluetooth) => Outcome::Do(Action::ToggleBluetooth),
            (Hit::Refresh, Kind::Wifi) => Outcome::Do(Action::Wifi(wifi::Command::Scan)),
            (Hit::Gear, Kind::Wifi) => {
                Outcome::Do(Action::Open("ms-settings:network-wifi".to_owned()))
            }
            (Hit::Gear, Kind::Ethernet) => {
                Outcome::Do(Action::Open("ms-settings:network-ethernet".to_owned()))
            }
            (Hit::Gear, Kind::Bluetooth) => {
                Outcome::Do(Action::Open("ms-settings:bluetooth".to_owned()))
            }
            (Hit::Submit, _) => self.submit(),
            (Hit::Row(key), Kind::Wifi) => self.network(ctx, &key),
            (Hit::Button(key, button), Kind::Wifi) => {
                let Some(network) = key
                    .strip_prefix("n:")
                    .and_then(|ssid| ctx.store.wifi.networks.iter().find(|n| n.ssid == ssid))
                else {
                    return Outcome::Nothing;
                };
                match (button, &network.profile) {
                    (DISCONNECT, _) => Outcome::Do(Action::Wifi(wifi::Command::Disconnect)),
                    (REMOVE, Some(profile)) => {
                        let forget = format!("f:{}", network.ssid);
                        if self.armed(&forget) {
                            self.armed = None;
                            Outcome::Do(Action::Wifi(wifi::Command::Forget(profile.clone())))
                        } else {
                            self.armed = Some((forget, Instant::now()));
                            Outcome::Redraw
                        }
                    }
                    _ => self.network(ctx, &key),
                }
            }
            (Hit::Row(key), Kind::Bluetooth) => self.device(ctx, &key, None),
            (Hit::Button(key, button), Kind::Bluetooth) => self.device(ctx, &key, Some(button)),
            (Hit::Mute(key), Kind::Devices(_)) => {
                match ctx.store.app_volumes.iter().find(|app| app.key == key) {
                    Some(app) => Outcome::Do(Action::AppMute(key, !app.level.muted)),
                    None => Outcome::Nothing,
                }
            }
            (Hit::Row(key), Kind::Devices(_)) => match key.strip_prefix("d:") {
                Some(id) => Outcome::DoAndClose(Action::AudioDevice(id.to_owned())),
                None => Outcome::Nothing,
            },
            _ => Outcome::Nothing,
        }
    }

    /// A click on a network's row.
    fn network(&mut self, ctx: &Ctx, key: &str) -> Outcome {
        if key == "location" {
            return Outcome::Do(Action::Open("ms-settings:privacy-location".to_owned()));
        }
        let Some(network) = key
            .strip_prefix("n:")
            .and_then(|ssid| ctx.store.wifi.networks.iter().find(|n| n.ssid == ssid))
        else {
            return Outcome::Nothing;
        };
        if network.connected {
            return Outcome::Nothing;
        }
        if network.needs_password() {
            self.entry = Some(Entry {
                target: Target::Network(network.ssid.clone()),
                text: String::new(),
            });
            return Outcome::Redraw;
        }
        if network.profile.is_none() && network.security == wifi::Security::Other {
            return Outcome::Do(Action::Open("ms-settings:network-wifi".to_owned()));
        }
        self.entry = None;
        Outcome::Do(Action::Wifi(wifi::Command::Connect {
            ssid: network.ssid.clone(),
            password: None,
        }))
    }

    /// A click on a Bluetooth row, or on one of its buttons.
    fn device(&mut self, ctx: &Ctx, key: &str, button: Option<char>) -> Outcome {
        use bluetooth::Command;
        let ask = |command| Outcome::Do(Action::Bluetooth(command));
        match (key, button) {
            ("prompt", Some(YES)) => return ask(Command::Answer(Some(Secret::default()))),
            ("prompt", Some(NO)) => return ask(Command::Answer(None)),
            ("pin", Some(NO)) => {
                self.entry = None;
                return ask(Command::Answer(None));
            }
            ("pin", _) => {
                self.entry = Some(Entry {
                    target: Target::Pin,
                    text: String::new(),
                });
                return Outcome::Redraw;
            }
            _ => {}
        }
        if let Some(id) = key.strip_prefix("x:") {
            return ask(Command::Pair(id.to_owned()));
        }
        let Some(device) = key.strip_prefix("p:").and_then(|id| {
            ctx.store
                .bluetooth_manage
                .paired
                .iter()
                .find(|device| device.id == id)
        }) else {
            return Outcome::Nothing;
        };
        let id = device.id.clone();
        match button {
            Some(DISCONNECT) => ask(Command::Disconnect(id)),
            Some(CONNECT) => ask(Command::Connect(id)),
            Some(REMOVE) => {
                let remove = format!("r:{id}");
                if self.armed(&remove) {
                    self.armed = None;
                    ask(Command::Remove(id))
                } else {
                    self.armed = Some((remove, Instant::now()));
                    Outcome::Redraw
                }
            }
            _ if device.audio && !device.connected => ask(Command::Connect(id)),
            _ => Outcome::Nothing,
        }
    }

    /// Sends what was typed.
    fn submit(&mut self) -> Outcome {
        let Some(entry) = &self.entry else {
            return Outcome::Nothing;
        };
        // A WPA password has at least eight characters.
        if matches!(entry.target, Target::Network(_)) && entry.text.len() < 8 {
            return Outcome::Nothing;
        }
        let Some(entry) = self.entry.take() else {
            return Outcome::Nothing;
        };
        let text = Secret::new(entry.text);
        Outcome::Do(match entry.target {
            Target::Network(ssid) => Action::Wifi(wifi::Command::Connect {
                ssid,
                password: Some(text),
            }),
            Target::Pin => Action::Bluetooth(bluetooth::Command::Answer(Some(text))),
        })
    }

    /// A character typed: Enter sends, Backspace deletes, Esc gives up.
    pub fn key(&mut self, key: char) -> Outcome {
        let Some(entry) = &mut self.entry else {
            return Outcome::Nothing;
        };
        match key {
            '\r' => return self.submit(),
            '\u{8}' => {
                entry.text.pop();
            }
            '\u{1b}' => self.entry = None,
            key if !key.is_control() && entry.text.len() + key.len_utf8() <= LONGEST => {
                entry.text.push(key);
            }
            _ => return Outcome::Nothing,
        }
        Outcome::Redraw
    }
}

/// The wired connection: its network, address and speed.
fn ethernet(ctx: &Ctx) -> Sheet {
    let row = |key: &str, icon, title: String, caption: &str, lit| Row::Item {
        key: key.to_owned(),
        icon,
        title,
        caption: caption.to_owned(),
        lit,
        buttons: Vec::new(),
    };
    let network = ctx.store.network.as_ref();
    let rows = match network.filter(|network| network.link == Link::Ethernet) {
        Some(network) => {
            let name = if network.name.is_empty() {
                "Ethernet".to_owned()
            } else {
                network.name.clone()
            };
            let mut rows = vec![row("e:name", ETHERNET, name, "Connected", true)];
            if !network.ip.is_empty() {
                let ip = network.ip.clone();
                rows.push(row("e:ip", ADDRESS, ip, "IP address", false));
            }
            if let Some(speed) = speed_text(network.speed) {
                rows.push(row("e:speed", SPEED, speed, "Link speed", false));
            }
            rows
        }
        None => vec![Row::Note("Not connected".to_owned())],
    };
    Sheet {
        view: false,
        back: true,
        icon: ETHERNET,
        title: "Ethernet".to_owned(),
        switch: None,
        refresh: false,
        gear: true,
        rows,
    }
}

/// Whether a grown control lists the volumes of the apps: the output devices,
/// unless `widgets.controls.app_volumes` is off.
pub fn watches_apps(ctx: &Ctx, kind: Kind) -> bool {
    kind == Kind::Devices(Slider::Volume) && ctx.config.widgets.controls.app_volumes
}

/// The outputs or microphones, the one in use ticked, and under the outputs
/// the volume of each app.
fn devices(ctx: &Ctx, slider: Slider) -> Sheet {
    let devices = &ctx.store.devices;
    let (list, current, icon, title) = if slider == Slider::Mic {
        (&devices.inputs, &devices.input, MICROPHONE, "Microphone")
    } else {
        (&devices.outputs, &devices.output, SPEAKER, "Output")
    };
    let mut rows: Vec<Row> = list
        .iter()
        .map(|device| {
            let chosen = current.as_deref() == Some(device.id.as_str());
            Row::Item {
                key: format!("d:{}", device.id),
                icon: if chosen { CHOSEN } else { icon },
                title: device.name.clone(),
                caption: String::new(),
                lit: chosen,
                buttons: Vec::new(),
            }
        })
        .collect();
    if watches_apps(ctx, Kind::Devices(slider)) && !ctx.store.app_volumes.is_empty() {
        rows.push(Row::Section("Apps".to_owned()));
        rows.extend(ctx.store.app_volumes.iter().map(|app| Row::Level {
            key: app.key.clone(),
            icon: hud::volume(app.level),
            title: app.name.clone(),
            percent: app.level.percent,
            muted: app.level.muted,
        }));
    }
    Sheet {
        view: false,
        back: true,
        icon,
        title: title.to_owned(),
        switch: None,
        refresh: false,
        gear: false,
        rows,
    }
}

/// The notification icons, each with the first line of its tooltip.
fn tray(ctx: &Ctx) -> Sheet {
    let cells: Vec<Cell> = ctx
        .store
        .tray
        .iter()
        .map(|icon| Cell {
            key: icon.key,
            image: icon.image.clone(),
            label: icon.name().to_owned(),
        })
        .collect();
    let rows = if cells.is_empty() {
        vec![Row::Note("No icons".to_owned())]
    } else {
        grid(cells)
    };
    Sheet {
        view: false,
        back: true,
        icon: TRAY,
        title: "Tray".to_owned(),
        switch: None,
        refresh: false,
        gear: false,
        rows,
    }
}
