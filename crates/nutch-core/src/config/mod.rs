//! The config file of `docs/CONFIG.md`. Every key has a default, and unknown
//! keys are errors.

pub mod file;
mod salvage;

pub use salvage::{Skipped, summary};

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::duration::Dur;
use crate::hotkey::Hotkey;
use crate::tokens::{self, Overrides, Rgb, Tokens};

/// The commented default file, written on first run.
pub const EXAMPLE: &str = include_str!("../../../../docs/examples/config.yaml");

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub appearance: Appearance,
    pub behavior: Behavior,
    /// Profile name per monitor: `primary`, `*` or a device name.
    pub monitors: BTreeMap<String, String>,
    pub profiles: BTreeMap<String, Profile>,
    pub activities: Activities,
    pub widgets: Widgets,
    /// Script widgets.
    pub scripts: Vec<Script>,
    pub hooks: Hooks,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            appearance: Appearance::default(),
            behavior: Behavior::default(),
            monitors: BTreeMap::from([
                ("primary".to_owned(), "full".to_owned()),
                ("*".to_owned(), "lite".to_owned()),
            ]),
            profiles: default_profiles(),
            activities: Activities::default(),
            widgets: Widgets::default(),
            scripts: Vec::new(),
            hooks: Hooks::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Shape {
    #[default]
    Pill,
    Notch,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Surface {
    #[default]
    Auto,
    Acrylic,
    Solid,
}

/// A set of token overrides from `themes` in `docs/design/tokens.yaml`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Glass,
    Milky,
    Graphite,
    Oled,
    Hyperglass,
}

impl Theme {
    /// Its name under `themes`.
    pub fn name(self) -> &'static str {
        match self {
            Theme::Glass => "glass",
            Theme::Milky => "milky",
            Theme::Graphite => "graphite",
            Theme::Oled => "oled",
            Theme::Hyperglass => "hyperglass",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ReducedMotion {
    #[default]
    Auto,
    On,
    Off,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Appearance {
    pub theme: Theme,
    pub shape: Shape,
    /// 0 to 32 pixels below the top edge; the notch ignores it.
    pub offset_top: f32,
    /// Space between the items of the closed island, 0 to 32.
    pub spacing: f32,
    pub surface: Surface,
    /// The drop shadow under the island.
    pub shadow: bool,
    /// `system` or `#RRGGBB`.
    pub accent: String,
    pub media_tint: bool,
    /// How strongly the album color washes the glass, 0 to 0.6.
    pub tint_amount: f32,
    /// The accent follows the album color while something plays (D31).
    pub media_tint_accent: bool,
    /// 0.5 to 2.0.
    pub motion_scale: f32,
    pub reduced_motion: ReducedMotion,
    /// Overrides of `docs/design/tokens.yaml` by dotted key.
    #[schemars(with = "BTreeMap<String, serde_json::Value>")]
    pub tokens: Overrides,
}

impl Default for Appearance {
    fn default() -> Self {
        Appearance {
            theme: Theme::Glass,
            shape: Shape::Pill,
            offset_top: 5.0,
            spacing: 12.0,
            surface: Surface::Auto,
            shadow: true,
            accent: "system".to_owned(),
            media_tint: true,
            tint_amount: 0.22,
            media_tint_accent: true,
            motion_scale: 1.0,
            reduced_motion: ReducedMotion::Auto,
            tokens: Overrides::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum OpenOn {
    #[default]
    Hover,
    Click,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Modifier {
    #[default]
    Alt,
    Ctrl,
    Shift,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Ghost {
    pub enabled: bool,
    pub modifier: Modifier,
}

impl Default for Ghost {
    fn default() -> Self {
        Ghost {
            enabled: true,
            modifier: Modifier::Alt,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum AppMode {
    Strip,
    Hide,
    Normal,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AppRule {
    /// File name of the executable, such as `eldenring.exe`.
    pub exe: String,
    pub mode: AppMode,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum CompactScroll {
    #[default]
    Workspaces,
    None,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ExpandedScroll {
    #[default]
    Pages,
    None,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Scroll {
    pub compact: CompactScroll,
    pub expanded: ExpandedScroll,
    /// Turning the wheel towards you goes to the next page or workspace.
    pub invert: bool,
}

impl Default for Scroll {
    fn default() -> Self {
        Scroll {
            compact: CompactScroll::default(),
            expanded: ExpandedScroll::default(),
            invert: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Behavior {
    pub open_on: OpenOn,
    pub hover_delay: Dur,
    pub collapse_delay: Dur,
    pub open_hotkey: String,
    pub ghost: Ghost,
    pub drag_through: bool,
    pub stash_hotkey: String,
    pub hide_in_fullscreen: bool,
    pub edge_reveal: bool,
    /// How long the pointer pushes against the top edge before a stashed island
    /// comes out.
    pub reveal_delay: Dur,
    pub app_rules: Vec<AppRule>,
    pub scroll: Scroll,
    /// When the open island gets shorter under a still pointer (the wheel
    /// moves to a smaller view, a notification goes), it keeps catching the
    /// pointer where its old bottom edge was, so it does not close. A move or
    /// a click in that empty strip lets go; a click there without moving
    /// first is spent doing so.
    pub keep_open_on_shrink: bool,
    /// While Do not disturb is on, notifications still pop up in Nutch (and
    /// Windows' own banners stay away). A right click on the bell or the DND
    /// card flips it, and that is remembered until this setting changes.
    pub dnd_popups: bool,
}

impl Default for Behavior {
    fn default() -> Self {
        Behavior {
            open_on: OpenOn::Hover,
            hover_delay: Dur::millis(250),
            collapse_delay: Dur::millis(400),
            open_hotkey: "Win+Alt+Space".to_owned(),
            ghost: Ghost::default(),
            drag_through: true,
            stash_hotkey: "Win+Alt+N".to_owned(),
            hide_in_fullscreen: true,
            edge_reveal: true,
            reveal_delay: Dur::millis(450),
            app_rules: Vec::new(),
            scroll: Scroll::default(),
            keep_open_on_shrink: true,
            dnd_popups: false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct CompactSlots {
    pub left: Vec<String>,
    pub center: Vec<String>,
    pub right: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum View {
    Home,
    Calendar,
    System,
    Controls,
    Tray,
    Inbox,
    /// Claude Code's sessions.
    Claude,
    /// The call that is on.
    Call,
    /// The parked files.
    Shelf,
    /// The open app windows, as the taskbar would list them.
    Apps,
    /// The linked phone.
    Phone,
    /// The timer and focus mode.
    Timer,
}

/// What there is to show right now, which decides the views offered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Present {
    /// A player has something loaded.
    pub media: bool,
    /// A Claude Code session is known.
    pub claude: bool,
    /// A call is on.
    pub call: bool,
    /// The shelf holds files.
    pub shelf: bool,
    /// A phone is paired, or being paired.
    pub phone: bool,
    /// `widgets.timer` is on.
    pub timer: bool,
}

/// The views an island offers right now. While no player has anything loaded,
/// Home shows the month, so the Calendar view beside it is left out. The
/// Controls view holds the tray, so a Tray view beside it is left out too.
/// The Phone, Shelf and Claude views exist only while there is a linked phone,
/// files or a session, and then also in a profile that does not list them, after the others. The
/// Timer view is there, before those, unless `widgets.timer` is off. So
/// does the Call view while a call is on, but before the others. A view in
/// `hidden` is left out.
pub fn shown_views(views: &[View], hidden: &[View], present: Present) -> Vec<View> {
    let home = views.contains(&View::Home);
    let controls = views.contains(&View::Controls);
    let mut shown: Vec<View> = views
        .iter()
        .copied()
        .filter(|&view| view != View::Calendar || present.media || !home)
        .filter(|&view| view != View::Tray || !controls)
        .filter(|&view| view != View::Claude || present.claude)
        .filter(|&view| view != View::Call || present.call)
        .filter(|&view| view != View::Shelf || present.shelf)
        .filter(|&view| view != View::Phone || present.phone)
        .filter(|&view| view != View::Timer || present.timer)
        .collect();
    if present.timer && !shown.contains(&View::Timer) {
        shown.push(View::Timer);
    }
    if present.phone && !shown.contains(&View::Phone) {
        shown.push(View::Phone);
    }
    if present.shelf && !shown.contains(&View::Shelf) {
        shown.push(View::Shelf);
    }
    if present.call && !shown.contains(&View::Call) {
        shown.insert(0, View::Call);
    }
    if present.claude && !shown.contains(&View::Claude) {
        shown.push(View::Claude);
    }
    shown.retain(|view| !hidden.contains(view));
    shown
}

/// The views that come on their own while they have something to show.
pub const OWN_VIEWS: [View; 5] = [
    View::Call,
    View::Timer,
    View::Phone,
    View::Shelf,
    View::Claude,
];

impl Profile {
    /// The views in the order they would show with everything present.
    pub fn arranged_views(&self) -> Vec<View> {
        let mut views = self.views.clone();
        // In the order `shown_views` puts the unlisted ones.
        if !views.contains(&View::Call) {
            views.insert(0, View::Call);
        }
        for view in [View::Timer, View::Phone, View::Shelf, View::Claude] {
            if !views.contains(&view) {
                views.push(view);
            }
        }
        views.retain(|view| !self.hidden_views.contains(view));
        views
    }

    /// Shows `view` at place `to`, or with `None` hides it. The views that
    /// come on their own need to be told not to.
    pub fn arrange_view(&mut self, view: View, to: Option<usize>) {
        let mut views = self.arranged_views();
        views.retain(|v| *v != view);
        self.hidden_views.retain(|v| *v != view);
        match to {
            Some(to) => views.insert(to.min(views.len()), view),
            None if OWN_VIEWS.contains(&view) => self.hidden_views.push(view),
            None => {}
        }
        self.views = views;
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Profile {
    pub compact: CompactSlots,
    pub views: Vec<View>,
    /// Views never shown here, for those that come on their own: `call`,
    /// `timer`, `phone`, `shelf` and `claude`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hidden_views: Vec<View>,
}

impl CompactSlots {
    pub fn lists(&self, widget: &str) -> bool {
        [&self.left, &self.center, &self.right]
            .into_iter()
            .any(|slot| slot.iter().any(|name| name == widget))
    }

    /// With the privacy dots where they join by themselves, on the side
    /// nearest the centre, unless the profile places them.
    pub fn with_privacy(mut self, privacy: &Privacy) -> Self {
        if (privacy.camera || privacy.microphone) && !self.lists("privacy") {
            let dots = "privacy".to_owned();
            match privacy.slot {
                Slot::Left => self.left.push(dots),
                Slot::Center => self.center.push(dots),
                Slot::Right => self.right.insert(0, dots),
            }
        }
        self
    }

    /// With all that joins by itself and is not switched off: the privacy dots,
    /// and the time left of a timer at the end of the centre.
    pub fn joined(self, widgets: &Widgets) -> Self {
        let mut slots = self.with_privacy(&widgets.privacy);
        if widgets.timer.enabled && !slots.lists("timer") {
            slots.center.push("timer".to_owned());
        }
        slots
    }
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| (*name).to_owned()).collect()
}

/// The profiles of `docs/CONFIG.md`.
pub fn default_profiles() -> BTreeMap<String, Profile> {
    let full = Profile {
        compact: CompactSlots {
            left: names(&["workspaces", "media"]),
            center: names(&["clock"]),
            right: names(&[
                "claude",
                "wifi",
                "bluetooth",
                "language",
                "battery",
                "notifications_badge",
                "updates_badge",
            ]),
        },
        views: vec![View::Home, View::System, View::Controls, View::Inbox],
        hidden_views: Vec::new(),
    };
    let lite = Profile {
        compact: CompactSlots {
            left: names(&["workspaces", "media"]),
            center: names(&["clock"]),
            right: names(&["claude", "wifi", "bluetooth", "language", "battery"]),
        },
        views: vec![View::Home, View::Controls],
        hidden_views: Vec::new(),
    };
    BTreeMap::from([("full".to_owned(), full), ("lite".to_owned(), lite)])
}

/// What one activity kind may override; missing values keep the kind's default.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ActivityOverride {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration: Option<Dur>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<u8>,
    /// Levels that trigger it, for the kinds that have them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<Vec<u8>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Activities {
    #[serde(rename = "media.track_changed")]
    pub media_track_changed: ActivityOverride,
    #[serde(rename = "audio.volume")]
    pub audio_volume: ActivityOverride,
    #[serde(rename = "audio.mic_mute")]
    pub audio_mic_mute: ActivityOverride,
    #[serde(rename = "display.brightness")]
    pub display_brightness: ActivityOverride,
    #[serde(rename = "bluetooth.connected")]
    pub bluetooth_connected: ActivityOverride,
    #[serde(rename = "power.plugged")]
    pub power_plugged: ActivityOverride,
    #[serde(rename = "power.low")]
    pub power_low: ActivityOverride,
    #[serde(rename = "claude.threshold")]
    pub claude_threshold: ActivityOverride,
    #[serde(rename = "claude.needs_you")]
    pub claude_needs_you: ActivityOverride,
    #[serde(rename = "claude.done")]
    pub claude_done: ActivityOverride,
    #[serde(rename = "shelf.added")]
    pub shelf_added: ActivityOverride,
    #[serde(rename = "call.started")]
    pub call_started: ActivityOverride,
    #[serde(rename = "call.ended")]
    pub call_ended: ActivityOverride,
    #[serde(rename = "privacy.started")]
    pub privacy_started: ActivityOverride,
    pub notification: ActivityOverride,
    /// A notification with a one-time code in it.
    #[serde(rename = "login.code")]
    pub login_code: ActivityOverride,
    #[serde(rename = "screenshot.taken")]
    pub screenshot_taken: ActivityOverride,
    /// A timer, a focus session or its break ran out.
    #[serde(rename = "timer.done")]
    pub timer_done: ActivityOverride,
    #[serde(rename = "phone.notification")]
    pub phone_notification: ActivityOverride,
    #[serde(rename = "phone.low")]
    pub phone_low: ActivityOverride,
    #[serde(rename = "phone.call")]
    pub phone_call: ActivityOverride,
    #[serde(rename = "phone.info")]
    pub phone_info: ActivityOverride,
    #[serde(rename = "updates.available")]
    pub updates_available: ActivityOverride,
    #[serde(rename = "language.changed")]
    pub language_changed: ActivityOverride,
    #[serde(rename = "keyboard.lock_keys")]
    pub keyboard_lock_keys: ActivityOverride,
    #[serde(rename = "workspace.changed")]
    pub workspace_changed: ActivityOverride,
    #[serde(rename = "wyndow.binding_mode")]
    pub wyndow_binding_mode: ActivityOverride,
    #[serde(rename = "wyndow.paused")]
    pub wyndow_paused: ActivityOverride,
    #[serde(rename = "wyndow.tiling_direction")]
    pub wyndow_tiling_direction: ActivityOverride,
    #[serde(rename = "wyndow.layout")]
    pub wyndow_layout: ActivityOverride,
    #[serde(rename = "wyndow.scratchpad")]
    pub wyndow_scratchpad: ActivityOverride,
    #[serde(rename = "wyndow.config")]
    pub wyndow_config: ActivityOverride,
    /// What script widgets and the hook endpoint announce.
    pub script: ActivityOverride,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Clock {
    /// strftime.
    pub format: String,
    pub alt_format: String,
}

impl Default for Clock {
    fn default() -> Self {
        Clock {
            format: "%H:%M".to_owned(),
            alt_format: "%A, %d %B %Y %H:%M:%S".to_owned(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Workspaces {
    /// Which window manager's workspaces to show.
    pub wm: WindowManager,
    pub hide_if_offline: bool,
    /// With Komorebi, which monitor the wheel switches. The wheel of Wyndow and
    /// GlazeWM always switches the island's own monitor.
    pub wheel_monitor: WheelMonitor,
    /// Whether the wheel goes on from the last workspace to the first, and
    /// back.
    pub wrap: bool,
    /// Dots only, or each workspace's name (unnamed ones go by their number,
    /// from 1).
    pub show: WorkspaceLabels,
    /// Leaves out workspaces without windows. The displayed and the focused
    /// ones stay, empty or not.
    pub hide_empty_workspaces: bool,
    /// Tells apart the workspaces with windows from the empty ones: a brighter
    /// dot, or brighter text by name. The displayed one is drawn as before.
    pub mark_occupied: bool,
}

impl Default for Workspaces {
    fn default() -> Self {
        Workspaces {
            wm: WindowManager::default(),
            hide_if_offline: true,
            wheel_monitor: WheelMonitor::default(),
            wrap: true,
            show: WorkspaceLabels::default(),
            hide_empty_workspaces: false,
            mark_occupied: false,
        }
    }
}

/// The monitor a wheel tick on the workspaces switches, with Komorebi.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum WheelMonitor {
    /// The focused one, as Komorebi's own cycling does.
    #[default]
    Focused,
    /// The one the island is on.
    Island,
}

/// How the workspaces widget shows each workspace.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum WorkspaceLabels {
    /// A dot, the displayed one wide.
    #[default]
    Dots,
    /// Its name, the displayed one bright.
    Names,
}

/// The tiling window manager the workspace dots follow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum WindowManager {
    /// Whichever is running; Wyndow first.
    #[default]
    Auto,
    Wyndow,
    Glazewm,
    Komorebi,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ClaudeRing {
    #[default]
    FiveHour,
    SevenDay,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Claude {
    pub interval: Dur,
    pub cache_ttl: Dur,
    pub ring: ClaudeRing,
    pub thresholds: Vec<u8>,
    /// Say when a limit will run out, where that is before it starts over.
    pub forecast: bool,
    pub sessions: ClaudeSessions,
}

/// When a file dragged off the shelf leaves it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum RemoveOnDragOut {
    #[default]
    Moved,
    Always,
    Never,
}

/// The file shelf (D26).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Shelf {
    /// How near a file drag must come, 0 to 100 px; 0 is over the island.
    pub radius: f32,
    pub persist: bool,
    pub remove_on_drag_out: RemoveOnDragOut,
    /// 1 to 200.
    pub max_items: u32,
    /// The most the copies of virtual files may take.
    pub max_saved_mb: u32,
}

impl Default for Shelf {
    fn default() -> Self {
        Shelf {
            radius: 60.0,
            persist: true,
            remove_on_drag_out: RemoveOnDragOut::Moved,
            max_items: 50,
            max_saved_mb: 1024,
        }
    }
}

/// The key held during a file drag. Alt is not among them: it makes the island
/// see-through.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum DragKey {
    #[default]
    None,
    Ctrl,
    Shift,
}

/// Which key sends a dragged file where. Not the same for both.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct PhoneDrag {
    pub shelf: DragKey,
    pub phone: DragKey,
}

impl Default for PhoneDrag {
    fn default() -> Self {
        PhoneDrag {
            shelf: DragKey::None,
            phone: DragKey::Ctrl,
        }
    }
}

impl PhoneDrag {
    /// Whether a drag with these keys down is for the phone. A key that means
    /// neither is the shelf.
    pub fn is_for_phone(&self, ctrl: bool, shift: bool) -> bool {
        let down = |key| match key {
            DragKey::None => !ctrl && !shift,
            DragKey::Ctrl => ctrl,
            DragKey::Shift => shift,
        };
        down(self.phone) && !(down(self.shelf) && self.shelf != DragKey::None)
    }
}

/// The linked phone (D47). Nothing of it runs until one is paired.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Phone {
    pub enabled: bool,
    /// How the phone shows this computer; empty for the computer's name.
    pub name: String,
    pub notifications: bool,
    /// A notification that Windows shows too is listed and popped up once.
    pub hide_duplicates: bool,
    pub clipboard: bool,
    pub files: bool,
    pub music: bool,
    pub texts: bool,
    pub calls: bool,
    /// Notifications of an iPhone paired with Windows over Bluetooth.
    pub iphone: bool,
    /// Where files from the phone go; empty for the Downloads folder.
    pub downloads: String,
    /// The Wi-Fi name of the phone's hotspot; empty for the phone's own name.
    pub hotspot: String,
    pub drag: PhoneDrag,
}

impl Default for Phone {
    fn default() -> Self {
        Phone {
            enabled: true,
            name: String::new(),
            notifications: true,
            hide_duplicates: true,
            clipboard: true,
            files: true,
            music: true,
            texts: true,
            calls: true,
            iphone: false,
            downloads: String::new(),
            hotspot: String::new(),
            drag: PhoneDrag::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum HotkeyScope {
    /// Registered only while a call is on.
    #[default]
    Call,
    Always,
}

/// Call mode (D28).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Call {
    pub enabled: bool,
    /// Executables whose microphone use is a call.
    pub apps: Vec<String>,
    pub ignore: Vec<String>,
    pub start_after: Dur,
    pub end_after: Dur,
    pub mute_hotkey: String,
    pub hotkey_scope: HotkeyScope,
    pub show_timer: bool,
    /// The compact slot the call chip joins, unless the profile places it.
    pub slot: Slot,
}

impl Default for Call {
    fn default() -> Self {
        Call {
            enabled: true,
            apps: names(&[
                "ms-teams.exe",
                "Teams.exe",
                "Discord.exe",
                "WhatsApp.exe",
                "WhatsApp.Root.exe",
                "chrome.exe",
                "msedge.exe",
                "firefox.exe",
            ]),
            ignore: Vec::new(),
            start_after: Dur::secs(3),
            end_after: Dur::secs(2),
            mute_hotkey: "Ctrl+Alt+M".to_owned(),
            hotkey_scope: HotkeyScope::Call,
            show_timer: true,
            slot: Slot::Center,
        }
    }
}

/// The camera and microphone dots (D46). With both off nothing is watched.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Privacy {
    pub camera: bool,
    pub microphone: bool,
    /// Apps whose use is not shown: their names as the dots show them, or
    /// their executables.
    pub ignore: Vec<String>,
    /// The compact slot the dots join, unless the profile places them.
    pub slot: Slot,
}

impl Default for Privacy {
    fn default() -> Self {
        Privacy {
            camera: true,
            microphone: true,
            ignore: Vec::new(),
            slot: Slot::Right,
        }
    }
}

/// The popup of a new screenshot (D53).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Screenshots {
    pub enabled: bool,
    /// Where screenshots are saved; empty for Windows' Screenshots folder.
    pub folder: String,
}

impl Default for Screenshots {
    fn default() -> Self {
        Screenshots {
            enabled: true,
            folder: String::new(),
        }
    }
}

/// The timer and focus mode (D54). Off, there is no Timer view or chip.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Timer {
    pub enabled: bool,
    /// Lengths to start with one click, at most four.
    pub presets: Vec<Dur>,
    pub focus: Dur,
    /// The break offered after a focus session.
    #[serde(rename = "break")]
    pub rest: Dur,
    /// Do not disturb is on during a focus session.
    pub focus_dnd: bool,
    /// Windows' notification sound at the end.
    pub sound: bool,
}

impl Default for Timer {
    fn default() -> Self {
        let minutes = |minutes: u64| Dur::secs(minutes * 60);
        Timer {
            enabled: true,
            presets: vec![minutes(5), minutes(10), minutes(25)],
            focus: minutes(25),
            rest: minutes(5),
            focus_dnd: true,
            sound: true,
        }
    }
}

/// Claude Code's sessions, fed by its hooks (D27).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ClaudeSessions {
    pub enabled: bool,
    /// 1 to 4.
    pub max_rows: u8,
    /// A session silent this long leaves; at least 1m.
    pub stale_after: Dur,
}

impl Default for ClaudeSessions {
    fn default() -> Self {
        ClaudeSessions {
            enabled: true,
            max_rows: 4,
            stale_after: Dur::secs(30 * 60),
        }
    }
}

impl Default for Claude {
    fn default() -> Self {
        Claude {
            interval: Dur::secs(60),
            cache_ttl: Dur::secs(120),
            ring: ClaudeRing::FiveHour,
            thresholds: vec![80, 95],
            forecast: true,
            sessions: ClaudeSessions::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Units {
    #[default]
    Metric,
    Imperial,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Auto {
    Auto,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Place {
    pub lat: f64,
    pub lon: f64,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Location {
    Auto(Auto),
    Place(Place),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Weather {
    pub units: Units,
    pub interval: Dur,
    pub location: Location,
}

impl Default for Weather {
    fn default() -> Self {
        Weather {
            units: Units::Metric,
            interval: Dur::secs(600),
            location: Location::Auto(Auto::Auto),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Stats {
    pub cpu_interval: Dur,
    pub ram_interval: Dur,
    pub gpu_interval: Dur,
    pub history: u32,
    pub disk_volumes: Vec<String>,
    /// The order of the GPU tiles: parts of adapter names, such as `RTX` or
    /// `6700`, case ignored. Adapters that match none come after them: Intel,
    /// then NVIDIA, then the rest. Empty keeps that vendor order.
    pub gpus: Vec<String>,
}

impl Default for Stats {
    fn default() -> Self {
        Stats {
            cpu_interval: Dur::secs(2),
            ram_interval: Dur::secs(5),
            gpu_interval: Dur::secs(2),
            history: 60,
            disk_volumes: names(&["C", "D", "E", "F"]),
            gpus: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Traffic {
    pub interval: Dur,
}

impl Default for Traffic {
    fn default() -> Self {
        Traffic {
            interval: Dur::secs(1),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Winget {
    pub interval: Dur,
    pub exclude: Vec<String>,
}

impl Default for Winget {
    fn default() -> Self {
        Winget {
            interval: Dur::secs(4 * 3600),
            exclude: names(&["Microsoft.Edge"]),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Scoop {
    pub interval: Dur,
    pub exclude: Vec<String>,
}

impl Default for Scoop {
    fn default() -> Self {
        Scoop {
            interval: Dur::secs(4 * 3600),
            exclude: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct WindowsUpdate {
    pub interval: Dur,
    /// Parts of titles.
    pub exclude: Vec<String>,
}

impl Default for WindowsUpdate {
    fn default() -> Self {
        WindowsUpdate {
            interval: Dur::secs(24 * 3600),
            exclude: Vec::new(),
        }
    }
}

/// Nutch's own updates, from its GitHub releases (D57).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct NutchUpdate {
    /// Off, GitHub is never asked.
    pub enabled: bool,
    /// At least 1h.
    pub interval: Dur,
    /// Install while nobody is at the PC. Off, a click in the Inbox does.
    pub auto_install: bool,
}

impl Default for NutchUpdate {
    fn default() -> Self {
        NutchUpdate {
            enabled: true,
            interval: Dur::secs(24 * 3600),
            auto_install: true,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Updates {
    pub nutch: NutchUpdate,
    pub winget: Winget,
    pub scoop: Scoop,
    pub windows_update: WindowsUpdate,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Bluetooth {
    /// Device name (or part of it) to icon name.
    pub aliases: BTreeMap<String, String>,
    /// Leave the widget off the island while nothing is connected.
    pub only_connected: bool,
}

impl Default for Bluetooth {
    fn default() -> Self {
        Bluetooth {
            aliases: BTreeMap::from([
                ("DOQAUS LIFE 4".to_owned(), "headphones".to_owned()),
                ("Buds".to_owned(), "headphones".to_owned()),
            ]),
            only_connected: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Controls {
    pub toggles: Vec<String>,
    pub sliders: Vec<String>,
    pub power: Vec<String>,
    /// The volume of each app under the output devices.
    pub app_volumes: bool,
    /// Which monitors the brightness slider moves.
    pub brightness_monitor: BrightnessOf,
    /// Caffeine keeps the screen on too, not only the PC awake.
    pub caffeine_screen: bool,
}

/// The monitors a brightness slider belongs to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum BrightnessOf {
    /// The one its island is on.
    #[default]
    Island,
    /// Every monitor that can be set.
    All,
}

impl Default for Controls {
    fn default() -> Self {
        Controls {
            toggles: names(&["wifi", "bluetooth", "dnd", "mic_mute", "caffeine"]),
            sliders: names(&["volume", "brightness", "mic"]),
            power: names(&["lock", "sleep", "restart", "shutdown"]),
            app_volumes: true,
            brightness_monitor: BrightnessOf::Island,
            caffeine_screen: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Media {
    /// Pause the other players when one starts.
    pub pause_others: bool,
}

impl Default for Media {
    fn default() -> Self {
        Media { pause_others: true }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum BatteryStyle {
    #[default]
    Ring,
    Percent,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Battery {
    pub style: BatteryStyle,
    /// Green above the low thresholds. Off, it is the primary ink there.
    pub green: bool,
}

impl Default for Battery {
    fn default() -> Self {
        Battery {
            style: BatteryStyle::default(),
            green: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Language {
    /// Show the code on the first layout too.
    pub always_show: bool,
    /// Where two layouts share a country code, show a short form of each
    /// keyboard's name instead (UK and INTL rather than GB twice).
    pub auto_labels: bool,
    /// Keyboard layout name, as Windows has it (such as "United Kingdom"), to
    /// the label shown for it. Without one, a layout shows its country code,
    /// or with `auto_labels` a short form of its keyboard's name where two
    /// share a code.
    pub labels: BTreeMap<String, String>,
}

impl Default for Language {
    fn default() -> Self {
        Language {
            always_show: false,
            auto_labels: true,
            labels: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Tray {
    /// Show other applications' icons in the Tray view, through a hook in
    /// Explorer. Off, the view opens Windows' own overflow.
    pub hook: bool,
}

impl Default for Tray {
    fn default() -> Self {
        Tray { hook: true }
    }
}

/// The Apps view. The view itself is the main switch: only a profile that
/// lists it has it, and nothing is tracked otherwise.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct AppsView {
    /// Split this monitor's windows by komorebi workspace. Off, or without
    /// komorebi, they are one "This monitor" row.
    pub group_by_workspace: bool,
    /// A row for each other monitor. Off, only this monitor's windows.
    pub other_monitors: bool,
    /// Windows the window manager does not tile in a row of their own. Off,
    /// they sit with their monitor. Only with komorebi.
    pub untiled_row: bool,
    /// List minimized windows, dimmed.
    pub show_minimized: bool,
    /// A middle click closes the window.
    pub middle_click_closes: bool,
    /// A right click opens a menu to close or minimize the window.
    pub right_click_menu: bool,
}

impl Default for AppsView {
    fn default() -> Self {
        AppsView {
            group_by_workspace: true,
            other_monitors: true,
            untiled_row: true,
            show_minimized: true,
            middle_click_closes: true,
            right_click_menu: true,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Widgets {
    /// Widgets left off the closed island, whatever the profiles list.
    pub hidden: Vec<String>,
    pub battery: Battery,
    pub language: Language,
    pub media: Media,
    pub clock: Clock,
    pub workspaces: Workspaces,
    pub claude: Claude,
    pub call: Call,
    pub privacy: Privacy,
    pub screenshots: Screenshots,
    pub timer: Timer,
    pub shelf: Shelf,
    pub phone: Phone,
    pub weather: Weather,
    pub stats: Stats,
    pub traffic: Traffic,
    pub updates: Updates,
    pub bluetooth: Bluetooth,
    pub controls: Controls,
    pub tray: Tray,
    pub apps: AppsView,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ScriptMode {
    /// Run every `interval` while on screen.
    #[default]
    Interval,
    /// Left running; each line is an update.
    Stream,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Render {
    #[default]
    Text,
    Ring,
    Icon,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Slot {
    Left,
    Center,
    Right,
}

/// One script widget (`docs/SCRIPTS.md`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Script {
    /// Letters, digits, `-` and `_`. Profiles list the widget by it.
    pub id: String,
    /// A program and its arguments, started without a shell. Without one, only
    /// the hook endpoint feeds the widget.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default)]
    pub mode: ScriptMode,
    #[serde(default = "script_interval")]
    pub interval: Dur,
    #[serde(default)]
    pub render: Render,
    /// Puts the widget in this slot of every profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<Slot>,
    /// `system` makes it a tile of the System view.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<View>,
}

fn script_interval() -> Dur {
    Dur::secs(30)
}

/// The widget names that are Nutch's own, which a script cannot take.
pub const WIDGET_NAMES: [&str; 18] = [
    "workspaces",
    "media",
    "active_window",
    "clock",
    "wifi",
    "bluetooth",
    "language",
    "battery",
    "shelf",
    "phone_battery",
    "phone_badge",
    "privacy",
    "timer",
    "claude",
    "cpu",
    "ram",
    "notifications_badge",
    "updates_badge",
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Hooks {
    pub enabled: bool,
    pub port: u16,
}

impl Default for Hooks {
    fn default() -> Self {
        Hooks {
            enabled: false,
            port: 18923,
        }
    }
}

/// Why a config could not be used. `line` and `column` start at 1 and are 0 when
/// the place is not known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigError {
    pub line: usize,
    pub column: usize,
    pub message: String,
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.line == 0 {
            write!(f, "{}", self.message)
        } else {
            write!(
                f,
                "line {} column {}: {}",
                self.line, self.column, self.message
            )
        }
    }
}

impl ConfigError {
    /// Without a place.
    pub fn new(message: impl Into<String>) -> Self {
        ConfigError {
            line: 0,
            column: 0,
            message: message.into(),
        }
    }
}

impl Config {
    /// Parses and validates a config file. An empty file is the defaults.
    pub fn parse(yaml: &str) -> Result<Config, ConfigError> {
        let blank = yaml
            .lines()
            .all(|line| line.trim_start().starts_with('#') || line.trim().is_empty());
        if blank {
            return Ok(Config::default());
        }
        let mut config: Config = serde_yaml_ng::from_str(yaml).map_err(|err| {
            let at = err.location();
            let line = at.as_ref().map_or(0, |at| at.line());
            let column = at.as_ref().map_or(0, |at| at.column());
            // The place is shown once, in front.
            let text = err.to_string();
            let message = text
                .strip_suffix(&format!(" at line {line} column {column}"))
                .unwrap_or(&text)
                .to_owned();
            ConfigError {
                line,
                column,
                message,
            }
        })?;
        // The built-in profiles stay available beside the ones in the file.
        for (name, profile) in default_profiles() {
            config.profiles.entry(name).or_insert(profile);
        }
        config
            .monitors
            .entry("primary".into())
            .or_insert_with(|| "full".into());
        config
            .monitors
            .entry("*".into())
            .or_insert_with(|| "lite".into());
        config.validate()?;
        Ok(config)
    }

    fn validate(&self) -> Result<(), ConfigError> {
        let appearance = &self.appearance;
        if !(0.0..=32.0).contains(&appearance.offset_top) {
            return Err(ConfigError::new("appearance.offset_top must be 0 to 32"));
        }
        if !(0.0..=32.0).contains(&appearance.spacing) {
            return Err(ConfigError::new("appearance.spacing must be 0 to 32"));
        }
        if !(0.0..=0.6).contains(&appearance.tint_amount) {
            return Err(ConfigError::new("appearance.tint_amount must be 0 to 0.6"));
        }
        if !(0.5..=2.0).contains(&appearance.motion_scale) {
            return Err(ConfigError::new(
                "appearance.motion_scale must be 0.5 to 2.0",
            ));
        }
        if appearance.accent != "system" && Rgb::parse(&appearance.accent).is_none() {
            return Err(ConfigError::new(
                "appearance.accent must be system or #RRGGBB",
            ));
        }
        for hotkey in [&self.behavior.open_hotkey, &self.behavior.stash_hotkey] {
            Hotkey::parse(hotkey).map_err(ConfigError::new)?;
        }
        let shelf = &self.widgets.shelf;
        if !(0.0..=100.0).contains(&shelf.radius) {
            return Err(ConfigError::new("widgets.shelf.radius must be 0 to 100"));
        }
        if !(1..=200).contains(&shelf.max_items) {
            return Err(ConfigError::new("widgets.shelf.max_items must be 1 to 200"));
        }
        let drag = &self.widgets.phone.drag;
        if drag.shelf == drag.phone {
            return Err(ConfigError::new(
                "widgets.phone.drag: shelf and phone need different keys",
            ));
        }
        let timer = &self.widgets.timer;
        if timer.presets.len() > 4 {
            return Err(ConfigError::new("widgets.timer.presets takes at most four"));
        }
        let lengths = timer.presets.iter().chain([&timer.focus, &timer.rest]);
        for length in lengths {
            if !(1_000..=86_400_000).contains(&length.as_millis()) {
                return Err(ConfigError::new("widgets.timer: a length is 1s to 24h"));
            }
        }
        Hotkey::parse(&self.widgets.call.mute_hotkey).map_err(ConfigError::new)?;
        let sessions = &self.widgets.claude.sessions;
        if !(1..=4).contains(&sessions.max_rows) {
            return Err(ConfigError::new(
                "widgets.claude.sessions.max_rows must be 1 to 4",
            ));
        }
        if sessions.stale_after.as_millis() < 60_000 {
            return Err(ConfigError::new(
                "widgets.claude.sessions.stale_after must be at least 1m",
            ));
        }
        let clock = &self.widgets.clock;
        for format in [&clock.format, &clock.alt_format] {
            if !crate::clock::is_valid(format) {
                return Err(ConfigError::new(format!(
                    "widgets.clock: {format:?} is not a strftime format"
                )));
            }
        }
        for (index, script) in self.scripts.iter().enumerate() {
            let id = &script.id;
            let plain = !id.is_empty()
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
            let problem = if !plain {
                Some("an id is letters, digits, - and _")
            } else if WIDGET_NAMES.contains(&id.as_str()) {
                Some("that id is one of Nutch's widgets")
            } else if self.scripts[..index].iter().any(|other| other.id == *id) {
                Some("the id is used twice")
            } else if script.command.as_ref().is_some_and(|c| c.trim().is_empty()) {
                Some("the command is empty")
            } else if script.view.is_some_and(|view| view != View::System) {
                Some("only the system view takes script tiles")
            } else {
                None
            };
            if let Some(problem) = problem {
                return Err(ConfigError::new(format!("scripts: {id:?}: {problem}")));
            }
        }
        for (monitor, profile) in &self.monitors {
            if !self.profiles.contains_key(profile) {
                return Err(ConfigError::new(format!(
                    "monitors.{monitor}: there is no profile {profile:?}"
                )));
            }
        }
        self.tokens().map(drop)
    }

    /// The design tokens with this config applied: the overrides, the offset,
    /// the accent and the motion scale.
    pub fn tokens(&self) -> Result<Tokens, ConfigError> {
        let appearance = &self.appearance;
        let mut tokens = tokens::build_themed(appearance.theme.name(), &appearance.tokens)
            .map_err(ConfigError::new)?;
        if !appearance.tokens.contains_key("island.offset_top_floating") {
            tokens.island.offset_top_floating = appearance.offset_top;
        }
        if !appearance.tokens.contains_key("island.compact_gap") {
            tokens.island.compact_gap = appearance.spacing;
        }
        if !appearance.tokens.contains_key("color.media_tint_opacity") {
            tokens.color.media_tint_opacity = appearance.tint_amount;
        }
        if !appearance.shadow && !appearance.tokens.contains_key("color.glass.shadow.opacity") {
            tokens.color.glass.shadow.opacity = 0.0;
        }
        if appearance.accent != "system" {
            tokens.color.accent = appearance.accent.clone();
        }
        let scale = appearance.motion_scale;
        let motion = &mut tokens.motion;
        for spring in [
            &mut motion.spring.morph,
            &mut motion.spring.expand,
            &mut motion.spring.collapse,
            &mut motion.spring.pop,
            &mut motion.spring.page,
        ] {
            spring.response *= scale;
            spring.period *= scale;
        }
        let ms = |value: &mut u64| *value = (*value as f32 * scale).round() as u64;
        ms(&mut motion.duration.instant);
        ms(&mut motion.duration.fast);
        ms(&mut motion.duration.base);
        ms(&mut motion.duration.slow);
        ms(&mut motion.content.out_ms);
        ms(&mut motion.content.in_delay_ms);
        ms(&mut motion.content.in_ms);
        ms(&mut motion.content.stagger_ms);
        ms(&mut motion.ghost_fade_ms);
        ms(&mut motion.reduced_motion.replace_springs_with_fade_ms);
        Ok(tokens)
    }

    /// Whether motion is reduced, given whether Windows animates
    /// ("Animation effects" in its settings).
    pub fn reduces_motion(&self, windows_animates: bool) -> bool {
        match self.appearance.reduced_motion {
            ReducedMotion::Auto => !windows_animates,
            ReducedMotion::On => true,
            ReducedMotion::Off => false,
        }
    }

    /// The profile of a monitor: the one named for its device, else `primary`
    /// on the primary monitor, else `*`.
    pub fn profile_for(&self, device: &str, primary: bool) -> Profile {
        let name = self
            .monitors
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(device))
            .map(|(_, profile)| profile)
            .or_else(|| self.monitors.get(if primary { "primary" } else { "*" }));
        let mut profile = name
            .and_then(|name| self.profiles.get(name))
            .cloned()
            .unwrap_or_default();
        // A script with a `slot` joins it unless the profile already lists it.
        for script in &self.scripts {
            let Some(slot) = script.slot else { continue };
            let slots = &mut profile.compact;
            let listed = [&slots.left, &slots.center, &slots.right]
                .into_iter()
                .any(|names| names.contains(&script.id));
            if !listed {
                match slot {
                    Slot::Left => &mut slots.left,
                    Slot::Center => &mut slots.center,
                    Slot::Right => &mut slots.right,
                }
                .push(script.id.clone());
            }
        }
        profile
    }

    /// The JSON Schema of the file.
    pub fn schema() -> String {
        let schema = schemars::schema_for!(Config);
        serde_json::to_string_pretty(&schema).expect("a schema is valid JSON")
    }
}

#[cfg(test)]
mod tests;
